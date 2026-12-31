//! Shows what wgpu paints in a window, with a surface of Vulkan.

use std::sync::Arc;

use wgpu::{CurrentSurfaceTexture as Next, PresentMode, SurfaceConfiguration};
use winit::window::Window;

use crate::painter::Gpu;

/// Not sRGB, so that text blends in gamma space, as in desktops and browsers.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Shown,
    /// There was nothing to paint on.
    Unpainted,
}

pub struct Canvas {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    about: SurfaceConfiguration,
    stale: bool,
}

impl Canvas {
    /// None if this GPU can't show anything in this window.
    pub fn new(window: &Arc<Window>, gpu: &Gpu) -> Option<Self> {
        let surface = gpu.instance.create_surface(Arc::clone(window)).ok()?;
        let can = surface.get_capabilities(&gpu.adapter);
        let mut about = surface.get_default_config(&gpu.adapter, 1, 1)?;
        about.format = *can.formats.iter().find(|format| **format == FORMAT)?;
        // The other mode, which every system has, waits until the compositor has shown the last frame. For a window
        // that isn't visible that never happens, and all other windows would wait too. Tearing isn't a concern: winit
        // only asks for a frame when the compositor wants one.
        about.present_mode =
            if can.present_modes.contains(&PresentMode::Mailbox) { PresentMode::Mailbox } else { PresentMode::Fifo };
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        Some(Self { window: Arc::clone(window), surface, device, queue, about, stale: true })
    }

    pub const fn resize(&mut self, [width, height]: [u32; 2]) {
        self.stale |= self.about.width != width || self.about.height != height;
        self.about.width = width;
        self.about.height = height;
    }

    pub fn show(&mut self, paint: impl FnOnce(&wgpu::TextureView)) -> Fate {
        let Some(sheet) = self.next().or_else(|| self.next()) else { return Fate::Unpainted };
        paint(&sheet.texture.create_view(&wgpu::TextureViewDescriptor::default()));
        self.window.pre_present_notify();
        self.queue.present(sheet);
        Fate::Shown
    }

    /// The next surface to paint on. If the window has changed, this tries again.
    fn next(&mut self) -> Option<wgpu::SurfaceTexture> {
        if self.stale {
            self.surface.configure(&self.device, &self.about);
            self.stale = false;
        }
        match self.surface.get_current_texture() {
            Next::Success(sheet) => Some(sheet),
            Next::Suboptimal(sheet) => {
                self.stale = true;
                Some(sheet)
            }
            Next::Outdated | Next::Lost => {
                self.stale = true;
                None
            }
            Next::Timeout | Next::Occluded | Next::Validation => None,
        }
    }

    /// Always true: here no frame is late, since the system waits for the GPU and this program doesn't.
    #[expect(clippy::unused_self, reason = "a Mac's has frames that are")]
    pub const fn catch_up(&self) -> bool {
        true
    }

    /// Frees the memory of older frames, once nothing has changed for a while.
    pub fn rest(&self) {
        let _ = self.device.poll(wgpu::PollType::Poll); // if this fails, the next frame does it
    }
}
