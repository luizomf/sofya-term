//! `--shot`: a picture of what a window would show, without opening one.

use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

use toyterm_wire::{Request, VERSION};
use winit::dpi::PhysicalSize;

use crate::{
    Outcome,
    link::{Link, News},
    painter::{CursorLook, IN_PLACE, Painter, Scene},
    theme::THEME,
    window::{Options, SIZE, grid_size, margin},
};

/// Time for a program to draw something.
const POSE: Duration = Duration::from_secs(2);
/// Of a high density screen.
const SCALE: f32 = 2.0;

pub fn take(options: &Options, path: &Path) -> Outcome<()> {
    let PhysicalSize { width, height } = SIZE.to_physical(SCALE.into());
    let mut painter = painter(options.font_size * SCALE)?;
    let margin = margin(SCALE);
    let size = grid_size([width, height], margin, painter.set_font_size(options.font_size * SCALE));
    let attach = Request::Attach { version: VERSION, size, colors: Box::new(THEME) };
    let (tell, news) = mpsc::channel();
    let link = Link::open(&options.session, &options.command, &attach, move |news| {
        let _ = tell.send(news); // it fails once the picture is taken
    })?;
    let end = Instant::now() + POSE;
    while let Ok(news) = news.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let News::Over(result) = news {
            result?;
            break;
        }
    }
    let frame = link.frame();
    let scene = Scene { frame: &frame, cursor: CursorLook::Active, composing: "", link: None, margin };
    let pixels = painter.shot([width, height], scene)?;
    drop(frame);
    Ok(write_ppm(BufWriter::new(File::create(path)?), [width, height], &pixels)?)
}

/// One that has no window to paint.
pub fn painter(font_size: f32) -> Outcome<Painter> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: adapter.features() & IN_PLACE,
        ..wgpu::DeviceDescriptor::default()
    }))?;
    Ok(Painter::new(device, queue, wgpu::TextureFormat::Rgba8Unorm, font_size))
}

fn write_ppm(mut file: impl Write, [width, height]: [u32; 2], pixels: &[u8]) -> io::Result<()> {
    writeln!(file, "P6 {width} {height} 255")?;
    for [r, g, b, _] in pixels.as_chunks().0 {
        file.write_all(&[*r, *g, *b])?;
    }
    file.flush()
}
