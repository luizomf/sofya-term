//! Where each terminal is in the window, with the border around it when it's a block, and the row with the windows of
//! its session. All in pixels.

use std::slice;

use sofya_panes::{Shape, Two};
use sofya_wire::Size;

use crate::{
    block::{BORDER, GAP, PADDING, RADIUS, border},
    pin,
    row::{self, whole},
    window::{grid_size, origin},
};

/// In logical pixels: the space above and below the row of panes.
const AIR: f32 = 8.0;
/// The least height of the panel's foot.
const LEAST_FOOT: f32 = 24.0;
/// The least columns and rows of a terminal beside another, while the window has room for them.
const LEAST: [i32; 2] = [10, 2];

/// What the layout depends on.
#[derive(Clone, Copy, Debug)]
pub struct Given<'a> {
    /// The panes that show together, and the one that has the keyboard, or had it last.
    pub shape: &'a Shape,
    pub front: u32,
    /// Whether the window has several, though one may have all the room. That one still has a border, and the handle of
    /// the window its place.
    pub is_split: bool,
    pub size: [u32; 2],
    pub scale: f32,
    pub tabs: usize,
    /// How much of the width only the panel has. With 0 the terminal is alone.
    pub aside: u32,
    /// The size of a cell in the terminal's font, and the top and the bottom of a capital in it.
    pub cell: [u16; 2],
    pub capital: [i32; 2],
    /// Whether the status line shows: the row with the panes of the session.
    pub has_strip: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The size of a cell of all of them.
    pub cell: [u16; 2],
    front: Place,
    /// The others that show, from the first to the last.
    beside: Vec<Place>,
    /// What is between them, where the mouse gives one more of the room.
    lines: Vec<Line>,
    pub floor: Floor,
}

/// The space between two parts of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// A pane at each side of it.
    pub between: [u32; 2],
    /// The second part is below the first, and not at its right.
    pub down: bool,
    /// Its corner and its size.
    pub area: [i32; 4],
    /// Where the first part begins, across or down, and how much both have.
    from: i32,
    room: i32,
    /// The least that each one needs.
    least: [i32; 2],
    /// Of a terminal, in the same direction: a cell, and all that is around them.
    cell: i32,
    around: i32,
}

impl Line {
    /// The same, when it goes this many columns to the right or rows down.
    pub fn moved(&self, cells: i32) -> Option<f64> {
        let by = f64::from(cells * self.cell);
        self.share([0, 1].map(|axis| f64::from(self.area[axis]) + f64::from(self.area[2 + axis]) / 2.0 + by))
    }

    /// How much of the room the first part has when the line goes to the mouse. It gets there by whole columns or
    /// rows. None if there isn't enough room to move it.
    pub fn share(&self, at: [f64; 2]) -> Option<f64> {
        let axis = usize::from(self.down);
        #[expect(clippy::cast_possible_truncation, reason = "a screen has a few thousand pixels")]
        let wanted = at[axis].round() as i32 - self.area[2 + axis] / 2 - self.from;
        let [least, other] = self.least;
        let most = self.room - other;
        if least >= most {
            return None;
        }
        let cells = (wanted.clamp(least, most) - self.around + self.cell / 2).div_euclid(self.cell);
        let long = (self.around + cells * self.cell).clamp(least, most);
        Some(f64::from(long) / f64::from(self.room))
    }
}

/// Where a terminal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub pane: u32,
    /// The corner and the size of the block with its border. None if the terminal is alone.
    pub block: Option<[i32; 4]>,
    /// The corner and the size of the terminal, inside of the border.
    pub inside: [i32; 4],
    pub origin: [i16; 2],
    /// Without the row of panes, if there's one.
    pub grid: Size,
}

/// The row of panes, or where it would be: the last line of the terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Floor {
    /// Its corner, and the size of a cell.
    pub at: [i32; 2],
    pub cell: [i32; 2],
    pub columns: i32,
    /// How far to the right it goes, past the last column.
    pub right: i32,
}

/// Before the window tells its size.
impl Default for Layout {
    fn default() -> Self {
        let grid = Size { cols: 1, rows: 1, cell: [1; 2] };
        let front = Place { pane: 0, block: None, inside: [0; 4], origin: [0; 2], grid };
        Self { cell: grid.cell, front, beside: vec![], lines: vec![], floor: Floor::default() }
    }
}

