//! Shows what wgpu paints in a window.
//!
//! wgpu has surfaces for this. On a Mac each is a `CAMetalLayer`, which does so much around every frame that a changing
//! number, such as a clock, cost twice the CPU. Here a frame is painted in an `IOSurface`, memory that the compositor
//! reads in place, and a plain layer shows it. Ghostty does this too.
#![cfg(target_os = "macos")]

mod turning;

use std::time::Duration;

use objc2::{
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use objc2_app_kit::NSView;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_foundation::{NSDictionary, NSNull, ns_string};
use objc2_io_surface::{
    IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceColorSpace, kIOSurfaceHeight, kIOSurfacePixelFormat,
    kIOSurfaceWidth,
};
use objc2_metal::{MTLDevice, MTLPixelFormat, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};
use objc2_quartz_core::{CAAction, CAAutoresizingMask, CALayer};
pub use turning::Turning;
use wgpu::hal::{self, api::Metal};

/// Not sRGB, so that text blends in gamma space, as in macOS and in browsers.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// How long to wait for a frame. Most take a few milliseconds, and meanwhile no key is handled.
const PATIENCE: Duration = Duration::from_millis(100);
/// Films and floods of text need up to four. If the compositor ever keeps more, this stops the memory from growing.
const MOST_SHEETS: usize = 6;

/// A layer in a view, with the memory for its frames.
pub struct Canvas {
    device: wgpu::Device,
    layer: Retained<CALayer>,
    /// In pixels.
    size: [u32; 2],
    /// As many as were needed so far. The last one painted is at the end.
    sheets: Vec<Sheet>,
    /// The GPU hasn't finished the last frame, which took too long.
    late: bool,
    /// What turns over the canvas, which had this size then, and the layers that show it.
    turning: ([u32; 2], Vec<Turning>),
    turned: Vec<Retained<CALayer>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Shown,
    /// It's painted, but the GPU hasn't finished: `catch_up` shows it later.
    Late,
    /// There's no free sheet, or the GPU is still busy with the last frame.
    Unpainted,
}

/// The memory that a frame is painted on.
struct Sheet {
    surface: CFRetained<IOSurfaceRef>,
    view: wgpu::TextureView,
}

impl Canvas {
    /// Adds a canvas that fills `view`. None if the view has no layer.
    #[must_use]
    pub fn new(view: &NSView, device: &wgpu::Device) -> Option<Self> {
        view.setWantsLayer(true);
        let below = view.layer()?;
        let layer = CALayer::new();
        layer.setOpaque(true);
        layer.setFrame(below.bounds());
        layer.setAutoresizingMask(CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable);
        // Otherwise each frame would fade into the next, and what turned would fade out where it was.
        let null = NSNull::null();
        let still: &ProtocolObject<dyn CAAction> = ProtocolObject::from_ref(&*null);
        let keys = [ns_string!("contents"), ns_string!("bounds"), ns_string!("position"), ns_string!("sublayers")];
        layer.setActions(Some(&NSDictionary::from_slices(&keys, &[still; 4])));
        below.addSublayer(&layer);
        Some(Self {
            device: device.clone(),
            layer,
            size: [0; 2],
            sheets: vec![],
            late: false,
            turning: ([0; 2], vec![]),
            turned: vec![],
        })
    }

    /// In pixels.
    pub fn resize(&mut self, size: [u32; 2]) {
        if self.size != size {
            self.size = size;
            self.sheets.clear(); // the layer keeps the one that it shows
        }
    }

    /// Paints a frame, and shows it when the GPU has finished, unless that takes too long.
    pub fn show(&mut self, paint: impl FnOnce(&wgpu::TextureView)) -> Fate {
        // Don't wait again for the same frame, which may never end.
        if !self.catch_up() {
            return Fate::Unpainted;
        }
        // The compositor may still read a sheet that is no longer the last.
        let before = self.sheets.split_last().map_or(&[][..], |(_, before)| before);
        let sheet = match before.iter().position(|sheet| !sheet.surface.is_in_use()) {
            Some(free) => self.sheets.remove(free),
            None if self.sheets.len() >= MOST_SHEETS => return Fate::Unpainted,
            None => match Sheet::new(&self.device, self.size) {
                Some(new) => new,
                None => return Fate::Unpainted,
            },
        };
        paint(&sheet.view);
        self.late = self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(PATIENCE) }).is_err();
        self.sheets.push(sheet);
        if self.late {
            return Fate::Late;
        }
        self.put();
        Fate::Shown
    }

    /// Shows a late frame if the GPU has finished it. False if it hasn't.
    pub fn catch_up(&mut self) -> bool {
        if self.late && self.device.poll(wgpu::PollType::Poll).is_ok_and(|status| status.is_queue_empty()) {
            self.late = false;
            self.put();
        }
        !self.late
    }

    /// Has these turn over the frames from now on, and nothing else. Those that are the same go on as they were.
    pub fn turn(&mut self, all: Vec<Turning>) {
        let turning = (self.size, all);
        if self.turning == turning {
            return;
        }
        self.turned.drain(..).for_each(|layer| layer.removeFromSuperlayer());
        self.turned = turning.1.iter().filter_map(|one| one.begin(self.size[0], &self.layer)).collect();
        self.turning = turning;
    }

    fn put(&self) {
        let Some(sheet) = self.sheets.last() else { return };
        let contents: &AnyObject = (*sheet.surface).as_ref();
        // SAFETY: a layer can show an `IOSurface`.
        unsafe { self.layer.setContents(Some(contents)) };
    }

    /// Frees the memory of all frames except the one on the screen, once nothing has changed for a while.
    pub fn rest(&mut self) {
        self.sheets.drain(..self.sheets.len().saturating_sub(1));
        let _ = self.device.poll(wgpu::PollType::Poll); // if this fails, the next frame does it
    }

    #[must_use]
    pub const fn sheets(&self) -> usize {
        self.sheets.len()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        self.layer.removeFromSuperlayer();
    }
}

