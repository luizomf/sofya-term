//! `--shot`: a picture of what a window would show, without opening one.

use std::{
    io::{self, BufWriter, Write},
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

use sofya_panes::List;
use winit::dpi::PhysicalSize;

use crate::{
    Outcome,
    app::Options,
    create,
    link::News,
    painter::{Card, CursorLook, Gpu, Painter, Scene},
    sessions::{Named, SpawnRequest, begin},
    view::View,
    window::{SIZE, grid_size, origin},
};

/// How long the program has to draw something.
const POSE: Duration = Duration::from_secs(2);
/// Of a high density screen.
const SCALE: f32 = 2.0;

pub fn take(options: &Options, path: &Path) -> Outcome<()> {
    let PhysicalSize { width, height } = SIZE.to_physical(SCALE.into());
    let mut painter = painter(options.font_size() * SCALE)?;
    let origin = origin(1, SCALE);
    let size = grid_size([width, height], origin, painter.set_font_size(options.font_size() * SCALE));
    let list = List::open()?;
    let request = SpawnRequest { command: options.command.clone(), ..SpawnRequest::default() };
    let (pane, _server) = begin(&list, request, Named::Automatically)?;
    let mut view = View::new(pane);
    let (tell, news) = mpsc::channel();
    view.find(&list.clone().into(), move |_, news| {
        let _ = tell.send(news); // it fails once the picture is taken
    })?;
    view.attach(size);
    let end = Instant::now() + POSE;
    while let Ok(news) = news.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let News::Over(result) = news {
            result?;
            break;
        }
    }
    let frame = view.frame();
    let (pane, cursor) = (view.pane.number, CursorLook::Active);
    let card = Card { pane, behind: &[], frame: &frame, cursor, composing: "", link: None, origin, area: None };
    let scene = Scene { background: frame.background, cards: &[card] };
    let pixels = painter.shot([width, height], scene, [&[]; 2])?;
    drop(frame);
    list.kill(view.pane.number)?; // it was only for the picture
    Ok(write_ppm(BufWriter::new(create(path)?), [width, height], &pixels)?)
}

pub fn painter(font_size: f32) -> Outcome<Painter> {
    Ok(Painter::new(&Gpu::new()?, wgpu::TextureFormat::Rgba8Unorm, font_size))
}

fn write_ppm(mut file: impl Write, [width, height]: [u32; 2], pixels: &[u8]) -> io::Result<()> {
    writeln!(file, "P6 {width} {height} 255")?;
    for [r, g, b, _] in pixels.as_chunks().0 {
        file.write_all(&[*r, *g, *b])?;
    }
    file.flush()
}
