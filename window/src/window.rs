//! The window: takes the keyboard and the wheel, and paints the latest frame.
//!
//! It draws only when something changed. That matters beyond the CPU: a Metal driver keeps
//! hundreds of megabytes ready for an app that keeps drawing, and gives them back about a
//! second after it stops. So even the cursor stops blinking once nobody is typing.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufWriter, LineWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use toyterm_wire::{Request, Size, VERSION};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, MouseScrollDelta, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::ModifiersState,
    window::{Window, WindowId},
};

use crate::{
    Outcome, keys,
    link::{Link, News},
    painter::{CursorLook, IN_PLACE, Painter, Scene},
    theme::THEME,
};

const SIZE: LogicalSize<f64> = LogicalSize::new(960.0, 640.0);
/// Around the text, in logical pixels.
const MARGIN: f32 = 8.0;
const BLINK: Duration = Duration::from_millis(600);
/// How long the cursor blinks after the last key.
const RESTLESS: Duration = Duration::from_secs(10);
const LINES_PER_NOTCH: f32 = 3.0;
/// Time for a program to draw something before `--shot`.
const POSE: Duration = Duration::from_secs(2);

pub struct Options {
    /// In logical pixels.
    pub font_size: f32,
    /// Where to save a picture of the window, before leaving.
    pub shot: Option<PathBuf>,
    /// Where to write, for each frame, when it was drawn and how long that took.
    pub pace: Option<PathBuf>,
    /// Which one to join, or start.
    pub session: String,
    /// Empty for the user's shell.
    pub command: Vec<OsString>,
}