impl Layout {
    pub fn new(given: &Given<'_>) -> Self {
        match given.shape {
            Shape::One(pane) if given.aside == 0 && !given.is_split => Self::alone(*pane, given),
            _ => Self::blocks(given),
        }
    }

    /// The terminal that has the keyboard, or had it last.
    pub const fn front(&self) -> &Place {
        &self.front
    }

    /// All that show, with the one in front first.
    pub fn places(&self) -> impl Iterator<Item = &Place> {
        slice::from_ref(&self.front).iter().chain(&self.beside)
    }

    /// The blocks with their panes, and whether each has the keyboard: the one in front, if the terminals have it.
    pub fn lit_blocks(&self, has_keyboard: bool) -> impl Iterator<Item = (u32, [i32; 4], bool)> {
        let front = self.front.pane;
        self.places().filter_map(move |place| Some((place.pane, place.block?, has_keyboard && place.pane == front)))
    }

    /// Where this pane is, or the one in front if this doesn't show.
    pub fn place(&self, pane: u32) -> &Place {
        self.beside.iter().find(|place| place.pane == pane).unwrap_or(&self.front)
    }

    /// The pane here. None between two of them, and around them.
    pub fn under(&self, at: [f64; 2]) -> Option<u32> {
        let is_in = |place: &&Place| {
            let Some([left, top, width, height]) = place.block else { return true };
            let [within, below] =
                [[left, width], [top, height]].map(|[from, long]| f64::from(from)..f64::from(from + long));
            within.contains(&at[0]) && below.contains(&at[1])
        };
        self.places().find(is_in).map(|place| place.pane)
    }

    /// Whether these panes have the least that a terminal can be used with.
    pub fn has_room(&self, panes: [u32; 2]) -> bool {
        let mut places = self.places().filter(|place| panes.contains(&place.pane));
        places.all(|Place { grid, .. }| i32::from(grid.cols) >= LEAST[0] && i32::from(grid.rows) >= LEAST[1])
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The area that a box over a terminal is centered in, without a row of panes on its last line.
    pub const fn middle(&self, place: &Place) -> [i32; 4] {
        let [left, top, width, height] = place.inside;
        [left, top, width, if place.block.is_some() { height } else { self.floor.at[1] - top }]
    }

    /// The same for a box over all of them that show.
    pub fn middle_of_all(&self) -> [i32; 4] {
        let corners = self.places().map(|place| {
            let [left, top, width, height] = self.middle(place);
            [left, top, left + width, top + height]
        });
        let around = |all: [i32; 4], one: [i32; 4]| {
            [all[0].min(one[0]), all[1].min(one[1]), all[2].max(one[2]), all[3].max(one[3])]
        };
        let [left, top, right, bottom] = corners.reduce(around).unwrap_or_default();
        [left, top, right - left, bottom - top]
    }

    /// A terminal alone has all the room below the tabs. The row of panes is where it would be beside the panel, so
    /// that it doesn't move when the panel opens. What is left of a line is above it.
    fn alone(pane: u32, &Given { size, scale, tabs, cell, capital, has_strip, .. }: &Given<'_>) -> Self {
        let [width, height] = size.map(near);
        let (top, origin) = (i32::from(row::height(tabs, scale)), origin(tabs, scale));
        let mut grid = grid_size(size, origin, cell);
        let (first, high) = (i32::from(origin[1]), i32::from(cell[1]));
        // Even a single pane has the row if its session has a name: a second one moves nothing, and one can always see
        // which it is. A plain terminal has all the lines.
        let line = if has_strip {
            let line = row_of_windows(height, cell[1], capital, scale);
            grid.rows = u16::try_from((line - first) / high).unwrap_or(1).max(1);
            line
        } else {
            first + i32::from((grid.rows - 1).max(1)) * high
        };
        let floor = Floor {
            at: [i32::from(origin[0]), line],
            cell: cell.map(i32::from),
            columns: grid.cols.into(),
            right: width,
        };
        let front = Place { pane, block: None, inside: [0, top, width, (height - top).max(0)], origin, grid };
        Self { cell, front, beside: vec![], lines: vec![], floor }
    }

    /// Beside the panel, or beside each other, they are blocks, with the row of panes below them.
    fn blocks(given: &Given<'_>) -> Self {
        let &Given { shape, front, size, scale, tabs, aside, cell, capital, has_strip, .. } = given;
        let [width, height] = size.map(near);
        let [gap, padding] = [GAP, PADDING].map(|length| i32::from(whole(length * scale)));
        let under = if has_strip { under(cell[1], scale) } else { gap };
        let row = i32::from(row::height(tabs, scale));
        // With no tabs the handle of the window is above them, since each of several terminals has one of its own, and
        // the icon of the panel, which begins as far down when it's beside them.
        let top = if row == 0 { pin::band(0, scale).into() } else { row + gap };
        let left = gap;
        let right = (width - near(aside) - gap).max(left);
        let bottom = (height - under).max(top);
        let least = [0, 1].map(|axis| LEAST[axis] * i32::from(cell[axis]) + 2 * padding);
        let (mut areas, mut lines) = (vec![], vec![]);
        let cut = Cut { gap, least, cell, around: 2 * padding };
        cut.share(shape, [left, top, right - left, bottom - top], &mut areas, &mut lines);
        let mut beside: Vec<_> = areas.into_iter().map(|(pane, area)| Place::block(pane, area, cell, scale)).collect();
        // There's always one.
        let at = beside.iter().position(|place| place.pane == front).unwrap_or(0);
        let front = beside.remove(at);
        let [wide, high] = cell.map(i32::from);
        let floor = if has_strip {
            let line = row_of_windows(height, cell[1], capital, scale);
            let columns = ((right - left - 2 * padding) / wide).max(1);
            Floor { at: [left + padding, line], cell: [wide, high], columns, right }
        } else {
            let [across, down] = front.origin.map(i32::from);
            let bottom_line = down + i32::from(front.grid.rows - 1) * high;
            let [start, _, long, _] = front.inside;
            Floor {
                at: [across, bottom_line],
                cell: [wide, high],
                columns: front.grid.cols.into(),
                right: start + long,
            }
        };
        Self { cell, front, beside, lines, floor }
    }
}

impl Place {
    /// Where a line along the top of it starts, and its length. In a block it's between the corners.
    pub fn top(&self, scale: f32) -> [i32; 3] {
        let [left, top, width, _] = self.inside;
        let corner = if self.block.is_some() { i32::from(whole(RADIUS * scale)) } else { 0 };
        [left + corner, top, (width - 2 * corner).max(0)]
    }

