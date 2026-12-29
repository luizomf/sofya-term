//! Shows what wgpu paints in a window, by a surface of Vulkan's.

use std::sync::Arc;

use wgpu::{CurrentSurfaceTexture as Next, PresentMode, SurfaceConfiguration};
use winit::window::Window;

use crate::painter::Gpu;

/// Not sRGB: text blends in gamma space, as desktops and browsers do.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// What became of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Shown,
    /// There was nothing to paint it on.
    Unpainted,
}

pub struct Canvas {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    about: SurfaceConfiguration,
    /// Its size, or the window's, is another by now.
    stale: bool,
}

impl Canvas {
    /// None if this GPU can't show anything in this window.
    pub fn new(window: &Arc<Window>, gpu: &Gpu) -> Option<Self> {
        let surface = gpu.instance.create_surface(Arc::clone(window)).ok()?;
        let can = surface.get_capabilities(&gpu.adapter);
        let mut about = surface.get_default_config(&gpu.adapter, 1, 1)?;
        about.format = *can.formats.iter().find(|format| **format == FORMAT)?;
        // The other one, which every system has, waits for the compositor to show the frame before. That never comes
        // while the window is out of sight, and all the windows would wait along. Nothing is painted then: winit asks for
        // a frame only when the compositor wants one.
        about.present_mode =
            if can.present_modes.contains(&PresentMode::Mailbox) { PresentMode::Mailbox } else { PresentMode::Fifo };
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        Some(Self { window: Arc::clone(window), surface, device, queue, about, stale: true })
    }

    /// Sets the size of the next frames, in pixels.
    pub const fn resize(&mut self, [width, height]: [u32; 2]) {
        self.stale |= self.about.width != width || self.about.height != height;
        self.about.width = width;
        self.about.height = height;
    }

    /// Paints and shows a frame.
    pub fn show(&mut self, paint: impl FnOnce(&wgpu::TextureView)) -> Fate {
        let Some(sheet) = self.next().or_else(|| self.next()) else { return Fate::Unpainted };
        paint(&sheet.texture.create_view(&wgpu::TextureViewDescriptor::default()));
        self.window.pre_present_notify();
        self.queue.present(sheet);
        Fate::Shown
    }

    /// Something to paint the next frame on. When the window changed, that's to try again.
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

    /// Here no frame is late: the system waits for the GPU, and this program doesn't.
    #[expect(clippy::unused_self, reason = "a Mac's has frames that are")]
    pub const fn catch_up(&self) -> bool {
        true
    }

    /// Frees what wgpu keeps of the frames before, once nothing has changed for a while.
    pub fn rest(&self) {
        let _ = self.device.poll(wgpu::PollType::Poll); // it frees them now, or with the next frame
    }
}
