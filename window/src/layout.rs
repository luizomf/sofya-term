//! Where the terminal is in its window, with the border around it when it's a block, and the row with the panes of its
//! session. All in pixels.

use sofya_wire::Size;

use crate::{
    block::{BORDER, GAP, PADDING, RADIUS, border},
    row::{self, whole},
    window::{grid_size, origin},
};

/// In logical pixels: the space above and below the row of panes.
const AIR: f32 = 8.0;
/// The least height of the panel's foot.
const LEAST_FOOT: f32 = 24.0;

/// What the layout depends on.
#[derive(Clone, Copy, Debug)]
pub struct Given {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The corner and the size of the block with its border. None if the terminal is alone.
    pub block: Option<[i32; 4]>,
    /// The corner and the size of the terminal, inside of the border.
    pub inside: [i32; 4],
    pub origin: [i16; 2],
    /// Without the row of panes, if there's one.
    pub grid: Size,
    pub floor: Floor,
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
        Self { block: None, inside: [0; 4], origin: [0; 2], grid, floor: Floor::default() }
    }
}

impl Layout {
    pub fn new(given: &Given) -> Self {
        if given.aside == 0 { Self::alone(given) } else { Self::beside(given) }
    }

    /// The area that a box over the terminal is centered in, without a row of panes on its last line.
    pub const fn middle(&self) -> [i32; 4] {
        let [left, top, width, height] = self.inside;
        [left, top, width, if self.block.is_some() { height } else { self.floor.at[1] - top }]
    }

    /// Where a line along the top of the terminal starts, and its length. In a block it's between the corners.
    pub fn top(&self, scale: f32) -> [i32; 3] {
        let [left, top, width, _] = self.inside;
        let corner = if self.block.is_some() { i32::from(whole(RADIUS * scale)) } else { 0 };
        [left + corner, top, (width - 2 * corner).max(0)]
    }

    /// A terminal alone has all the room below the tabs. The row of panes is where it would be beside the panel, so
    /// that it doesn't move when the panel opens. What is left of a line is above it.
    fn alone(&Given { size, scale, tabs, cell, capital, has_strip, .. }: &Given) -> Self {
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
        Self { block: None, inside: [0, top, width, (height - top).max(0)], origin, grid, floor }
    }

    /// Beside the panel it's a block, with the row of panes below it.
    fn beside(given: &Given) -> Self {
        let &Given { size, scale, tabs, aside, cell, capital, has_strip } = given;
        let [width, height] = size.map(near);
        let [gap, padding] = [GAP, PADDING].map(|length| i32::from(whole(length * scale)));
        let under = if has_strip { under(cell[1], scale) } else { gap };
        let (left, top) = (gap, i32::from(row::height(tabs, scale)) + gap);
        let right = (width - near(aside) - gap).max(left);
        let bottom = (height - under).max(top);
        let line = border(scale);
        let start = [left + padding, top + padding];
        let room = [right - padding - start[0], bottom - padding - start[1]];
        let fit = |axis: usize| u16::try_from(room[axis].max(0) / i32::from(cell[axis])).unwrap_or(u16::MAX).max(1);
        let grid = Size { cols: fit(0), rows: fit(1), cell };
        let [wide, high] = cell.map(i32::from);
        let floor = if has_strip {
            let line = row_of_windows(height, cell[1], capital, scale);
            Floor { at: [start[0], line], cell: [wide, high], columns: grid.cols.into(), right }
        } else {
            let last = start[1] + i32::from(grid.rows - 1) * high;
            Floor { at: [start[0], last], cell: [wide, high], columns: grid.cols.into(), right: right - line }
        };
        Self {
            block: Some([left, top, right - left, bottom - top]),
            inside: [left + line, top + line, (right - left - 2 * line).max(0), (bottom - top - 2 * line).max(0)],
            origin: start.map(|at| i16::try_from(at).unwrap_or(i16::MAX)),
            grid,
            floor,
        }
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

    const SIZE: [u32; 2] = [3396, 2106];
    const ASIDE: u32 = 736;

    /// The font size is in logical pixels.
    fn given(font_size: f32, scale: f32) -> Given {
        let font = Font::new((font_size * scale).into());
        let (cell, capital) = (font.metrics().cell, font.metrics().capital());
        Given { size: SIZE, scale, tabs: 3, aside: ASIDE, cell, capital, has_strip: true }
    }

    #[test]
    fn a_terminal_alone_fills_its_window_and_has_no_border() {
        for (tabs, has_strip) in [(1, false), (1, true), (3, false), (3, true)] {
            let given = Given { tabs, has_strip, aside: 0, ..given(13.0, 2.0) };
            let Layout { block, inside, origin: start, grid, floor } = Layout::new(&given);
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
                let over = alone.floor.at[1] - i32::from(alone.origin[1]) - i32::from(alone.grid.rows) * high;
                assert!((0..high).contains(&over), "what's left over it is less than a line: {over}");
            }
        }
    }

    #[test]
    fn beside_the_panel_it_is_a_block_as_far_from_it_as_from_the_window() {
        let Layout { block, origin, grid, floor, .. } = Layout::new(&given(13.0, 2.0));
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
                let [_, top, _, height] = Layout::new(&given).block.unwrap();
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
                let Layout { block, floor, .. } = Layout::new(&given);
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
        let Layout { block, grid, floor, inside, .. } = Layout::new(&given);
        let [left, top, width, height] = block.unwrap();
        assert_eq!(top + height, 2106 - 16);
        assert!(floor.at[1] + floor.cell[1] <= top + height - 30, "Control B lights its last line");
        assert_eq!(floor.right, left + width - 2, "and not the border");
        assert_eq!(inside, [left + 2, top + 2, width - 4, height - 4]);
        assert!(grid.rows > Layout::new(&Given { has_strip: true, ..given }).grid.rows);
    }

    #[test]
    fn a_window_being_minimized_is_no_problem() {
        for size in [[1, 1], [900, 40], [20, 900], [800, 200]] {
            for aside in [0, 736] {
                let Layout { grid, inside, .. } = Layout::new(&Given { size, aside, ..given(13.0, 2.0) });
                assert!(grid.cols >= 1 && grid.rows >= 1);
                assert!(inside[2] >= 0 && inside[3] >= 0, "{size:?}: {inside:?}");
            }
        }
    }
}