    fn block(pane: u32, area: [i32; 4], cell: [u16; 2], scale: f32) -> Self {
        let [left, top, width, height] = area;
        let (line, padding) = (border(scale), i32::from(whole(PADDING * scale)));
        // In one that has hardly room for a cell, the space around that is what gets less.
        let padding = [0, 1].map(|axis| padding.min((area[2 + axis] - i32::from(cell[axis])) / 2).max(0));
        let fit = |axis: usize| {
            let room = (area[2 + axis] - 2 * padding[axis]).max(0);
            u16::try_from(room / i32::from(cell[axis])).unwrap_or(u16::MAX).max(1)
        };
        Self {
            pane,
            block: Some(area),
            inside: [left + line, top + line, (width - 2 * line).max(0), (height - 2 * line).max(0)],
            origin: [left + padding[0], top + padding[1]].map(|at| i16::try_from(at).unwrap_or(i16::MAX)),
            grid: Size { cols: fit(0), rows: fit(1), cell },
        }
    }
}

/// Cuts an area in the parts of a shape.
struct Cut {
    gap: i32,
    /// The least width and height of a part.
    least: [i32; 2],
    cell: [u16; 2],
    /// The space around the cells of a terminal.
    around: i32,
}

impl Cut {
    fn share(&self, shape: &Shape, area: [i32; 4], parts: &mut Vec<(u32, [i32; 4])>, lines: &mut Vec<Line>) {
        let Two { down, share, first, second, .. } = match shape {
            Shape::One(pane) => return parts.push((*pane, area)),
            Shape::Two(two) => &**two,
        };
        let axis = usize::from(*down);
        let room = (area[2 + axis] - self.gap).max(0);
        #[expect(clippy::cast_possible_truncation, reason = "a screen has a few thousand pixels")]
        let wanted = (f64::from(room) * share).round() as i32;
        let [least, other] = [first, second].map(|part| self.least(part, axis));
        // With no room for both, each has as much of it as it needs of all. By their shares those that were halved most
        // often would have nothing.
        let (both, part) = (i64::from(least + other), i64::from(room) * i64::from(least));
        let cramped = || i32::try_from(part / both.max(1)).unwrap_or(0);
        let long = if least + other <= room { wanted.clamp(least, room - other) } else { cramped() };
        let (mut one, mut next) = (area, area);
        one[2 + axis] = long;
        next[axis] += long + self.gap;
        next[2 + axis] = room - long;
        let mut between = area;
        between[axis] += long;
        between[2 + axis] = self.gap;
        lines.push(Line {
            between: Shape::beside_line(first, second),
            down: *down,
            area: between,
            from: area[axis],
            room,
            least: [least, other],
            cell: self.cell[axis].into(),
            around: self.around,
        });
        self.share(first, one, parts, lines);
        self.share(second, next, parts, lines);
    }