impl Sheet {
    fn new(device: &wgpu::Device, [width, height]: [u32; 2]) -> Option<Self> {
        let surface = surface([width, height])?;
        let (across, down) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
        // SAFETY: neither side is zero, or there would be no surface, and Metal checks the rest.
        let about = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::BGRA8Unorm,
                across,
                down,
                false,
            )
        };
        about.setUsage(MTLTextureUsage::RenderTarget);
        let texture = {
            // SAFETY: nothing here ends the device, which wgpu goes on using.
            let metal = unsafe { device.as_hal::<Metal>() }?;
            metal.raw_device().newTextureWithDescriptor_iosurface_plane(&about, &surface, 0)?
        };
        let size = hal::CopyExtent { width, height, depth: 1 };
        // SAFETY: this describes the texture as `about` did.
        let texture =
            unsafe { hal::metal::Device::texture_from_raw(texture, FORMAT, MTLTextureType::Type2D, 1, 1, size, None) };
        let about = wgpu::TextureDescriptor {
            label: Some("sheet"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        // SAFETY: the texture is from this device and as described, and counts as empty.
        let texture = unsafe {
            device.create_texture_from_hal::<Metal>(texture, &about, wgpu::TextureUses::UNINITIALIZED, false)
        };
        Some(Self { surface, view: texture.create_view(&wgpu::TextureViewDescriptor::default()) })
    }
}

/// Memory for this many pixels, in the color space sRGB. Without a color space the colors would be the screen's own,
/// and too strong on one with a wide gamut.
fn surface([width, height]: [u32; 2]) -> Option<CFRetained<IOSurfaceRef>> {
    if width == 0 || height == 0 {
        return None;
    }
    let numbers = [width, height, 4, u32::from_be_bytes(*b"BGRA")].map(|number| CFNumber::new_i64(number.into()));
    // SAFETY: constants of the system.
    let keys: [&CFString; 4] =
        unsafe { [kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement, kIOSurfacePixelFormat] };
    let about = CFDictionary::<CFString, CFNumber>::from_slices(&keys, &numbers.each_ref().map(|number| &**number));
    // SAFETY: each key has a number, as it should.
    let surface = unsafe { IOSurfaceRef::new(about.as_opaque()) }?;
    // SAFETY: a constant of the system.
    let name = unsafe { kCGColorSpaceSRGB };
    let colors = CGColorSpace::with_name(Some(name))?.property_list()?;
    let colors: &CFType = &colors;
    // SAFETY: this key takes a color space in this form.
    unsafe { surface.set_value(kIOSurfaceColorSpace, colors) };
    Some(surface)
}