/// Until the shell ends or the window is closed, which the shell doesn't notice.
pub fn run(options: Options) -> Outcome<()> {
    let events = EventLoop::with_user_event().build()?;
    let mut app = App { options, proxy: events.create_proxy(), terminal: None, error: None };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

/// winit gives a window only once the app is running, so until then there's no terminal.
struct App {
    options: Options,
    proxy: EventLoopProxy<News>,
    terminal: Option<TerminalWindow>,
    error: Option<Box<dyn std::error::Error>>,
}

impl App {
    fn finish(&mut self, events: &ActiveEventLoop, result: Outcome<()>) {
        self.error = result.err();
        events.exit();
    }
}

impl ApplicationHandler<News> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.terminal.is_none() {
            match TerminalWindow::open(events, &self.options, &self.proxy) {
                Ok(terminal) => self.terminal = Some(terminal),
                Err(error) => self.finish(events, Err(error)),
            }
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, news: News) {
        match (news, &self.terminal) {
            (News::NewFrame, Some(terminal)) => terminal.window.request_redraw(),
            (News::NewFrame, None) => {}
            (News::Over(result), _) => self.finish(events, result.map_err(Into::into)),
        }
    }

    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        let (StartCause::ResumeTimeReached { .. }, Some(terminal)) = (cause, &mut self.terminal) else { return };
        if let Some(path) = self.options.shot.as_deref().filter(|_| terminal.opened.elapsed() >= POSE) {
            let result = terminal.save_shot(path);
            self.finish(events, result);
        } else {
            terminal.window.request_redraw();
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(terminal) = &mut self.terminal else { return };
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::RedrawRequested => terminal.paint(),
            event => terminal.handle(event),
        }
        let shot = self.options.shot.as_ref().map(|_| terminal.opened + POSE);
        events
            .set_control_flow(shot.or_else(|| terminal.next_blink()).map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

struct TerminalWindow {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    painter: Painter,
    link: Link,
    grid: Size,
    font_size: f32,
    opened: Instant,
    modifiers: ModifiersState,
    focused: bool,
    /// Nobody can see it, so nothing is drawn.
    hidden: bool,
    last_key: Instant,
    composing: String,
    pace: Option<LineWriter<File>>,
    /// The part of a line the wheel has moved so far.
    wheel: f32,
}

impl TerminalWindow {
    fn open(events: &ActiveEventLoop, options: &Options, proxy: &EventLoopProxy<News>) -> Outcome<Self> {
        let attributes = Window::default_attributes().with_title("toyterm").with_inner_size(SIZE);
        #[cfg(target_os = "macos")]
        let attributes = {
            use winit::platform::macos::{OptionAsAlt, WindowAttributesExtMacOS};
            attributes.with_option_as_alt(OptionAsAlt::OnlyLeft)
        };
        let window = Arc::new(events.create_window(attributes)?);
        // Without this a dead key loses its accent.
        window.set_ime_allowed(true);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(Arc::clone(&window))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            ..wgpu::RequestAdapterOptions::default()
        }))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: adapter.features() & IN_PLACE,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..wgpu::DeviceDescriptor::default()
        }))?;
        let PhysicalSize { width, height } = window.inner_size();
        let mut config =
            surface.get_default_config(&adapter, width.max(1), height.max(1)).ok_or("no way to draw here")?;
        // Not sRGB: text blends in gamma space, as macOS and browsers do.
        config.format = config.format.remove_srgb_suffix();
        config.desired_maximum_frame_latency = 1;
        // Without a name for them, the colors would be the screen's own, and louder on a wide one.
        config.color_space = wgpu::SurfaceColorSpace::Srgb;
        surface.configure(&device, &config);

        let scale = scale(&window);
        let mut painter = Painter::new(device.clone(), queue, config.format, options.font_size * scale);
        let grid = grid_size([width, height], margin(scale), painter.set_font_size(options.font_size * scale));
        let proxy = proxy.clone();
        let attach = Request::Attach { version: VERSION, size: grid, colors: Box::new(THEME) };
        let link = Link::open(&options.session, &options.command, &attach, move |news| {
            let _ = proxy.send_event(news); // it fails when the window is gone, and nobody is left to tell
        })?;
        let now = Instant::now();
        Ok(Self {
            window,
            surface,
            config,
            device,
            painter,
            link,
            grid,
            font_size: options.font_size,
            opened: now,
            modifiers: ModifiersState::empty(),
            focused: true,
            hidden: false,
            last_key: now,
            composing: String::new(),
            pace: options.pace.as_deref().map(File::create).transpose()?.map(LineWriter::new),
            wheel: 0.0,
        })
    }

    fn handle(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::Resized(size) => {
                (self.config.width, self.config.height) = (size.width.max(1), size.height.max(1));
                self.surface.configure(&self.device, &self.config);
                self.fit();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.fit(),
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.last_key = Instant::now();
                self.window.request_redraw();
            }
            WindowEvent::Occluded(hidden) => {
                self.hidden = hidden;
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if let Some(key) = keys::translate(&event, self.modifiers) {
                    if event.state == ElementState::Pressed {
                        self.last_key = Instant::now();
                    }
                    self.link.send(&Request::Key(key));
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.composing.clear();
                self.last_key = Instant::now();
                self.link.send(&Request::Text(text));
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                self.composing = text;
                self.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            _ => {}
        }
    }

    /// Tells the session how many cells the window has now.
    fn fit(&mut self) {
        let scale = scale(&self.window);
        let cell = self.painter.set_font_size(self.font_size * scale);
        let grid = grid_size([self.config.width, self.config.height], margin(scale), cell);
        if grid != self.grid {
            self.grid = grid;
            self.link.send(&Request::Resize(grid));
        }
        self.window.request_redraw();
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        self.wheel -= match delta {
            MouseScrollDelta::LineDelta(_, lines) => lines * LINES_PER_NOTCH,
            #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few hundred pixels at a time")]
            MouseScrollDelta::PixelDelta(PhysicalPosition { y, .. }) => y as f32 / f32::from(self.grid.cell[1]),
        };
        let lines = self.wheel.trunc();
        self.wheel -= lines;
        if lines != 0.0 {
            #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few lines at a time")]
            self.link.send(&Request::Scroll(lines as i32));
        }
    }

    fn paint(&mut self) {
        use wgpu::CurrentSurfaceTexture as Texture;
        if self.hidden {
            return;
        }
        let texture = match self.surface.get_current_texture() {
            Texture::Success(texture) | Texture::Suboptimal(texture) => texture,
            Texture::Outdated | Texture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return self.window.request_redraw();
            }
            // The next change draws again.
            Texture::Timeout | Texture::Occluded | Texture::Validation => return,
        };
        let started = Instant::now();
        let look = self.cursor_look();
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let frame = self.link.frame();
        let size = [self.config.width, self.config.height];
        let scene =
            Scene { frame: &frame, cursor: look, composing: &self.composing, margin: margin(scale(&self.window)) };
        self.painter.paint(&view, size, scene);
        let parsing = frame.parsing;
        drop(frame);
        self.window.pre_present_notify();
        self.painter.present(texture);
        if let Some(pace) = &mut self.pace {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let [at, parsing, painting] = [now, parsing, started.elapsed()].map(|time| time.as_secs_f64() * 1e3);
            let _ = writeln!(pace, "{at:.2} {parsing:.2} {painting:.2}");
        }
    }

    fn save_shot(&mut self, path: &Path) -> Outcome<()> {
        let size @ [width, height] = [self.config.width, self.config.height];
        let frame = self.link.frame();
        let scene = Scene {
            frame: &frame,
            cursor: CursorLook::Active,
            composing: &self.composing,
            margin: margin(scale(&self.window)),
        };
        let pixels = self.painter.shot(size, scene)?;
        drop(frame);
        let blue_first = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm);
        write_ppm(BufWriter::new(File::create(path)?), [width, height], &pixels, blue_first)?;
        Ok(())
    }

    fn blinking(&self) -> bool {
        self.focused && !self.hidden && self.link.frame().cursor.is_some_and(|cursor| cursor.blinking)
    }

    fn cursor_look(&self) -> CursorLook {
        let still = self.last_key.elapsed();
        if !self.focused {
            CursorLook::Idle
        } else if self.blinking() && still < RESTLESS && still.as_millis() / BLINK.as_millis() % 2 == 1 {
            CursorLook::Hidden
        } else {
            CursorLook::Active
        }
    }

    /// When the cursor has to be drawn again, if it does.
    fn next_blink(&self) -> Option<Instant> {
        let still = self.last_key.elapsed();
        let blinks = u32::try_from(still.as_millis() / BLINK.as_millis()).ok()?;
        (self.blinking() && still < RESTLESS).then(|| self.last_key + BLINK * (blinks + 1))
    }
}