    /// The least length of a shape across, or down.
    fn least(&self, shape: &Shape, axis: usize) -> i32 {
        let Shape::Two(two) = shape else { return self.least[axis] };
        let [first, second] = [&two.first, &two.second].map(|part| self.least(part, axis));
        if usize::from(two.down) == axis { first + self.gap + second } else { first.max(second) }
    }
}

/// The space between the bottom of the block and that of the window, for the row of panes.
fn under(cell: u16, scale: f32) -> i32 {
    let least = LEAST_FOOT + GAP - BORDER;
    (i32::from(cell) + 2 * i32::from(whole(AIR * scale))).max(whole(least * scale).into())
}

/// The top of the row of panes, in a window of this height. Its letters are in the middle of the space below the block,
/// not its cell, where letters stand higher than the middle.
fn row_of_windows(height: i32, cell: u16, capital: [i32; 2], scale: f32) -> i32 {
    height - under(cell, scale) / 2 - i32::midpoint(capital[0], capital[1])
}

/// The height of the panel's foot beside a terminal with cells of this height. The line above it goes on from the lower
/// border of a terminal with a row of panes, in any font.
pub fn foot(cell: u16, scale: f32) -> i32 {
    under(cell, scale) - i32::from(whole(GAP * scale)) + border(scale)
}

fn near(length: u32) -> i32 {
    i32::try_from(length).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::Font;
    use sofya_panes::{Side, Splits, Spot};

    const SIZE: [u32; 2] = [3396, 2106];
    const ASIDE: u32 = 736;

    /// A terminal beside the panel. The font size is in logical pixels.
    fn given(font_size: f32, scale: f32) -> Given<'static> {
        let font = Font::new((font_size * scale).into());
        let (cell, capital) = (font.metrics().cell, font.metrics().capital());
        Given {
            shape: &Shape::One(1),
            front: 1,
            is_split: false,
            size: SIZE,
            scale,
            tabs: 3,
            aside: ASIDE,
            cell,
            capital,
            has_strip: true,
        }
    }

    #[test]
    fn a_terminal_alone_fills_its_window_and_has_no_border() {
        for (tabs, has_strip) in [(1, false), (1, true), (3, false), (3, true)] {
            let given = Given { tabs, has_strip, aside: 0, ..given(13.0, 2.0) };
            let layout = Layout::new(&given);
            let (&Place { block, inside, origin: start, grid, .. }, floor) = (layout.front(), layout.floor);
            let top = i32::from(row::height(tabs, 2.0));
            assert_eq!((block, inside), (None, [0, top, 3396, 2106 - top]));
            assert_eq!(start, origin(tabs, 2.0));
            let all = grid_size(SIZE, start, given.cell);
            assert_eq!([grid.cols, grid.rows], [all.cols, all.rows - u16::from(has_strip)]);
            assert_eq!((floor.at[0], floor.right), (start[0].into(), 3396));
            if !has_strip {
                let last = i32::from(start[1]) + i32::from(all.rows - 1) * i32::from(given.cell[1]);
                assert_eq!(floor.at[1], last, "its last line");
            }
        }
    }

