//! The mouse. It belongs to the program that asked for it, and otherwise it selects and scrolls.
//! With Shift it always does.

use std::time::{Duration, Instant};

use libghostty_vt::{
    Terminal,
    error::Result,
    key::Mods,
    mode::Mode,
    mouse::{self, Encoder, EncoderSize, Event, Position},
    point::{Coordinate, Point},
    screen::Screen,
    selection::gesture::{Autoscroll, AutoscrollTickEvent, DragEvent, Geometry, Gesture, PressEvent, ReleaseEvent},
    terminal::ScrollViewport,
};
use toyterm_wire::{Act, Button, Pointer, Size};

const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// Between one line and the next, while a selection is dragged past the edge.
pub const TICK: Duration = Duration::from_millis(15);

/// Who gets what a pressed button does, until it's let go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Program,
    Selection,
}

pub struct Hand {
    encoder: Encoder<'static>,
    event: Event<'static>,
    gesture: Gesture<'static>,
    press: PressEvent<'static>,
    drag: DragEvent<'static>,
    tick: AutoscrollTickEvent<'static>,
    release: ReleaseEvent<'static>,
    /// While a button is down.
    owner: Option<(Owner, Button)>,
    /// Where it was last.
    pointer: Option<Pointer>,
    started: Instant,
}

impl Hand {
    pub fn new() -> Result<Self> {
        let mut encoder = Encoder::new()?;
        encoder.set_track_last_cell(true);
        let mut press = PressEvent::new()?;
        press.set_repeat_interval(DOUBLE_CLICK)?;
        Ok(Self {
            encoder,
            event: Event::new()?,
            gesture: Gesture::new()?,
            press,
            drag: DragEvent::new()?,
            tick: AutoscrollTickEvent::new()?,
            release: ReleaseEvent::new()?,
            owner: None,
            pointer: None,
            started: Instant::now(),
        })
    }

    /// Does what `pointer` means, and appends to `out` what the program has to know of it.
    /// Returns whether the screen may look different.
    pub fn follow(
        &mut self,
        terminal: &mut Terminal<'_>,
        size: Size,
        pointer: Pointer,
        out: &mut Vec<u8>,
    ) -> Result<bool> {
        self.pointer = Some(pointer);
        let owner = match self.owner {
            Some((owner, _)) => owner,
            None if terminal.is_mouse_tracking()? && !pointer.shift => Owner::Program,
            None => Owner::Selection,
        };
        match pointer.act {
            Act::Press(button) => self.owner = Some((owner, button)),
            Act::Release(_) => self.owner = None,
            Act::Move | Act::Wheel(_) => {}
        }
        match owner {
            Owner::Program => self.report(terminal, size, pointer, out)?,
            Owner::Selection => self.select(terminal, size, pointer, out)?,
        }
        Ok(owner == Owner::Selection && (pointer.act != Act::Move || self.selecting()))
    }

    /// Whether a selection is being dragged past the edge, and wants a `tick` now and then.
    pub fn scrolls(&self, terminal: &Terminal<'_>) -> Result<bool> {
        Ok(self.selecting() && self.gesture.query(terminal).autoscroll()? != Autoscroll::None)
    }

    /// Moves the view by a line, and the selection with it.
    pub fn tick(&mut self, terminal: &Terminal<'_>, size: Size) -> Result<()> {
        let Some(pointer) = self.pointer else { return Ok(()) };
        let [x, y] = pointer.at.map(f64::from);
        self.tick.set_position(x, y)?.set_rectangle(pointer.alt)?;
        let selected = self.tick.apply(&mut self.gesture, terminal, cell(pointer, size), geometry(size))?;
        terminal.set_selection(selected)?;
        Ok(())
    }

    fn selecting(&self) -> bool {
        self.owner == Some((Owner::Selection, Button::Left))
    }

    fn report(&mut self, terminal: &Terminal<'_>, size: Size, pointer: Pointer, out: &mut Vec<u8>) -> Result<()> {
        let mut mods = Mods::empty();
        mods.set(Mods::SHIFT, pointer.shift);
        mods.set(Mods::CTRL, pointer.ctrl);
        mods.set(Mods::ALT, pointer.alt);
        #[expect(clippy::cast_precision_loss, reason = "a screen has a few thousand pixels")]
        let [x, y] = pointer.at.map(|pixels| pixels as f32);
        let (action, button, times) = match pointer.act {
            Act::Press(button) => (mouse::Action::Press, Some(named(button)), 1),
            Act::Release(button) => (mouse::Action::Release, Some(named(button)), 1),
            Act::Move => (mouse::Action::Motion, self.owner.map(|(_, button)| named(button)), 1),
            Act::Wheel(lines) => {
                let button = if lines < 0 { mouse::Button::Four } else { mouse::Button::Five };
                (mouse::Action::Press, Some(button), lines.unsigned_abs().min(size.rows.into()))
            }
        };
        self.event.set_action(action).set_button(button).set_mods(mods).set_position(Position { x, y });
        self.encoder.set_options_from_terminal(terminal).set_any_button_pressed(self.owner.is_some()).set_size(
            EncoderSize {
                screen_width: u32::from(size.cols) * u32::from(size.cell[0]),
                screen_height: u32::from(size.rows) * u32::from(size.cell[1]),
                cell_width: size.cell[0].into(),
                cell_height: size.cell[1].into(),
                ..EncoderSize::default()
            },
        )?;
        for _ in 0..times {
            self.encoder.encode_to_vec(&self.event, out)?;
        }
        Ok(())
    }

