//! What crosses the socket between the server, which keeps a shell and its screen, and a
//! window, which shows it: requests in, frames out.
//!
//! This is the only thing the two share. The server knows nothing of fonts, windows or
//! which key a person pressed on what keyboard; a window knows nothing of escape sequences.

// A panic here takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

mod frame;
mod place;
mod post;

use serde::{Deserialize, Serialize};

pub use frame::{Cell, Cursor, Frame, Line, Look, Shape, Underline, Update};
pub use place::{Place, listen};
pub use post::Inbox;
pub use post::pack;

/// Both sides must agree on it. Any change to the messages changes it.
pub const VERSION: u32 = 2;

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
    Paste(String),
    Pointer(Pointer),
    /// The answer is a `Clipboard`, or nothing when no text is selected.
    Copy,
    /// What's at this column and row? The answer is a `Link`.
    Find([u16; 2]),
    /// Whether the window has the keyboard.
    Focus(bool),
    Resize(Size),
}

/// What the server answers. When the shell ends, it hangs up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Update(Update),
    /// Text for the clipboard: what was selected, or what a program copied.
    Clipboard(String),
    Link(Option<Link>),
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

/// The mouse. The server knows whether the program asked for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pointer {
    pub act: Act,
    /// In pixels, from the corner of the first cell. A drag may go outside.
    pub at: [i32; 2],
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    Press(Button),
    Release(Button),
    Move,
    /// By so many lines, up being negative.
    Wheel(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub address: String,
    /// The column and row of its first cell.
    pub start: [u16; 2],
    /// It goes on in the next row when it has more than fit.
    pub cells: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Press,
    Repeat,
    Release,
}
