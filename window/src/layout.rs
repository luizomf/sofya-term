//! Where the terminal is in its window, with what goes by it: the block around it when something stands beside it, and
//! the line for the windows of its session. All in pixels.

use sofya_wire::Size;

use crate::{
    block::{BORDER, GAP, PADDING, RADIUS, border},
    row::{self, whole},
    window::{grid_size, origin},
};

/// In logical pixels, around the row of the windows of a session: above its line, and below it.
const AIR: f32 = 8.0;
/// The least that the foot of the panel takes, for its letters.
const LEAST_FOOT: f32 = 24.0;

/// All that it depends on.
#[derive(Clone, Copy, Debug)]
pub struct Given {
    /// Of the window.
    pub size: [u32; 2],
    pub scale: f32,
    /// How many tabs there are in their row.
    pub tabs: usize,
    /// How much of the width is only the panel's. With none the terminal is alone.
    pub aside: u32,
    /// Of the terminal's font: a cell, and where a capital starts and ends in it, from its top.
    pub cell: [u16; 2],
    pub capital: [i32; 2],
    /// Whether the windows of the session have a row.
    pub has_strip: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The block that it is, with its border: the corner and the size. None for one that is alone.
    pub block: Option<[i32; 4]>,
    /// All that's the terminal's, without the border: the corner and the size.
    pub inside: [i32; 4],
    /// Where the first cell is.
    pub origin: [i16; 2],
    /// Without the line for the windows of a session, if they have one.
    pub grid: Size,
    pub floor: Floor,
}

/// The line for the windows of the session, or where it would be: the last one of the terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Floor {
    /// Its corner, and the size of a cell.
    pub at: [i32; 2],
    pub cell: [i32; 2],
    pub columns: i32,
    /// How far to the right it goes, past the last column.
    pub right: i32,
}

/// Until the window says how it is.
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

    /// What a box over the terminal is in the middle of. A row of windows on its last line is no part of it.
    pub const fn middle(&self) -> [i32; 4] {
        let [left, top, width, height] = self.inside;
        [left, top, width, if self.block.is_some() { height } else { self.floor.at[1] - top }]
    }

    /// Along the top of the terminal: where a line starts, and how long it is. In a block it's between the corners.
    pub fn top(&self, scale: f32) -> [i32; 3] {
        let [left, top, width, _] = self.inside;
        let corner = if self.block.is_some() { i32::from(whole(RADIUS * scale)) } else { 0 };
        [left + corner, top, (width - 2 * corner).max(0)]
    }

    /// The terminal has all that there is under the tabs. The row of the windows is where it is beside the panel, for it not to
    /// move when that comes and goes: what's left of a line stands over it, and not under.
    fn alone(&Given { size, scale, tabs, cell, capital, has_strip, .. }: &Given) -> Self {
        let [width, height] = size.map(near);
        let (top, origin) = (i32::from(row::height(tabs, scale)), origin(tabs, scale));
        let mut grid = grid_size(size, origin, cell);
        let (first, high) = (i32::from(origin[1]), i32::from(cell[1]));
        // Even with one window that has a name: a second one moves nothing, and which one it is can always be read. A
        // plain terminal has all of the lines.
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

    /// It's a block, as what stands beside it is, and the line of the windows is under it.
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

/// From the bottom of the block to that of the window, for the row of the windows under it.
fn under(cell: u16, scale: f32) -> i32 {
    let least = LEAST_FOOT + GAP - BORDER;
    (i32::from(cell) + 2 * i32::from(whole(AIR * scale))).max(whole(least * scale).into())
}

/// The top of the row of the windows, in a window so high. It's in the middle of what's under the block by its letters, and
/// not by the cell, where they stand higher than the middle.
fn row_of_windows(height: i32, cell: u16, capital: [i32; 2], scale: f32) -> i32 {
    height - under(cell, scale) / 2 - i32::midpoint(capital[0], capital[1])
}

/// How high the foot of the panel is beside a terminal with cells so high: the line over it goes on from the border
/// that a terminal with a row under it has there, whatever the font.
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

    /// With the font in this size, in logical pixels.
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

    /// One line goes from side to side: the border under the terminal, and the one over the foot of the panel.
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

    /// A tab with no row reaches down as far as the panel does, which is as high in every tab.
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
