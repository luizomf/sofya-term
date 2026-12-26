//! What crosses the socket between the server, which keeps a shell and its screen, and a
//! window, which shows it: requests in, frames out.
//!
//! This is the only thing the two share. The server knows nothing of fonts, windows or
//! which key a person pressed on what keyboard; a window knows nothing of escape sequences.

mod frame;
mod place;
mod post;

use serde::{Deserialize, Serialize};

pub use frame::{Cell, Cursor, Frame, Line, Look, Shape, Underline, Update};
pub use place::Place;
pub use post::Inbox;
pub use post::pack;

/// Both sides must agree on it. Any change to what's in this crate changes it.
pub const VERSION: u32 = 1;

pub type Rgb = [u8; 3];

/// What a window asks of the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// The first one. The window becomes the one that's shown; another that was, is let go.
    Attach {
        version: u32,
        size: Size,
        colors: Box<Colors>,
    },
    Key(Key),
    /// What an input method made, such as "é".
    Text(String),
    Resize(Size),
    /// By so many lines, up being negative.
    Scroll(i32),
}

/// What the server answers. When the shell ends, it hangs up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Update(Update),
    /// And why.
    Refused(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    /// Of a cell, in pixels. Programs that draw pictures ask for it.
    pub cell: [u16; 2],
}

/// The window's theme. Programs ask the terminal for its colors, and change them, so the
/// server has to be told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// The 16 that have names: black, red, ..., bright white.
    pub palette: [Rgb; 16],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// The key itself, wherever the layout puts its letter, by its W3C `code`: "`KeyA`", "Enter".
    pub code: String,
    pub action: Action,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The character on the key by itself, which is what Ctrl and Alt combine with.
    pub plain: Option<char>,
    /// What the key types with Shift and the layout applied.
    pub text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Press,
    Repeat,
    Release,
}
