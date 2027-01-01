//! What a window gets ahead of time, so that it can scroll before the server answers.
//!
//! Only a window far away asks for it, where each answer takes a while. It gets the rows that are out of sight around
//! the screen, a few screens of them. What can still change isn't among them.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::Line;

/// How many rows of this width a window keeps at most. The server never has it keep more, and another machine could send
/// anything. Both sides count on it, so it's a part of version 12 as its bytes are.
#[must_use]
pub fn most_rows(cols: usize) -> usize {
    (1 << 20) / cols.max(64)
}

/// Where the next screen is. Comes before each `Screen` for which this changed.
///
/// Rows are counted from the first one that the terminal ever had, so that a number stays with its row when older ones
/// are dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stand {
    /// Grows when the rows change in another way, as when they wrap at another width. The `Rows` of another age are of
    /// no use any more.
    pub age: u32,
    /// The first row of the screen.
    pub top: u64,
    /// How many requests to scroll, by the wheel or by `Request::Scroll`, this window has been answered with that
    /// screen.
    pub moves: u64,
    /// Whether the wheel scrolls. It may also be for the program.
    pub scrolls: bool,
}

/// Rows that are out of sight, or were.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rows {
    pub age: u32,
    /// The number of the first of these `lines`. They come right before or after those that the window has, or take their
    /// place.
    pub first: u64,
    /// Their `row` counts from `first`. None says what is selected.
    pub lines: Vec<Line>,
    /// Those where a prompt begins, by their numbers.
    pub prompts: Vec<u64>,
    /// Which rows to keep, of all that came.
    pub keep: Range<u64>,
}
