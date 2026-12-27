//! The mouse. It belongs to the program that asked for it, and otherwise it selects and scrolls.
//! With Shift it always does.

use std::time::{Duration, Instant};

use libghostty_vt::{
    Terminal,
    error::Result,
    key::Mods,
    mode::Mode,
    mouse::{self, Encoder, EncoderSize, Event, Position},
    point::{Coordinate, Point, Space},
    screen::Screen,
    selection::{
        Order,
        gesture::{Autoscroll, AutoscrollTickEvent, DragEvent, Geometry, Gesture, PressEvent, ReleaseEvent},
    },
    terminal::ScrollViewport,
};
use sofya_wire::{Act, Button, Pointer, Size};

use crate::words::address_at;

const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// Between one line and the next, while a selection is dragged past the edge.
pub const TICK: Duration = Duration::from_millis(15);

/// Who gets what a pressed button does, until it's let go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Program,
    Selection,
}

/// The state of the mouse: what it presses, selects, or is telling the program.
pub struct Mouse {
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
    /// Where two clicks took an address, which stays whole until the mouse leaves that cell.
    address: Option<Coordinate>,
    /// The drag moves an end of what was selected before, and doesn't select anew.
    adjusting: bool,
    /// What it adjusts is a block.
    block: bool,
    /// Where Shift and the button went down in a program that has the mouse, until it's known
    /// whether it's a click.
    undecided: Option<Pointer>,
    started: Instant,
}