#[expect(clippy::cast_possible_truncation, reason = "a screen's scale is 1, 2 or something between")]
fn scale(window: &Window) -> f32 {
    window.scale_factor() as f32
}

#[expect(clippy::cast_possible_truncation, reason = "a few pixels")]
fn margin(scale: f32) -> i16 {
    (MARGIN * scale).round() as i16
}

/// How many whole cells fit, never less than one.
fn grid_size([width, height]: [u32; 2], margin: i16, cell: [u16; 2]) -> Size {
    let fit = |length: u32, step: u16| {
        let room = length.saturating_sub(2 * u32::from(margin.unsigned_abs()));
        u16::try_from(room / u32::from(step)).unwrap_or(u16::MAX).max(1)
    };
    Size { cols: fit(width, cell[0]), rows: fit(height, cell[1]), cell }
}

fn write_ppm(mut file: impl Write, [width, height]: [u32; 2], pixels: &[u8], blue_first: bool) -> io::Result<()> {
    writeln!(file, "P6 {width} {height} 255")?;
    for &[r, g, b, _] in pixels.as_chunks().0 {
        file.write_all(&if blue_first { [b, g, r] } else { [r, g, b] })?;
    }
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_is_the_whole_cells_that_fit_inside_the_margin() {
        let grid = |width, height| {
            let Size { cols, rows, .. } = grid_size([width, height], 16, [10, 20]);
            (cols, rows)
        };
        assert_eq!(grid(832, 512), (80, 24));
        assert_eq!(grid(831, 511), (79, 23));
        assert_eq!(grid(0, 0), (1, 1), "a window being minimized");
    }
}