    #[test]
    fn the_row_of_windows_is_as_low_with_the_panel_as_without_it_in_a_window_of_any_height() {
        for (scale, font_size) in [(1.0, 9.0), (1.0, 19.0), (1.5, 13.0), (2.0, 13.0), (2.0, 19.0), (2.0, 47.0)] {
            let given = given(font_size, scale);
            for height in 900..1100 {
                let given = Given { size: [3396, height], ..given };
                let [alone, beside] = [0, ASIDE].map(|aside| Layout::new(&Given { aside, ..given }));
                assert_eq!(alone.floor.at[1], beside.floor.at[1], "{font_size} at {scale}, {height} high");
                let high = i32::from(given.cell[1]);
                let over =
                    alone.floor.at[1] - i32::from(alone.front.origin[1]) - i32::from(alone.front.grid.rows) * high;
                assert!((0..high).contains(&over), "what's left over it is less than a line: {over}");
            }
        }
    }

    #[test]
    fn beside_the_panel_it_is_a_block_as_far_from_it_as_from_the_window() {
        let Layout { front: Place { block, origin, grid, .. }, floor, .. } = Layout::new(&given(13.0, 2.0));
        let [left, top, width, height] = block.unwrap();
        assert_eq!([left, top, left + width], [16, 68, 3396 - 736 - 16]);
        assert_eq!(origin, [46, 98]);
        let [right, bottom] = [0, 1]
            .map(|axis| i32::from(origin[axis]) + i32::from([grid.cols, grid.rows][axis]) * i32::from(grid.cell[axis]));
        assert!((0..=30 + i32::from(grid.cell[0])).contains(&(left + width - right)), "{right}");
        assert!(right <= left + width - 30 && bottom <= top + height - 30, "its text is as far from every side");
        assert_eq!((floor.at[0], floor.columns), (46, grid.cols.into()), "the row begins and ends where the text does");
    }

    /// One line goes all the way: the lower border of the terminal, and the line above the foot of the panel.
    #[test]
    fn the_foot_of_the_panel_goes_on_from_the_border_of_the_terminal_in_any_font() {
        for scale in [1.0, 1.5, 2.0] {
            for font_size in [4.0, 9.0, 13.0, 19.0, 20.5, 47.0, 100.0] {
                let given = given(font_size, scale);
                let [_, top, _, height] = Layout::new(&given).front.block.unwrap();
                let foot = foot(given.cell[1], scale);
                let panel = near(SIZE[1]) - i32::from(whole(GAP * scale));
                assert_eq!(top + height - border(scale), panel - foot, "{font_size} at {scale}");
                assert!(foot >= whole(LEAST_FOOT * scale).into(), "the letters of the foot have room");
            }
        }
    }

    #[test]
    fn the_row_of_windows_has_as_much_above_its_letters_as_below() {
        for scale in [1.0, 2.0] {
            for font_size in [4.0, 9.0, 13.0, 19.0, 20.5, 47.0, 100.0] {
                let given = given(font_size, scale);
                let Layout { front: Place { block, .. }, floor, .. } = Layout::new(&given);
                let [_, top, _, height] = block.unwrap();
                let bottom = near(SIZE[1]);
                let [first, last] = given.capital.map(|at| floor.at[1] + at);
                let (above, below) = (first - (top + height), bottom - last);
                assert!((above - below).abs() <= 2, "{font_size} at {scale}: {above} above and {below} below");
                assert!(floor.at[1] >= top + height, "its line is under the border");
                assert!(floor.at[1] + floor.cell[1] <= bottom, "and in the window");
            }
        }
    }

    /// A terminal with no row of panes reaches as far down as the panel, which has one height in all tabs.
    #[test]
    fn without_a_row_the_terminal_ends_where_the_panel_does() {
        let given = Given { has_strip: false, ..given(19.0, 2.0) };
        let Layout { front: Place { block, grid, inside, .. }, floor, .. } = Layout::new(&given);
        let [left, top, width, height] = block.unwrap();
        assert_eq!(top + height, 2106 - 16);
        assert!(floor.at[1] + floor.cell[1] <= top + height - 30, "Control B lights its last line");
        assert_eq!(floor.right, left + width - 2, "and not the border");
        assert_eq!(inside, [left + 2, top + 2, width - 4, height - 4]);
        assert!(grid.rows > Layout::new(&Given { has_strip: true, ..given }).front.grid.rows);
    }

