//! Scrolls a tab of another machine at once, while the server's answer is on its way.
//!
//! The server sends the rows around the screen ahead of time (`Rows`), and still decides where the screen is. Until it has
//! answered a move, this shows where that move leads, from the rows that are here. Each screen says how many moves it
//! has behind it (`Stand`), so the rest is counted from there again, and a wrong guess lasts no longer than an answer.

use std::{
    collections::{BTreeSet, VecDeque},
    mem,
};

use sofya_wire::{Act, Cell, Cursor, Frame, Line, Pointer, Request, Rows, Screen, Scroll, Scrolled, Stand, most_rows};

/// The most moves without an answer. Beyond that the connection is gone, and nobody scrolls through it.
const MOST_MOVES: usize = 1 << 12;
/// The highest number of a row. No terminal prints as many, but another machine could say so, and the sums here would
/// not fit.
const LAST: u64 = 1 << 62;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// By this many rows, negative for up.
    By(i32),
    PageUp,
    PageDown,
    PromptUp,
    PromptDown,
    /// To where only the server knows.
    Away,
}

impl Move {
    /// None for what doesn't scroll.
    pub const fn of(request: &Request) -> Option<Self> {
        match request {
            Request::Pointer(Pointer { act: Act::Wheel(rows), .. }) => Some(Self::By(*rows)),
            Request::Scroll(Scroll::PageUp) => Some(Self::PageUp),
            Request::Scroll(Scroll::PageDown) => Some(Self::PageDown),
            Request::Scroll(Scroll::PromptUp) => Some(Self::PromptUp),
            Request::Scroll(Scroll::PromptDown) => Some(Self::PromptDown),
            Request::Scroll(Scroll::Top | Scroll::Bottom) => Some(Self::Away),
            _ => None,
        }
    }
}

/// What the last screen has, while the frame shows other rows.
#[derive(Debug)]
struct Real {
    cells: Vec<Cell>,
    selected: Vec<Option<[u16; 2]>>,
    overlines: Vec<Vec<[u16; 2]>>,
    cursor: Option<Cursor>,
    caret: Option<[u16; 2]>,
    scrolled: Scrolled,
}

#[derive(Debug, Default)]
pub struct Ahead {
    /// Of the last screen. None with a server that sends nothing ahead.
    stand: Option<Stand>,
    /// What came for the next screen.
    next: Option<Stand>,
    scrolled: Option<Scrolled>,
    /// How many moves were asked for.
    moves: u64,
    /// Those without an answer, with the number of each.
    waiting: VecDeque<(u64, Move)>,
    /// The number of the first of the rows here.
    first: u64,
    rows: VecDeque<Line>,
    prompts: BTreeSet<u64>,
    /// The last screen that was at the end, with the number of its first row. The server sends those rows with no others,
    /// since they may still change. They seldom do, and then the answer brings the new ones.
    end: Option<(u64, Vec<Line>)>,
    /// The first row that shows, if it isn't the one of the last screen.
    shown: Option<u64>,
    real: Option<Real>,
}

impl Ahead {
    /// Notes what is asked of the server. Whether `aim` may have something to do.
    pub fn note(&mut self, to: Move) -> bool {
        self.moves += 1; // the server counts the same ones
        let counts = self.stand.is_some() && self.waiting.len() < MOST_MOVES;
        if counts {
            self.waiting.push_back((self.moves, to));
        }
        counts
    }

    pub const fn expect(&mut self, stand: Stand) {
        self.next = Some(if stand.top < LAST { stand } else { Stand { top: 0, scrolls: false, ..stand } });
    }

    pub const fn expect_scrolled(&mut self, scrolled: Scrolled) {
        self.scrolled = Some(scrolled);
    }