    fn select(&mut self, terminal: &mut Terminal<'_>, size: Size, pointer: Pointer, out: &mut Vec<u8>) -> Result<()> {
        let [x, y] = pointer.at.map(f64::from);
        match pointer.act {
            Act::Wheel(lines) => return scroll(terminal, size, lines, out),
            Act::Press(Button::Left) => {
                self.press.set_position(x, y)?.set_time(self.started.elapsed())?;
                self.press.set_repeat_distance(f64::from(size.cell[0]))?;
                let at = terminal.grid_ref(Point::Viewport(cell(pointer, size)))?;
                terminal.set_selection(self.press.apply(&mut self.gesture, terminal, at)?)?;
            }
            Act::Move if self.selecting() => {
                self.drag.set_position(x, y)?.set_rectangle(pointer.alt)?;
                let at = terminal.grid_ref(Point::Viewport(cell(pointer, size)))?;
                let selected = self.drag.apply(&mut self.gesture, terminal, at, geometry(size))?;
                terminal.set_selection(selected)?;
            }
            Act::Release(Button::Left) => {
                let at = terminal.grid_ref(Point::Viewport(cell(pointer, size)))?;
                self.release.apply(&mut self.gesture, terminal, Some(at))?;
            }
            Act::Press(_) | Act::Release(_) | Act::Move => {}
        }
        Ok(())
    }
}

/// Through what was printed, or, in a program that takes the whole screen, by its arrow keys.
fn scroll(terminal: &mut Terminal<'_>, size: Size, lines: i32, out: &mut Vec<u8>) -> Result<()> {
    if terminal.active_screen()? == Screen::Alternate && terminal.mode(Mode::ALT_SCROLL)? {
        let arrow = match (lines < 0, terminal.mode(Mode::DECCKM)?) {
            (true, false) => b"\x1b[A",
            (true, true) => b"\x1bOA",
            (false, false) => b"\x1b[B",
            (false, true) => b"\x1bOB",
        };
        for _ in 0..lines.unsigned_abs().min(size.rows.into()) {
            out.extend_from_slice(arrow);
        }
        return Ok(());
    }
    terminal.scroll_viewport(ScrollViewport::Delta(isize::try_from(lines).unwrap_or(0)))
}

/// The nearest one, when it's outside.
fn cell(pointer: Pointer, size: Size) -> Coordinate {
    let nearest = |pixels: i32, step: u16, count: u16| {
        let last = i32::from(count.saturating_sub(1));
        u16::try_from((pixels / i32::from(step.max(1))).clamp(0, last)).unwrap_or(0)
    };
    let [x, y] = pointer.at;
    Coordinate { x: nearest(x, size.cell[0], size.cols), y: nearest(y, size.cell[1], size.rows).into() }
}

fn geometry(size: Size) -> Geometry {
    Geometry {
        columns: size.cols.into(),
        cell_width: size.cell[0].into(),
        padding_left: 0,
        screen_height: u32::from(size.rows) * u32::from(size.cell[1]),
    }
}