impl Mouse {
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
            address: None,
            adjusting: false,
            block: false,
            undecided: None,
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
            Act::Move | Act::Wheel(_) | Act::Sideways(_) => {}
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
        self.tick.set_position(x, y)?.set_rectangle(pointer.alt || self.block)?;
        let selected = self.tick.apply(&mut self.gesture, terminal, cell(pointer, size), geometry(size))?;
        terminal.set_selection(selected)?;
        Ok(())
    }

    /// Selects nothing yet, or a word, or an address, or a line if it's the second or the third click.
    fn begin(&mut self, terminal: &Terminal<'_>, size: Size, pointer: Pointer) -> Result<()> {
        (self.adjusting, self.block) = (false, false);
        let [x, y] = pointer.at.map(f64::from);
        self.press.set_position(x, y)?.set_time(self.started.elapsed())?;
        self.press.set_repeat_distance(f64::from(size.cell[0]))?;
        let place = cell(pointer, size);
        let at = terminal.grid_ref(Point::Viewport(place))?;
        let selected = self.press.apply(&mut self.gesture, terminal, at)?;
        let twice = self.gesture.query(terminal).click_count()? == 2;
        let address = if twice { address_at(terminal, place)? } else { None };
        self.address = address.is_some().then_some(place);
        terminal.set_selection(address.or(selected))?;
        Ok(())
    }

    /// Selects up to the mouse.
    fn stretch(&mut self, terminal: &Terminal<'_>, size: Size, pointer: Pointer) -> Result<()> {
        let [x, y] = pointer.at.map(f64::from);
        self.drag.set_position(x, y)?.set_rectangle(pointer.alt || self.block)?;
        let at = terminal.grid_ref(Point::Viewport(cell(pointer, size)))?;
        let selected = self.drag.apply(&mut self.gesture, terminal, at, geometry(size))?;
        // What was selected before isn't lost by a hand that went too far.
        if selected.is_some() || !self.adjusting {
            terminal.set_selection(selected)?;
        }
        Ok(())
    }

    /// Brings the nearer end of the selection to the mouse, as browsers do. In Ghostty it's always
    /// the last one that moved, and to fix one end loses the other. The gesture learns of a press
    /// at the end that stays, and the rest is a drag from there.
    fn adjust(&mut self, terminal: &Terminal<'_>, size: Size, pointer: Pointer) -> Result<()> {
        let Some(selection) = terminal.selection()? else { return Ok(()) };
        let selection = selection.to_ordered(Order::Forward)?;
        let mouse = terminal.grid_ref(Point::Viewport(cell(pointer, size)))?;
        let [Some(start), Some(end), Some(mouse)] = [
            terminal.point_from_grid_ref(selection.start(), Space::Screen)?,
            terminal.point_from_grid_ref(selection.end(), Space::Screen)?,
            terminal.point_from_grid_ref(mouse, Space::Screen)?,
        ] else {
            return Ok(());
        };
        self.block = selection.rectangle();
        self.adjusting = true;
        let width = u64::from(size.cell[0].max(1));
        // In pixels, and as if all the rows were one, unless each has its own part of a block.
        let along = |at: Coordinate| {
            let row = if self.block { 0 } else { u64::from(at.y) * u64::from(size.cols) };
            (row + u64::from(at.x)) * width
        };
        let inside = u64::try_from(pointer.at[0]).unwrap_or(0).min(u64::from(size.cols) * width - 1) % width;
        let at = along(mouse) + inside;
        let from_end = at.abs_diff(along(start)) <= at.abs_diff(along(end) + width);
        let up_from_end = if self.block { mouse.y.abs_diff(start.y) <= mouse.y.abs_diff(end.y) } else { from_end };
        let fixed =
            Coordinate { x: if from_end { end.x } else { start.x }, y: if up_from_end { end.y } else { start.y } };
        // The side of the cell says whether it's in or out when the mouse goes past it.
        let edge = u32::from(fixed.x) * u32::from(size.cell[0])
            + if from_end { u32::from(size.cell[0].max(1)) - 1 } else { 0 };
        self.gesture.reset(terminal);
        self.press.set_position(edge.into(), 0.0)?;
        self.press.set_time(Duration::ZERO)?; // so that no click after it counts as its second
        self.press.apply(&mut self.gesture, terminal, terminal.grid_ref(Point::Screen(fixed))?)?;
        self.stretch(terminal, size, pointer)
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
            Act::Sideways(columns) => {
                let button = if columns < 0 { mouse::Button::Six } else { mouse::Button::Seven };
                (mouse::Action::Press, Some(button), columns.unsigned_abs().min(size.cols.into()))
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
        match pointer.act {
            Act::Wheel(lines) => return scroll(terminal, size, lines, out),
            Act::Press(Button::Left) => {
                let only_shift = pointer.shift && !pointer.alt && !pointer.ctrl;
                (self.undecided, self.address) = (None, None);
                if !only_shift || terminal.selection()?.is_none() {
                    self.begin(terminal, size, pointer)?;
                } else if terminal.is_mouse_tracking()? {
                    // There, a drag with Shift is the only way to select something else.
                    self.undecided = Some(pointer);
                } else {
                    self.adjust(terminal, size, pointer)?;
                }
            }
            Act::Move if self.selecting() => {
                if let Some(from) = self.undecided {
                    let slip = u32::from(size.cell[0] / 4);
                    if from.at.iter().zip(pointer.at).all(|(from, to)| from.abs_diff(to) <= slip) {
                        return Ok(());
                    }
                    self.undecided = None;
                    self.begin(terminal, size, from)?;
                }
                if self.address == Some(cell(pointer, size)) {
                    return Ok(());
                }
                self.address = None;
                self.stretch(terminal, size, pointer)?;
            }
            Act::Release(Button::Left) => {
                if let Some(from) = self.undecided.take() {
                    self.adjust(terminal, size, from)?;
                }
                let at = terminal.grid_ref(Point::Viewport(cell(pointer, size)))?;
                self.release.apply(&mut self.gesture, terminal, Some(at))?;
            }
            Act::Press(_) | Act::Release(_) | Act::Move | Act::Sideways(_) => {}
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
        let (mut mouse, mut out) = (Mouse::new().unwrap(), vec![]);
        for &pointer in pointers {
            mouse.follow(terminal, SIZE, pointer, &mut out).unwrap();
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
    fn two_clicks_take_an_address_whole_and_a_drag_from_there_takes_words() {
        let mut terminal = terminal("at https://a.b/c:1?d=(e). so");
        let at = |x, act| Pointer { at: [x, 30], ..over(0, 0, act) };
        let [down, up] = [at(5, Act::Press(Button::Left)), at(5, Act::Release(Button::Left))];
        let steps = [&[down, up, down][..], &[at(7, Act::Move)], &[at(55, Act::Move)], &[up]];
        let address = "https://a.b/c:1?d=(e)";
        assert_eq!(selections(&mut terminal, &steps), [address, address, "//a.b/c", "//a.b/c"]);
    }

    #[test]
    fn three_clicks_take_a_line_whole_even_when_it_goes_on_in_the_next_row() {
        let mut terminal = terminal("before\r\none two three");
        let click = [over(1, 2, Act::Press(Button::Left)), over(1, 2, Act::Release(Button::Left))];
        sent(&mut terminal, &click.repeat(3));
        assert_eq!(selected(&terminal).unwrap().unwrap(), "one two three");
    }

    #[test]
    fn a_click_that_slips_into_the_next_cell_selects_nothing() {
        let mut terminal = terminal("one two");
        let at = |x, act| Pointer { at: [x, 10], ..over(0, 0, act) };
        let slip = [at(9, Act::Press(Button::Left)), at(11, Act::Move), at(11, Act::Release(Button::Left))];
        sent(&mut terminal, &slip);
        assert_eq!(selected(&terminal).unwrap(), None);
    }

    #[test]
    fn with_alt_it_selects_a_block() {
        let mut terminal = terminal("abcd\r\nefgh");
        sent(&mut terminal, &drag([1, 0], [2, 1]).map(|pointer| Pointer { alt: true, ..pointer }));
        assert_eq!(selected(&terminal).unwrap().unwrap(), "bc\nfg");
    }

    /// With Shift: at the left of a cell, or at its right.
    fn shift_click(col: i32, row: i32, right: bool) -> [Pointer; 2] {
        let at = [col * 10 + if right { 9 } else { 1 }, row * 20 + 10];
        [Act::Press(Button::Left), Act::Release(Button::Left)].map(|act| Pointer { at, shift: true, ..over(0, 0, act) })
    }

    /// What is selected after each of these, all by the same mouse.
    fn selections(terminal: &mut Terminal<'_>, steps: &[&[Pointer]]) -> Vec<String> {
        let (mut mouse, mut out) = (Mouse::new().unwrap(), vec![]);
        let mut step = |pointers: &&[Pointer]| {
            for &pointer in *pointers {
                mouse.follow(terminal, SIZE, pointer, &mut out).unwrap();
            }
            selected(terminal).unwrap().unwrap_or_default()
        };
        steps.iter().map(&mut step).collect()
    }

    #[test]
    fn a_click_with_shift_moves_the_nearer_end_and_the_other_stays() {
        for asks_for_the_mouse in ["", "\x1b[?1002;1006h"] {
            let mut terminal = terminal(&format!("0123456789\r\nabcdefghij{asks_for_the_mouse}"));
            let first = drag([4, 0], [6, 0]).map(|pointer| Pointer { shift: true, ..pointer });
            let steps = [
                &first[..],
                &shift_click(8, 0, true),
                &shift_click(2, 0, false),
                &shift_click(1, 1, true),
                &shift_click(4, 0, false),
                &shift_click(9, 0, true),
            ];
            let expected = ["456", "45678", "2345678", "23456789\nab", "456789\nab", "456789"].map(String::from);
            assert_eq!(selections(&mut terminal, &steps), expected, "{asks_for_the_mouse:?}");
        }
    }

    #[test]
    fn a_hand_that_slips_adjusts_too_and_one_that_drags_goes_on() {
        let mut terminal = terminal("0123456789");
        let [press, release] = shift_click(7, 0, true);
        let to = |x: i32, act| Pointer { at: [x, 10], act, ..press };
        let slip = [press, to(80, Act::Move), to(80, Act::Release(Button::Left))];
        let steps = [&drag([3, 0], [5, 0])[..], &slip, &[press, to(99, Act::Move)], &[to(1, Act::Move)], &[release]];
        assert_eq!(selections(&mut terminal, &steps), ["345", "34567", "3456789", "012", "012"]);
    }

    /// Where a click alone is the program's, there would be no other way to start over.
    #[test]
    fn in_a_program_that_has_the_mouse_a_drag_with_shift_selects_anew() {
        let mut terminal = terminal("0123456789\x1b[?1002;1006h");
        let shift = |pointer| Pointer { shift: true, ..pointer };
        let [press, release] = shift_click(7, 0, true);
        let slip = Pointer { act: Act::Move, at: [80, 11], ..press };
        let steps = [&drag([1, 0], [2, 0]).map(shift)[..], &drag([5, 0], [6, 0]).map(shift), &[press, slip, release]];
        assert_eq!(selections(&mut terminal, &steps), ["12", "56", "567"]);
    }

    #[test]
    fn a_block_stays_one_and_a_click_alone_lets_go() {
        let mut terminal = terminal("0123456789\r\nabcdefghij\r\nABCDEFGHIJ");
        let block = drag([3, 0], [4, 1]).map(|pointer| Pointer { alt: true, ..pointer });
        let click = [over(8, 2, Act::Press(Button::Left)), over(8, 2, Act::Release(Button::Left))];
        let steps = [&block[..], &shift_click(6, 2, true), &shift_click(1, 2, false), &click, &shift_click(5, 0, true)];
        let expected = ["34\nde", "3456\ndefg\nDEFG", "123456\nbcdefg\nBCDEFG", "", ""];
        assert_eq!(selections(&mut terminal, &steps), expected);
    }

    #[test]
    fn an_end_that_scrolled_away_can_stay_there() {
        let mut terminal = terminal("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix");
        terminal.scroll_viewport(ScrollViewport::Top).unwrap();
        assert_eq!(selections(&mut terminal, &[&drag([0, 0], [2, 0])]), ["one"]);
        terminal.scroll_viewport(ScrollViewport::Bottom).unwrap();
        assert_eq!(selections(&mut terminal, &[&shift_click(2, 2, true)]), ["one\ntwo\nthree\nfour\nfive\nsix"]);
    }

    #[test]
    fn past_the_edge_the_selection_goes_on_into_what_scrolled_away() {
        let mut terminal = terminal("1\r\n2\r\n3\r\n4\r\n5");
        let (mut mouse, mut out) = (Mouse::new().unwrap(), vec![]);
        mouse.follow(&mut terminal, SIZE, over(1, 2, Act::Press(Button::Left)), &mut out).unwrap();
        mouse.follow(&mut terminal, SIZE, over(0, -2, Act::Move), &mut out).unwrap();
        assert!(mouse.scrolls(&terminal).unwrap());
        for _ in 0..2 {
            mouse.tick(&terminal, SIZE).unwrap();
        }
        assert_eq!(selected(&terminal).unwrap().unwrap(), "1\n2\n3\n4\n5");
        mouse.follow(&mut terminal, SIZE, over(0, -2, Act::Release(Button::Left)), &mut out).unwrap();
        assert!(!mouse.scrolls(&terminal).unwrap());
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

    #[test]
    fn the_wheel_to_the_sides_is_only_for_programs_that_ask() {
        let [left, right] = [-2, 1].map(|columns| [over(0, 0, Act::Sideways(columns))]);
        assert_eq!(sent(&mut terminal("\x1b[?1000;1006h"), &left), "\x1b[<66;1;1M\x1b[<66;1;1M");
        assert_eq!(sent(&mut terminal("\x1b[?1000;1006h"), &right), "\x1b[<67;1;1M");
        assert_eq!(sent(&mut terminal("\x1b[?1049h"), &left), "", "it isn't an arrow");
    }
}