    pub fn take_screen(&mut self, screen: Screen, frame: &mut Frame) {
        self.put_back(frame);
        if let Some(stand) = self.stand
            && frame.scrolled.below == 0
            && self.scrolled.is_some_and(|next| next.below > 0)
        {
            self.end = Some((stand.top, lines(frame)));
        }
        let width = frame.cols;
        frame.apply(screen);
        if let Some(scrolled) = self.scrolled.take() {
            frame.scrolled = scrolled;
        }
        let is_new_age = self.stand.zip(self.next).is_some_and(|(before, next)| before.age != next.age);
        // Another width is another age too, unless the other machine lies. The rows would be no part of this frame.
        if is_new_age || frame.cols != width {
            self.drop_rows();
            self.end = None;
        }
        if let Some(stand) = self.next.take() {
            self.stand = Some(stand);
            self.waiting.retain(|(number, _)| *number > stand.moves);
        }
        self.aim(frame);
    }

    /// Takes rows for later. Whether the frame shows something else now: somebody may have scrolled as far as there were
    /// any.
    pub fn take_rows(&mut self, rows: Rows, frame: &mut Frame) -> bool {
        let Rows { age, first, lines, prompts, keep } = rows;
        let width = usize::from(frame.cols);
        if self.stand.is_none_or(|stand| stand.age != age) || lines.iter().any(|line| line.cells.len() != width) {
            return false;
        }
        let Some(end) = first.checked_add(lines.len() as u64).filter(|end| *end < LAST) else { return false };
        let mut lines: VecDeque<_> = lines.into_iter().map(|line| line.tidy(width)).collect();
        if end == self.first {
            lines.append(&mut self.rows);
            (self.first, self.rows) = (first, lines);
        } else if first == self.end() {
            self.rows.append(&mut lines);
        } else {
            self.drop_rows();
            (self.first, self.rows) = (first, lines);
        }
        while self.first < keep.start && self.rows.pop_front().is_some() {
            self.first += 1;
        }
        while self.end() > keep.end && self.rows.pop_back().is_some() {}
        if self.rows.len() > most_rows(width) {
            self.drop_rows();
        }
        let here = self.first..self.end();
        self.prompts.extend(prompts);
        self.prompts.retain(|prompt| here.contains(prompt));
        self.aim(frame)
    }

    fn drop_rows(&mut self) {
        self.rows.clear();
        self.prompts.clear();
    }

    /// The row with this number, unless it's only on the last screen.
    fn row(&self, number: u64) -> Option<&Line> {
        let of = |first: u64| usize::try_from(number.checked_sub(first)?).ok();
        let at_the_end = || self.end.as_ref().and_then(|(first, lines)| lines.get(of(*first)?));
        of(self.first).and_then(|index| self.rows.get(index)).or_else(at_the_end)
    }

    fn end(&self) -> u64 {
        self.first.saturating_add(self.rows.len() as u64)
    }

    /// Shows the last screen as it is.
    fn put_back(&mut self, frame: &mut Frame) {
        if let Some(real) = self.real.take() {
            (frame.cells, frame.selected, frame.overlines) = (real.cells, real.selected, real.overlines);
            (frame.cursor, frame.caret, frame.scrolled) = (real.cursor, real.caret, real.scrolled);
        }
    }

    /// Shows where the moves without an answer lead, or as near as the rows here go. Whether that's somewhere else than
    /// before.
    pub fn aim(&mut self, frame: &mut Frame) -> bool {
        self.put_back(frame);
        let before = self.shown.take();
        // Pictures are only known for the screen. With a search, each screen says what is found there.
        let is_plain = frame.placements.is_empty() && frame.matches.is_none();
        let stand = self.stand.filter(|stand| stand.scrolls && is_plain && !self.waiting.is_empty());
        self.shown = stand.and_then(|stand| self.nearest(stand.top, self.target(stand.top, frame), frame));
        if let (Some(stand), Some(first)) = (stand, self.shown) {
            self.show(stand.top, first, frame);
        }
        before != self.shown
    }