const fn named(button: Button) -> mouse::Button {
    match button {
        Button::Left => mouse::Button::Left,
        Button::Middle => mouse::Button::Middle,
        Button::Right => mouse::Button::Right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::selected;

    const SIZE: Size = Size { cols: 10, rows: 3, cell: [10, 20] };

    fn terminal(output: &str) -> Terminal<'static> {
        let mut terminal = Terminal::new(SIZE.cols, SIZE.rows).unwrap();
        terminal.vt_write(output.as_bytes());
        terminal
    }

    /// In the middle of a cell.
    fn over(col: i32, row: i32, act: Act) -> Pointer {
        Pointer { act, at: [col * 10 + 5, row * 20 + 10], shift: false, ctrl: false, alt: false }
    }

    /// What the program hears of it.
    fn sent(terminal: &mut Terminal<'_>, pointers: &[Pointer]) -> String {
        let (mut hand, mut out) = (Hand::new().unwrap(), vec![]);
        for &pointer in pointers {
            hand.follow(terminal, SIZE, pointer, &mut out).unwrap();
        }
        String::from_utf8(out).unwrap()
    }

    /// From the left of a cell to the right of another: the middle of one doesn't take it.
    fn drag(from: [i32; 2], to: [i32; 2]) -> [Pointer; 3] {
        let at = |[col, row]: [i32; 2], x: i32, act| Pointer { at: [col * 10 + x, row * 20 + 10], ..over(0, 0, act) };
        [at(from, 1, Act::Press(Button::Left)), at(to, 9, Act::Move), at(to, 9, Act::Release(Button::Left))]
    }

    #[test]
    fn dragging_selects_and_the_program_never_knows() {
        let mut terminal = terminal("one two\r\nthree");
        assert_eq!(sent(&mut terminal, &drag([4, 0], [4, 1])), "");
        assert_eq!(selected(&terminal).unwrap().unwrap(), "two\nthree");
        sent(&mut terminal, &[over(0, 0, Act::Press(Button::Left)), over(0, 0, Act::Release(Button::Left))]);
        assert_eq!(selected(&terminal).unwrap(), None, "a click lets go of it");
    }

    #[test]
    fn two_clicks_take_a_word_and_three_a_line() {
        let mut terminal = terminal("one two");
        let click = [over(5, 0, Act::Press(Button::Left)), over(5, 0, Act::Release(Button::Left))];
        sent(&mut terminal, &click.repeat(2));
        assert_eq!(selected(&terminal).unwrap().unwrap(), "two");
        sent(&mut terminal, &click.repeat(3));
        assert_eq!(selected(&terminal).unwrap().unwrap(), "one two");
    }

    #[test]
    fn with_alt_it_selects_a_block() {
        let mut terminal = terminal("abcd\r\nefgh");
        sent(&mut terminal, &drag([1, 0], [2, 1]).map(|pointer| Pointer { alt: true, ..pointer }));
        assert_eq!(selected(&terminal).unwrap().unwrap(), "bc\nfg");
    }

    #[test]
    fn past_the_edge_the_selection_goes_on_into_what_scrolled_away() {
        let mut terminal = terminal("1\r\n2\r\n3\r\n4\r\n5");
        let (mut hand, mut out) = (Hand::new().unwrap(), vec![]);
        hand.follow(&mut terminal, SIZE, over(1, 2, Act::Press(Button::Left)), &mut out).unwrap();
        hand.follow(&mut terminal, SIZE, over(0, -2, Act::Move), &mut out).unwrap();
        assert!(hand.scrolls(&terminal).unwrap());
        for _ in 0..2 {
            hand.tick(&terminal, SIZE).unwrap();
        }
        assert_eq!(selected(&terminal).unwrap().unwrap(), "1\n2\n3\n4\n5");
        hand.follow(&mut terminal, SIZE, over(0, -2, Act::Release(Button::Left)), &mut out).unwrap();
        assert!(!hand.scrolls(&terminal).unwrap());
    }

    #[test]
    fn a_program_that_asked_for_the_mouse_gets_it_unless_shift_is_down() {
        let mut terminal = terminal("one two\x1b[?1002;1006h");
        let all = drag([4, 0], [6, 0]);
        assert_eq!(sent(&mut terminal, &all), "\x1b[<0;5;1M\x1b[<32;7;1M\x1b[<0;7;1m");
        assert_eq!(selected(&terminal).unwrap(), None);
        assert_eq!(sent(&mut terminal, &all.map(|pointer| Pointer { shift: true, ..pointer })), "");
        assert_eq!(selected(&terminal).unwrap().unwrap(), "two");
    }

    #[test]
    fn a_button_the_program_saw_go_down_it_sees_come_up() {
        let mut terminal = terminal("\x1b[?1000;1006h");
        let up = Pointer { shift: true, ..over(0, 0, Act::Release(Button::Left)) };
        let said = sent(&mut terminal, &[over(0, 0, Act::Press(Button::Left)), up]);
        assert!(said.ends_with('m'), "{said:?}");
    }

    #[test]
    fn the_wheel_goes_to_the_program_or_its_arrows_or_the_scrollback() {
        let wheel = [over(0, 0, Act::Wheel(-2))];
        assert_eq!(sent(&mut terminal("\x1b[?1000;1006h"), &wheel), "\x1b[<64;1;1M\x1b[<64;1;1M");
        assert_eq!(sent(&mut terminal("\x1b[?1049h"), &wheel), "\x1b[A\x1b[A");
        assert_eq!(sent(&mut terminal("\x1b[?1049h\x1b[?1h"), &wheel), "\x1bOA\x1bOA");
        assert_eq!(sent(&mut terminal("\x1b[?1049h\x1b[?1007l"), &wheel), "");
        assert_eq!(sent(&mut terminal("1\r\n2\r\n3\r\n4"), &wheel), "");
    }
}