    #[test]
    fn a_window_being_minimized_is_no_problem() {
        for size in [[1, 1], [900, 40], [20, 900], [800, 200]] {
            for aside in [0, 736] {
                let Place { grid, inside, .. } = Layout::new(&Given { size, aside, ..given(13.0, 2.0) }).front;
                assert!(grid.cols >= 1 && grid.rows >= 1);
                assert!(inside[2] >= 0 && inside[3] >= 0, "{size:?}: {inside:?}");
            }
        }
    }

    /// 1 at the left of 2, which is over 3.
    fn three([across, down]: [f64; 2]) -> Shape {
        let second = format!(r#"{{"down":{down},"first":2,"second":3}}"#);
        let text = format!(r#"{{"windows":[{{"shape":{{"across":{across},"first":1,"second":{second}}}}}]}}"#);
        serde_json::from_str::<Splits>(&text).unwrap().shapes().next().unwrap().clone()
    }

    #[test]
    fn a_line_goes_with_the_mouse_by_whole_cells_and_leaves_room_for_all() {
        let shown = |shape: &Shape| Layout::new(&Given { shape, is_split: true, ..given(13.0, 2.0) });
        let shape = three([0.5, 0.5]);
        let layout = shown(&shape);
        let line = |layout: &Layout, between| *layout.lines().iter().find(|line| line.between == between).unwrap();
        assert_eq!(layout.lines().len(), 2);
        let first = line(&layout, [1, 2]);
        let [left, _, width, _] = first.area;
        let [one, other] = [1, 2].map(|pane| layout.place(pane).block.unwrap());
        assert_eq!([left, width], [one[0] + one[2], other[0] - one[0] - one[2]], "it's all that is between them");
        assert!(!first.down && line(&layout, [2, 3]).down);

        for aim in (0..3000).step_by(7) {
            for (between, axis) in [([1, 2], 0), ([2, 3], 1)] {
                let mut moved = shape.clone();
                let part = line(&layout, between).share([aim.into(); 2]).unwrap();
                assert!(moved.move_line(between[0], between[1], part));
                let after = shown(&moved);
                assert!(after.has_room([1, 2]) && after.has_room([2, 3]), "{aim}");
                if (700..1100).contains(&aim) {
                    let room = after.place(between[0]).block.unwrap()[2 + axis] - 2 * i32::from(whole(PADDING * 2.0));
                    assert_eq!(room % i32::from(after.cell[axis]), 0, "{aim}: no part of a cell is left over");
                }
                assert_eq!(line(&after, between).share([aim.into(); 2]), Some(part), "with no move it stays");
            }
        }
        let small = Given { size: [60, 60], ..given(13.0, 2.0) };
        let layout = Layout::new(&Given { shape: &shape, is_split: true, ..small });
        assert!(layout.lines().iter().all(|line| line.share([30.0; 2]).is_none()), "there's nothing to give");
    }

    #[test]
    fn only_the_block_in_front_is_lit_while_the_terminals_have_the_keyboard() {
        let layout = Layout::new(&Given { shape: &three([0.5, 0.5]), is_split: true, front: 2, ..given(13.0, 2.0) });
        let lit = |has_keyboard| {
            let lit = layout.lit_blocks(has_keyboard).filter(|(.., lit)| *lit);
            lit.map(|(pane, area, _)| (pane, Some(area))).collect::<Vec<_>>()
        };
        assert_eq!(layout.lit_blocks(true).count(), 3);
        assert_eq!(lit(true), [(2, layout.place(2).block)]);
        assert_eq!(lit(false), []);
    }

    /// Its icon is at the top of the window, and the panel begins below that.
    #[test]
    fn with_no_tabs_a_terminal_beside_the_panel_begins_where_the_panel_does() {
        let below = i32::from(pin::band(0, 2.0));
        let alone = Layout::new(&Given { tabs: 1, ..given(13.0, 2.0) });
        assert_eq!(alone.front().block.unwrap()[1], below);
        let shape = three([0.6, 0.5]);
        let several = Layout::new(&Given { shape: &shape, is_split: true, tabs: 1, ..given(13.0, 2.0) });
        assert!(several.places().filter_map(|place| place.block).any(|block| block[1] == below));
        let with_tabs = Layout::new(&given(13.0, 2.0));
        assert_eq!(
            with_tabs.front().block.unwrap()[1],
            i32::from(row::height(3, 2.0)) + 16,
            "as far as from the edges"
        );
    }

    #[test]
    fn several_fill_the_room_of_one_with_a_gap_between_them() {
        for (aside, tabs) in [(0, 1), (0, 3), (ASIDE, 1), (ASIDE, 3)] {
            let given = Given { tabs, aside, ..given(13.0, 2.0) };
            let shape = three([0.6, 0.5]);
            let layout = Layout::new(&Given { shape: &shape, is_split: true, front: 2, ..given });
            assert_eq!(
                layout.places().map(|place| place.pane).collect::<Vec<_>>(),
                [2, 1, 3],
                "the one in front first"
            );
            let [second, first, third] = [0, 1, 2].map(|at| layout.places().nth(at).unwrap().block.unwrap());
            let right = near(SIZE[0] - aside) - 16;
            let top = i32::from(row::height(tabs, 2.0)) + if tabs == 1 { 36 } else { 16 };
            assert_eq!([first[0], first[1]], [16, top]);
            assert_eq!([second[0], second[1]], [first[0] + first[2] + 16, top]);
            assert_eq!([third[0], third[1]], [second[0], top + second[3] + 16]);
            assert_eq!([second[0] + second[2], third[0] + third[2]], [right; 2]);
            assert_eq!(first[1] + first[3], third[1] + third[3]);
            assert!((first[2] * 10 - (first[2] + second[2]) * 6).abs() <= 10, "six tenths: {first:?} {second:?}");
            assert!((second[3] - third[3]).abs() <= 1);
            let one = Layout::new(&Given { aside: ASIDE, ..given });
            assert_eq!(layout.floor.at[1], one.floor.at[1], "the row of windows stays where it is");
            assert_eq!((layout.floor.at[0], layout.floor.right), (46, right), "and goes from one side to the other");
        }
    }

    #[test]
    fn with_no_row_of_windows_control_b_lights_the_last_line_of_the_one_in_front() {
        let shape = three([0.5, 0.5]);
        for front in [1, 2, 3] {
            let given = Given { shape: &shape, is_split: true, front, has_strip: false, aside: 0, ..given(13.0, 2.0) };
            let Layout { front: Place { pane, inside, origin, grid, .. }, floor, .. } = Layout::new(&given);
            assert_eq!(pane, front);
            assert_eq!((floor.at[0], floor.columns), (origin[0].into(), grid.cols.into()));
            assert_eq!(floor.at[1], i32::from(origin[1]) + i32::from(grid.rows - 1) * i32::from(grid.cell[1]));
            assert_eq!(floor.right, inside[0] + inside[2]);
        }
    }

    #[test]
    fn no_line_goes_so_far_that_a_terminal_has_no_room_and_a_tiny_window_is_no_problem() {
        for shares in [[0.02, 0.98], [0.98, 0.02], [0.5, 0.5]] {
            let shape = three(shares);
            for size in [SIZE, [900, 500], [300, 200], [40, 900], [1, 1]] {
                for aside in [0, 736] {
                    let given = Given { shape: &shape, is_split: true, front: 3, size, aside, ..given(13.0, 2.0) };
                    let layout = Layout::new(&given);
                    assert_eq!(layout.places().count(), 3);
                    for Place { grid, inside, block, .. } in layout.places() {
                        assert!(grid.cols >= 1 && grid.rows >= 1 && inside[2] >= 0 && inside[3] >= 0, "{size:?}");
                        let [.., width, height] = block.unwrap();
                        assert!(width >= 0 && height >= 0, "{size:?}: {block:?}");
                        let has_room = size[0] - aside.min(size[0]) >= 800 && size[1] >= 500;
                        assert!(!has_room || grid.cols >= 10 && grid.rows >= 2, "{size:?} {shares:?}: {grid:?}");
                    }
                }
            }
        }
    }

    /// Else nothing would tell it from a terminal alone, and what it hides would be forgotten.
    #[test]
    fn one_that_has_all_the_room_keeps_its_border_and_the_room_of_all() {
        let halves = three([0.5, 0.5]);
        for (tabs, aside) in [(1, 0), (3, 0), (1, ASIDE)] {
            let given = Given { tabs, aside, is_split: true, ..given(13.0, 2.0) };
            let both = Layout::new(&Given { shape: &halves, ..given });
            let one = Layout::new(&given);
            let blocks: Vec<_> = both.places().map(|place| place.block.unwrap()).collect();
            let [left, top, width, height] = one.front.block.unwrap();
            assert_eq!([left, top, height], [blocks[0][0], blocks[0][1], blocks[0][3]]);
            assert_eq!(left + width, blocks[1][0] + blocks[1][2]);
        }
    }

    #[test]
    fn a_window_can_be_too_small_for_all_that_shows() {
        let three = three([0.5, 0.5]);
        let has_room = |size, panes| {
            Layout::new(&Given { size, shape: &three, is_split: true, ..given(13.0, 2.0) }).has_room(panes)
        };
        assert!(has_room(SIZE, [1, 2]) && has_room(SIZE, [2, 3]));
        assert!(!has_room([300, SIZE[1]], [1, 2]) && !has_room([SIZE[0], 330], [2, 3]));
        assert!(has_room([SIZE[0], 330], [1, 1]), "the first one has all the height");
    }

    /// Each new one halves the last, so those would get the least, and with less room than all need even nothing.
    #[test]
    fn with_too_little_room_all_get_less_and_none_is_over_another_or_out_of_its_border() {
        let beside = |of, side| Spot { of, whole: false, with: None, side, share: 0.5 };
        let mut shape = three([0.4, 0.4]);
        for (of, side) in [(3, Side::Right), (4, Side::Right), (5, Side::Right), (6, Side::Right)] {
            shape = shape.with(of + 1, beside(of, side)).unwrap();
        }
        for of in 7..11 {
            shape = shape.with(of + 1, beside(of, Side::Down)).unwrap();
        }
        for (width, aside) in [(1920, 0), (1920, 720), (1920, 1200), (900, 0)] {
            let size = [width, 1280];
            let given = Given { shape: &shape, is_split: true, size, aside, tabs: 1, ..given(13.0, 2.0) };
            let layout = Layout::new(&given);
            let areas: Vec<_> = layout.places().map(|place| (place, place.block.unwrap())).collect();
            assert_eq!(areas.len(), 11);
            let narrow: Vec<_> = (4..=7).map(|pane| layout.place(pane).grid.cols).collect();
            assert!(narrow.iter().max().unwrap() - narrow.iter().min().unwrap() <= 1, "{size:?} {aside}: {narrow:?}");
            for (place, [left, top, width, height]) in &areas {
                let [across, down] = place.origin.map(i32::from);
                let Size { cols, rows, cell } = place.grid;
                let end = [across + i32::from(cols * cell[0]), down + i32::from(rows * cell[1])];
                assert!(across >= *left && down >= *top, "{size:?} {aside}: {place:?}");
                assert!(end[0] <= left + width && end[1] <= top + height, "{size:?} {aside}: {place:?}");
                assert!(left + width <= near(size[0] - aside) && top + height <= near(size[1]), "{place:?}");
                let others = areas.iter().filter(|(other, _)| other.pane != place.pane);
                for (_, [x, y, wide, high]) in others {
                    let is_apart = x + wide <= *left || left + width <= *x || y + high <= *top || top + height <= *y;
                    assert!(is_apart, "{size:?} {aside}: {place:?}");
                }
            }
        }
    }

    #[test]
    fn the_mouse_is_over_what_is_under_it() {
        let shape = three([0.5, 0.5]);
        let of = |front| Layout::new(&Given { shape: &shape, front, is_split: true, aside: 0, ..given(13.0, 2.0) });
        let layout = of(1);
        for place in layout.places() {
            let [left, top, width, height] = place.block.unwrap().map(f64::from);
            assert_eq!(layout.under([left, top]), Some(place.pane));
            assert_eq!(layout.under([left + width - 1.0, top + height - 1.0]), Some(place.pane));
            assert_ne!(layout.under([left + width, top]), Some(place.pane), "the space between");
        }
        assert_eq!(layout.under([0.0, 0.0]), None);
    }
}