    /// The first row of the screen once the server has done all that it knows how to do here.
    fn target(&self, top: u64, frame: &Frame) -> u64 {
        let (start, last) =
            (top.saturating_sub(frame.scrolled.above.into()), top.saturating_add(frame.scrolled.below.into()));
        let page = frame.selected.len() as u64;
        let mut at = top;
        for (_, to) in &self.waiting {
            let is_here = (self.first..=self.end()).contains(&at);
            at = match to {
                Move::By(rows) => at.saturating_add_signed((*rows).into()),
                Move::PageUp => at.saturating_sub(page),
                Move::PageDown => at.saturating_add(page),
                Move::PromptUp if is_here => match self.prompts.range(..at).next_back() {
                    Some(prompt) => *prompt,
                    None => break, // it may be further up
                },
                Move::PromptDown if is_here => match self.prompts.range(at.saturating_add(1)..).next() {
                    Some(prompt) => *prompt,
                    None => break,
                },
                Move::PromptUp | Move::PromptDown | Move::Away => break,
            }
            .clamp(start, last);
        }
        at
    }

    /// The place closest to `target`, on the way there from `top`, up to which every row is here. None if that's `top`.
    fn nearest(&self, top: u64, target: u64, frame: &Frame) -> Option<u64> {
        let height = frame.selected.len() as u64;
        let screen = top..top.saturating_add(height);
        let has = |number: u64| screen.contains(&number) || self.row(number).is_some();
        let mut at = top;
        while at > target && has(at - 1) {
            at -= 1;
        }
        while at < target && has(at.saturating_add(height)) {
            at += 1;
        }
        (at != top).then_some(at)
    }

    /// Fills the frame with the rows from `first` on, and keeps those that it has.
    fn show(&mut self, top: u64, first: u64, frame: &mut Frame) {
        let (width, height) = (usize::from(frame.cols), frame.selected.len());
        let real = Real {
            cells: mem::take(&mut frame.cells),
            selected: mem::take(&mut frame.selected),
            overlines: mem::take(&mut frame.overlines),
            cursor: frame.cursor,
            caret: frame.caret,
            scrolled: frame.scrolled,
        };
        for number in first..first + height as u64 {
            // The screen comes first, since it knows what is selected.
            let on_screen = number.checked_sub(top).and_then(|row| usize::try_from(row).ok());
            if let Some(row) = on_screen.filter(|row| *row < height) {
                frame.cells.extend_from_slice(&real.cells[row * width..(row + 1) * width]);
                frame.selected.push(real.selected[row]);
                frame.overlines.push(real.overlines[row].clone());
            } else if let Some(line) = self.row(number) {
                frame.cells.extend_from_slice(&line.cells);
                frame.selected.push(None);
                frame.overlines.push(line.overlines.clone());
            }
        }
        // How far down the rows of the screen went.
        let down = i64::try_from(top).unwrap_or(0) - i64::try_from(first).unwrap_or(0);
        let moved = |row: u16| u16::try_from(i64::from(row) + down).ok().filter(|row| usize::from(*row) < height);
        frame.cursor = real.cursor.and_then(|cursor| Some(Cursor { row: moved(cursor.row)?, ..cursor }));
        frame.caret = real.caret.and_then(|[col, row]| Some([col, moved(row)?]));
        let by = |count: u32, rows: i64| u32::try_from(i64::from(count) + rows).unwrap_or(0);
        frame.scrolled = Scrolled { above: by(real.scrolled.above, -down), below: by(real.scrolled.below, down) };
        self.real = Some(real);
    }
}

