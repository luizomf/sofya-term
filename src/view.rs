//! The terminal as an iced widget: takes the keyboard and the wheel, shows the painter.

use std::{
    fmt,
    time::{Duration, Instant},
};

use iced::{
    Element, Event, Length, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, InputMethod, Layout, Shell, Widget,
        graphics::Viewport,
        input_method::{self, Preedit, Purpose},
        layout::{Limits, Node},
        renderer,
        widget::{Tree, tree},
    },
    mouse, window,
};
use iced_wgpu::{
    primitive::{self, Renderer as _},
    wgpu,
};

use crate::{
    keys::KeyPress,
    painter::{CursorLook, Painter},
    session::{GridSize, Request, Session},
};

/// Around the text, in logical pixels.
const MARGIN: f32 = 8.0;
const BLINK: Duration = Duration::from_millis(600);
const LINES_PER_NOTCH: f32 = 3.0;

pub struct TerminalView<'a> {
    pub session: &'a Session,
    pub font_size: f32,
}

struct State {
    focused: bool,
    /// The cursor blinks from here, so that it's solid while typing.
    awake_since: Instant,
    now: Instant,
    /// What an input method is composing, such as an accent waiting for its letter.
    composing: Option<Preedit>,
    /// The part of a line the wheel has moved so far.
    wheel: f32,
}

impl State {
    fn new() -> Self {
        let now = Instant::now();
        Self { focused: true, awake_since: now, now, composing: None, wheel: 0.0 }
    }

    fn blinks(&self) -> u128 {
        self.now.saturating_duration_since(self.awake_since).as_millis() / BLINK.as_millis()
    }
}

impl<Message> Widget<Message, Theme, Renderer> for TerminalView<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &Limits) -> Node {
        Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let typed = match event {
            Event::Keyboard(event) => KeyPress::from_iced(event).map(Request::Key),
            Event::InputMethod(input_method::Event::Commit(text)) => {
                state.composing = None;
                Some(Request::Text(text.clone()))
            }
            Event::InputMethod(input_method::Event::Preedit(content, selection)) => {
                state.composing = Some(Preedit {
                    content: content.clone(),
                    selection: selection.clone(),
                    text_size: Some(self.font_size.into()),
                })
                .filter(|preedit| !preedit.content.is_empty());
                shell.request_redraw();
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                state.wheel -= match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y * LINES_PER_NOTCH,
                    mouse::ScrollDelta::Pixels { y, .. } => y / self.font_size,
                };
                let lines = state.wheel.trunc();
                state.wheel -= lines;
                if lines != 0.0 {
                    #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few lines at a time")]
                    self.session.send(Request::Scroll(lines as isize));
                }
                None
            }
            Event::Window(window::Event::Focused | window::Event::Unfocused) => {
                state.focused = matches!(event, Event::Window(window::Event::Focused));
                state.awake_since = Instant::now();
                shell.request_redraw();
                None
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                state.now = *now;
                let cursor = self.session.frame().cursor;
                if state.focused && cursor.is_some_and(|cursor| cursor.blinking) {
                    let next = u32::try_from(state.blinks() + 1).unwrap_or(1);
                    shell.request_redraw_at(state.awake_since + BLINK * next);
                }
                // Without this, macOS would swallow the accents of dead keys.
                shell.request_input_method(&InputMethod::Enabled {
                    cursor: Rectangle::new(layout.position(), Size::new(MARGIN, 2.0 * self.font_size)),
                    purpose: Purpose::Terminal,
                    preedit: state.composing.as_ref().map(Preedit::as_ref),
                });
                None
            }
            _ => None,
        };
        if let Some(request) = typed {
            state.awake_since = Instant::now();
            self.session.send(request);
            shell.capture_event();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let blinking = self.session.frame().cursor.is_some_and(|cursor| cursor.blinking);
        let cursor = match state.focused {
            false => CursorLook::Idle,
            true if blinking && state.blinks() % 2 == 1 => CursorLook::Hidden,
            true => CursorLook::Active,
        };
        renderer.draw_primitive(
            layout.bounds(),
            Picture { session: self.session.clone(), font_size: self.font_size, cursor },
        );
    }
}

impl<'a, Message: 'a> From<TerminalView<'a>> for Element<'a, Message> {
    fn from(view: TerminalView<'a>) -> Self {
        Self::new(view)
    }
}

/// One drawing of the session's latest frame.
#[derive(Debug)]
struct Picture {
    session: Session,
    font_size: f32,
    cursor: CursorLook,
}

/// The painter, and the size it last told the session about.
struct Canvas {
    painter: Painter,
    grid: Option<GridSize>,
}

impl fmt::Debug for Canvas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canvas").field("grid", &self.grid).finish_non_exhaustive()
    }
}

impl primitive::Pipeline for Canvas {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self { painter: Painter::new(device, format), grid: None }
    }
}

impl primitive::Primitive for Picture {
    type Pipeline = Canvas;

    fn prepare(
        &self,
        canvas: &mut Canvas,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let scale = viewport.scale_factor();
        let area = *bounds * scale;
        let margin = (MARGIN * scale).round();
        // Only here are the screen's density and the font both known, so the grid is sized here.
        let cell = canvas.painter.cell(self.font_size * scale);
        let grid = grid_size(area.size(), margin, cell);
        if canvas.grid != Some(grid) {
            canvas.grid = Some(grid);
            self.session.send(Request::Resize(grid));
        }
        #[expect(clippy::cast_possible_truncation, reason = "a few pixels")]
        canvas.painter.prepare(
            device,
            queue,
            &self.session.frame(),
            self.cursor,
            [area.width, area.height],
            margin as i16,
        );
    }

    fn draw(&self, canvas: &Canvas, pass: &mut wgpu::RenderPass<'_>) -> bool {
        canvas.painter.draw(pass);
        true
    }
}

/// How many whole cells fit, never less than one.
fn grid_size(area: Size, margin: f32, cell: [u16; 2]) -> GridSize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a float cast saturates, which is what we want"
    )]
    let fit = |length: f32, step: u16| ((2.0f32.mul_add(-margin, length) / f32::from(step)) as u16).max(1);
    GridSize { cols: fit(area.width, cell[0]), rows: fit(area.height, cell[1]), cell }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_is_the_whole_cells_that_fit_inside_the_margin() {
        let grid = |width, height| {
            let GridSize { cols, rows, .. } = grid_size(Size::new(width, height), 16.0, [10, 20]);
            (cols, rows)
        };
        assert_eq!(grid(832.0, 512.0), (80, 24));
        assert_eq!(grid(831.0, 511.0), (79, 23));
        assert_eq!(grid(0.0, 0.0), (1, 1), "a window being minimized");
    }
}
