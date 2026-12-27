//! Shows what wgpu paints in a window.
//!
//! wgpu has surfaces for that, and on a Mac each is a `CAMetalLayer`, which does a lot around every
//! frame: a changing number, such as a clock's, cost twice the CPU with it. Here a frame is painted in
//! memory that the compositor reads in place, an `IOSurface`, and a plain layer is told to show it.
//! Ghostty does this too.
#![cfg(target_os = "macos")]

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
use wgpu::hal::{self, api::Metal};

/// Not sRGB: text blends in gamma space, as macOS and browsers do.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// How long to wait for a frame. Most take a few milliseconds, and whoever waits hears no key meanwhile.
const PATIENCE: Duration = Duration::from_millis(100);
/// Films and floods take up to four. If the compositor ever keeps more, memory stays where it is.
const MOST_SHEETS: usize = 6;

/// A layer that shows what wgpu paints, with the memory for its frames.
pub struct Canvas {
    device: wgpu::Device,
    layer: Retained<CALayer>,
    /// In pixels.
    size: [u32; 2],
    /// As many as it took so far, and the last one painted goes last.
    sheets: Vec<Sheet>,
    /// The GPU has yet to finish a frame that took too long.
    late: bool,
}

/// What became of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Shown,
    /// It's painted, and the GPU has yet to finish it: `catch_up` shows it then.
    Late,
    /// There's no sheet for it, or the GPU is still busy with the one before.
    Unpainted,
}

/// What a frame is painted on.
struct Sheet {
    surface: CFRetained<IOSurfaceRef>,
    view: wgpu::TextureView,
}

impl Canvas {
    /// A canvas that fills `view` from now on. None if it has no layer to put this one on.
    #[must_use]
    pub fn new(view: &NSView, device: &wgpu::Device) -> Option<Self> {
        view.setWantsLayer(true);
        let below = view.layer()?;
        let layer = CALayer::new();
        layer.setOpaque(true);
        layer.setFrame(below.bounds());
        layer.setAutoresizingMask(CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable);
        // Or each frame would fade into the next.
        let null = NSNull::null();
        let still: &ProtocolObject<dyn CAAction> = ProtocolObject::from_ref(&*null);
        let keys = [ns_string!("contents"), ns_string!("bounds"), ns_string!("position")];
        layer.setActions(Some(&NSDictionary::from_slices(&keys, &[still; 3])));
        below.addSublayer(&layer);
        Some(Self { device: device.clone(), layer, size: [0; 2], sheets: vec![], late: false })
    }

    /// Sets the size of the next frames, in pixels.
    pub fn resize(&mut self, size: [u32; 2]) {
        if self.size != size {
            self.size = size;
            self.sheets.clear(); // the layer keeps the one it shows
        }
    }

    /// Paints and shows a frame: `paint` puts it on a sheet, which shows once the GPU is done, unless that
    /// takes too long.
    pub fn show(&mut self, paint: impl FnOnce(&wgpu::TextureView)) -> Fate {
        // To wait again for the same frame would be to hang along with it.
        if !self.catch_up() {
            return Fate::Unpainted;
        }
        // The compositor may still be reading one that is no longer the last.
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

    /// Shows the frame that was late, if there's one and the GPU is done with it. False if it isn't.
    pub fn catch_up(&mut self) -> bool {
        if self.late && self.device.poll(wgpu::PollType::Poll).is_ok_and(|status| status.is_queue_empty()) {
            self.late = false;
            self.put();
        }
        !self.late
    }

    /// The last one painted, on the screen.
    fn put(&self) {
        let Some(sheet) = self.sheets.last() else { return };
        let contents: &AnyObject = (*sheet.surface).as_ref();
        // SAFETY: an `IOSurface` is one of the things that a layer shows.
        unsafe { self.layer.setContents(Some(contents)) };
    }

    /// Frees the memory of all frames but what's on the screen, once nothing has changed for a while.
    pub fn rest(&mut self) {
        self.sheets.drain(..self.sheets.len().saturating_sub(1));
        let _ = self.device.poll(wgpu::PollType::Poll); // it frees them now, or with the next frame
    }

    /// How many frames it has memory for.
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
        // SAFETY: what it says of the texture is what `about` asked for.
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
        // SAFETY: it comes from this device, it's as described, and nothing is said to be in it yet.
        let texture = unsafe {
            device.create_texture_from_hal::<Metal>(texture, &about, wgpu::TextureUses::UNINITIALIZED, false)
        };
        Some(Self { surface, view: texture.create_view(&wgpu::TextureViewDescriptor::default()) })
    }
}

/// Memory for so many pixels, whose colors are sRGB's: with no name for them they would be the
/// screen's own, and louder on a wide one.
fn surface([width, height]: [u32; 2]) -> Option<CFRetained<IOSurfaceRef>> {
    if width == 0 || height == 0 {
        return None;
    }
    let numbers = [width, height, 4, u32::from_be_bytes(*b"BGRA")].map(|number| CFNumber::new_i64(number.into()));
    // SAFETY: names that the system defines, and never change.
    let keys: [&CFString; 4] =
        unsafe { [kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement, kIOSurfacePixelFormat] };
    let about = CFDictionary::<CFString, CFNumber>::from_slices(&keys, &numbers.each_ref().map(|number| &**number));
    // SAFETY: each key has a number, as it should.
    let surface = unsafe { IOSurfaceRef::new(about.as_opaque()) }?;
    // SAFETY: another such name.
    let name = unsafe { kCGColorSpaceSRGB };
    let colors = CGColorSpace::with_name(Some(name))?.property_list()?;
    let colors: &CFType = &colors;
    // SAFETY: that's what this key takes.
    unsafe { surface.set_value(kIOSurfaceColorSpace, colors) };
    Some(surface)
}