/// The rows of a frame, without what is selected.
fn lines(frame: &Frame) -> Vec<Line> {
    let with = frame.rows().zip(&frame.overlines);
    with.map(|(cells, overlines)| Line { row: 0, selected: None, overlines: overlines.clone(), cells: cells.to_vec() })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use sofya_wire::{Layer, Placement, Shape};

    use super::*;

    const HEIGHT: u64 = 4;

    fn line(row: u64, text: &str) -> Line {
        let cells = [text].map(|text| Cell { text: text.into(), ..Cell::default() }).into();
        Line { row: u16::try_from(row).unwrap(), selected: None, overlines: vec![], cells }
    }

    /// The screen of a server, for one column. What a row says is its number.
    fn screen(top: u64) -> Screen {
        Screen {
            cols: 1,
            rows: 4,
            lines: (0..HEIGHT).map(|row| line(row, &(top + row).to_string())).collect(),
            ..Screen::default()
        }
    }

    fn rows(numbers: Range<u64>, keep: Range<u64>) -> Rows {
        let lines = numbers.clone().map(|number| line(number - numbers.start, &number.to_string())).collect();
        Rows { age: 1, first: numbers.start, lines, prompts: vec![], keep }
    }

    fn wheel(lines: i32) -> Request {
        Request::Pointer(Pointer { act: Act::Wheel(lines), at: [0, 0], shift: false, ctrl: false, alt: false })
    }

    /// A window at the end of 100 rows, with those from 80 on, and what a server would do with what it asks.
    struct Window {
        ahead: Ahead,
        frame: Frame,
    }

    impl Window {
        fn new() -> Self {
            let mut window = Self { ahead: Ahead::default(), frame: Frame::default() };
            window.answer(96, 0);
            assert!(!window.ahead.take_rows(rows(88..96, 88..96), &mut window.frame));
            assert!(!window.ahead.take_rows(rows(80..88, 80..96), &mut window.frame));
            window
        }

        fn answer(&mut self, top: u64, moves: u64) {
            self.ahead.expect(Stand { age: 1, top, moves, scrolls: true });
            let count = |rows: u64| u32::try_from(rows).unwrap();
            self.ahead.expect_scrolled(Scrolled { above: count(top), below: count(96 - top) });
            self.ahead.take_screen(screen(top), &mut self.frame);
        }

        fn ask(&mut self, request: &Request) -> u64 {
            let _ = self.ahead.note(Move::of(request).unwrap()) && self.ahead.aim(&mut self.frame);
            self.top()
        }

        /// The first row that shows, if the others are those that follow.
        fn top(&self) -> u64 {
            let shown: Vec<u64> = self.frame.cells.iter().map(|cell| cell.text.parse().unwrap()).collect();
            assert_eq!(shown, (shown[0]..shown[0] + HEIGHT).collect::<Vec<_>>());
            assert_eq!(u64::from(self.frame.scrolled.above), shown[0], "the mark beside it says the same");
            assert_eq!(self.frame.scrolled.above + self.frame.scrolled.below, 96);
            shown[0]
        }
    }

    #[test]
    fn it_scrolls_before_the_answer_and_stays_there_as_answers_come() {
        let mut window = Window::new();
        assert_eq!([-1, -3, -2].map(|lines| window.ask(&wheel(lines))), [95, 92, 90]);
        window.answer(95, 1);
        assert_eq!(window.top(), 90, "two are still on their way");
        window.answer(90, 3);
        assert_eq!(window.top(), 90);
        assert!(window.ahead.real.is_none(), "it's the server's screen now");
        assert_eq!(window.ask(&wheel(4)), 94);
        assert_eq!(window.ask(&wheel(40)), 96, "with what was there when it left the end");
        window.answer(96, 5);
        assert_eq!(window.top(), 96);
    }

    #[test]
    fn it_goes_as_far_as_there_are_rows_and_on_when_more_come() {
        let mut window = Window::new();
        assert_eq!(window.ask(&wheel(-30)), 80);
        assert!(window.ahead.take_rows(rows(70..80, 70..96), &mut window.frame));
        assert_eq!(window.top(), 70);
        window.ahead.take_rows(rows(50..70, 50..96), &mut window.frame);
        assert_eq!(window.top(), 66);
        assert_eq!(window.ask(&wheel(-100)), 50);
        window.answer(0, 2);
        assert_eq!(window.top(), 0);
    }

    #[test]
    fn the_server_has_the_last_word() {
        let mut window = Window::new();
        window.ask(&wheel(-5));
        window.answer(96, 1); // somebody typed, say
        assert_eq!(window.top(), 96);
        window.ask(&wheel(-5));
        window.ahead.expect(Stand { age: 1, top: 96, moves: 1, scrolls: false });
        window.ahead.take_screen(Screen { cols: 1, rows: 4, ..Screen::default() }, &mut window.frame);
        assert_eq!(window.top(), 96, "a program takes the wheel");
        assert_eq!(window.ask(&wheel(-5)), 96);
        window.ahead.expect(Stand { age: 2, top: 96, moves: 3, scrolls: true });
        window.ahead.take_screen(Screen { cols: 1, rows: 4, ..Screen::default() }, &mut window.frame);
        assert_eq!(window.ask(&wheel(-5)), 96, "those rows are of another age");
        assert!(!window.ahead.take_rows(rows(88..96, 88..96), &mut window.frame));
        assert!(window.ahead.rows.is_empty(), "and so are these, which were on their way");
    }

    #[test]
    fn pages_and_prompts_go_there_too() {
        let mut window = Window::new();
        assert_eq!(window.ask(&Request::Scroll(Scroll::PageUp)), 92);
        assert_eq!(window.ask(&Request::Scroll(Scroll::PageDown)), 96);
        window.answer(96, 2);
        window.ahead.prompts = BTreeSet::from([82, 90]);
        let up = Request::Scroll(Scroll::PromptUp);
        assert_eq!([&up, &up, &up].map(|up| window.ask(up)), [90, 82, 82], "the next one may be anywhere");
        assert_eq!(window.ask(&wheel(2)), 82, "and so may what comes after it");
        window.answer(70, 6);
        assert_eq!(window.top(), 70);
        window.answer(82, 6);
        assert_eq!(window.ask(&Request::Scroll(Scroll::PromptDown)), 90);
        assert_eq!(window.ask(&Request::Scroll(Scroll::Top)), 90);
        window.answer(0, 8);
        assert_eq!(window.top(), 0);
    }

    #[test]
    fn what_the_screen_has_moves_with_its_rows() {
        let mut window = Window::new();
        let cursor = Cursor { col: 0, row: 1, shape: Shape::Block, blinking: false, color: [1; 3] };
        let mut with = screen(96);
        (with.cursor, with.caret, with.lines[0].selected) = (Some(cursor), Some([0, 1]), Some([0, 0]));
        window.ahead.take_screen(with, &mut window.frame);
        window.ask(&wheel(-2));
        assert_eq!(window.frame.cursor, Some(Cursor { row: 3, ..cursor }));
        assert_eq!(
            (window.frame.caret, &*window.frame.selected),
            (Some([0, 3]), &[None, None, Some([0, 0]), None][..])
        );
        window.ask(&wheel(-1));
        assert_eq!((window.frame.cursor, window.frame.caret), (None, None));
        // Only one row comes, for the last screen and not for what shows.
        let one = Screen { lines: vec![line(3, "99")], cursor: Some(cursor), ..screen(96) };
        window.ahead.take_screen(one, &mut window.frame);
        assert_eq!(window.top(), 93);
        window.answer(93, 2);
        assert_eq!(window.top(), 93);
    }

    /// Only the server knows where it is on another screen.
    #[test]
    fn with_a_picture_it_waits_for_the_server() {
        let mut window = Window::new();
        let picture = Placement { picture: 1, layer: Layer::Back, at: [0, 0], size: [1, 1], from: [[0, 0], [1, 1]] };
        window.ahead.take_screen(Screen { placements: vec![picture], ..screen(96) }, &mut window.frame);
        assert_eq!(window.ask(&wheel(-5)), 96);
    }

    /// The last screen at the end is kept too, and is where the window goes down to.
    #[test]
    fn numbers_that_no_terminal_has_lead_nowhere() {
        for last in [u64::MAX, LAST, LAST - 1] {
            let mut window = Window::new();
            for (top, below) in [(last, 0), (last - 8, 8)] {
                window.ahead.expect(Stand { age: 1, top, moves: 0, scrolls: true });
                window.ahead.expect_scrolled(Scrolled { above: 9, below });
                window.ahead.take_screen(screen(0), &mut window.frame);
            }
            window.ahead.take_rows(Rows { first: last - 4, ..rows(0..4, 0..u64::MAX) }, &mut window.frame);
            for to in [Move::PageDown, Move::PageDown, Move::PageDown, Move::By(i32::MIN), Move::By(i32::MAX)] {
                window.ahead.note(to);
                window.ahead.aim(&mut window.frame);
                assert_eq!(window.frame.cells.len(), 4, "{last}, {to:?}");
            }
        }
    }

    /// A frame that is no rectangle ends the app when it's drawn.
    #[test]
    fn rows_of_another_width_are_dropped_whatever_their_age() {
        let mut window = Window::new();
        window.ask(&wheel(-9));
        window.answer(91, 1);
        assert!(window.ahead.end.is_some());
        let cells = vec![Cell::default(); 3];
        let lines = (0..4).map(|row| Line { cells: cells.clone(), ..line(row, "") }).collect();
        window.ahead.take_screen(Screen { cols: 3, lines, ..screen(91) }, &mut window.frame);
        for lines in [-3, 5] {
            window.ahead.note(Move::By(lines));
            assert!(!window.ahead.aim(&mut window.frame));
            assert_eq!(window.frame.cells.len(), 12);
        }
    }

    /// As one that was taken over might.
    #[test]
    fn a_machine_that_sends_anything_neither_fills_the_memory_nor_ends_the_app() {
        let mut window = Window::new();
        for start in 0..30 {
            let many = rows(start * 50_000..(start + 1) * 50_000, 0..u64::MAX);
            let lines = many.lines.iter().cloned().map(|line| Line { row: 0, ..line }).collect();
            window.ahead.take_rows(Rows { lines, ..many }, &mut window.frame);
            assert!(window.ahead.rows.len() <= most_rows(1));
        }
        for top in [0, u64::MAX, u64::MAX - 2, u64::MAX - 4] {
            window.ahead.expect(Stand { age: 1, top, moves: 0, scrolls: true });
            window.ahead.expect_scrolled(Scrolled { above: u32::MAX, below: u32::MAX });
            window.ahead.take_screen(screen(0), &mut window.frame);
            for first in [0, 3, u64::MAX - 1, u64::MAX - 4, u64::MAX - 8] {
                window.ahead.take_rows(Rows { first, ..rows(0..4, 9..9) }, &mut window.frame);
                window.ahead.take_rows(Rows { first, ..rows(0..4, 0..u64::MAX) }, &mut window.frame);
                for request in [wheel(i32::MIN), wheel(i32::MAX), Request::Scroll(Scroll::PromptUp)] {
                    window.ahead.note(Move::of(&request).unwrap());
                    window.ahead.aim(&mut window.frame);
                    assert_eq!(window.frame.cells.len(), 4);
                }
            }
        }
        // A screen with no columns, for which a row costs no cells.
        window.ahead.take_screen(Screen { rows: 4, ..Screen::default() }, &mut window.frame);
        for start in 0..30 {
            let lines = vec![Line { cells: vec![], ..line(0, "") }; 50_000];
            let many = Rows { age: 1, first: start * 50_000, lines, prompts: vec![], keep: 0..u64::MAX };
            window.ahead.take_rows(many, &mut window.frame);
            assert!(window.ahead.rows.len() <= most_rows(0));
        }
        let wide = Rows { lines: vec![Line { cells: vec![Cell::default(); 9], ..line(0, "") }], ..rows(0..1, 0..9) };
        assert!(!window.ahead.take_rows(wide, &mut window.frame));
    }
}
