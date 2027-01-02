//! The messages between the server, which keeps a shell and its screen, and a window, which shows it: requests go in,
//! frames come out.
//!
//! This is all that the two share. The server knows nothing of fonts, windows or keyboard layouts, and a window knows
//! nothing of escape sequences.

// A panic here ends the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

mod ahead;
mod frame;
mod pixels;
mod post;
mod turn;

use std::{ffi::OsString, ops::RangeInclusive};

use serde::{Deserialize, Serialize};

pub use ahead::{Rows, Stand, most_rows};
pub use frame::{
    Cell, Cursor, Frame, Layer, Line, Look, Matches, Picture, Placement, Progress, Screen, Scrolled, Shape, Span,
    State, Underline,
};
pub use pixels::Pixels;
pub use post::{Inbox, pack};
pub use turn::{Activity, Capture, Details, Doing, How, Part, Past, Step, Stop, Typing, Until};

/// The versions of the messages that this build speaks.
///
/// A server lives as long as its shell, while the app may be updated, so each side has to work with an older one of the
/// other. The server writes its versions down, and the client says the newest one that both speak.
///
/// So we don't change the bytes of a message. A new message goes after the others, in a new version.
/// `docs/releasing.md` says what it takes to stop speaking the oldest ones.
pub const VERSIONS: RangeInclusive<u32> = 1..=13;

/// The most bytes of images on one screen, with four for each pixel. As much as in Ghostty, and some nine times a large
/// display. A server drops the oldest ones above this.
pub const IMAGES: usize = 320_000_000;

/// The first version with `Reply::Alternate`.
pub const ALTERNATE: u32 = 2;

/// The first version for clients that use a shell without showing it: everything from `Request::Type` and
/// `Reply::Typed` on.
pub const COMMANDS: u32 = 3;

/// The first version with `Reply::Asks`.
pub const COMING: u32 = 4;

/// The first version with `Reply::Scrolled`.
pub const SCROLLED: u32 = 5;

/// The first version with `Reply::Reported`.
pub const REPORTED: u32 = 5;

/// The first version whose server refuses `Part::Output` to a window when that would be a whole ssh session.
pub const OUTPUTS: u32 = 5;

/// The first version with `Reply::Doing`.
pub const DOING: u32 = 6;

/// The first version with `Reply::Past`.
pub const PAST: u32 = 7;

/// The first version with `Reply::Direct`.
pub const DIRECT: u32 = 8;

/// The first version with `Request::Tell`.
pub const TELL: u32 = 9;

/// The first version with `How::Quiet`. An older client is never told to wait for that.
pub const QUIET: u32 = 10;

/// The first version with `Reply::Touched`.
pub const TOUCHED: u32 = 11;

/// The first version with `Request::Ahead`.
pub const AHEAD: u32 = 12;

/// The first version with `Request::FindAny`.
pub const PATHS: u32 = 13;

#[must_use]
pub fn shared(theirs: &RangeInclusive<u32>) -> Option<u32> {
    let newest = *VERSIONS.end().min(theirs.end());
    (VERSIONS.contains(&newest) && theirs.contains(&newest)).then_some(newest)
}

/// What a program answers to `--version`, such as `sofya 0.1.0 (29bd557)`. The commit is `SOFYA_COMMIT` at build time,
/// which `tools/build.sh` sets. A plain `cargo build` has none.
#[must_use]
pub fn name_and_version(program: &str, commit: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    match commit {
        Some(commit) if !commit.is_empty() => format!("{program} {version} ({commit})\n"),
        _ => format!("{program} {version}\n"),
    }
}

/// Red, green and blue.
pub type Rgb = [u8; 3];

/// What a client asks of the server. The client may be a window or a command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// The version that the client speaks. Always the first request.
    Hello(u32),
    /// Shows the screen in this window, or changes its colors. Another window that showed it gets a `Taken`.
    Attach {
        size: Size,
        colors: Box<Colors>,
    },
    /// Stops showing the screen, and stays connected.
    Detach,
    /// The window took a `Screen`. Once it has said this, the server never has more than `UNSEEN` screens on their way
    /// to it. So a window that is far away, where megabytes of them could pile up, says it before it attaches. The
    /// socket of a local one holds little.
    Seen,
    Watch,
    /// A key press, repeat or release, for the program.
    Key(Key),
    /// A key with Command, for the programs that ask for those.
    Command(Key),
    /// Text from an input method, such as "é".
    Text(String),
    /// A paste. The answer may be a `Risky` instead.
    Paste(String),
    /// Pastes the text of a `Risky`, after its user said yes.
    PasteAnyway(String),
    Pointer(Pointer),
    /// Copies the selected text. The answer is a `Clipboard`, or nothing when nothing is selected.
    Copy,
    /// Asks for the link at this column and row. The answer is a `Link`.
    Find([u16; 2]),
    /// Whether the window has the keyboard.
    Focus(bool),
    Resize(Size),
    /// Clears the screen and what scrolled away.
    Clear,
    SelectAll,
    Scroll(Scroll),
    /// Searches for this until told otherwise, or stops if it's empty. The matches come with each screen.
    Search(String),
    Seek(Seek),
    /// Asks for the selected text, to search for it. The answer is a `Selected`, or nothing when nothing is selected.
    Selected,
    /// Types this, for a client that needn't show the shell. The answer is a `Typed`, a `Held` or a `Failed`, and the
    /// next requests of this client wait for it.
    Type(Box<Typing>),
    /// Waits for this. The answer is a `Waited` or a `Failed`. To give up, the client hangs up.
    Wait(Until),
    /// Asks for text of the screen, or of what scrolled away. The answer is a `Captured` or a `Failed`.
    Capture(Capture),
    /// Asks for the `Details` now, and again whenever they change.
    Follow,
    /// The same as `Type`, for words that only an agent should read: if none is in front when they would go, nothing is
    /// typed, since a shell would run them.
    Tell(Box<Typing>),
    /// Asks for a `Stands` before each screen where it changed, and for `Rows` while nothing else goes on. The window
    /// says `Seen` for each `Rows` too, and only then gets the next.
    Ahead,
    /// As `Find`, and also for the path of something on the machine of the server, which looks for it on the disk. That
    /// comes as the address of a file, with the number of a line after a `#` if there was one. Only for a window that can
    /// show a file of that machine, or say that it can't.
    FindAny([u16; 2]),
}

/// How many screens may be on their way to a window. An ssh in between holds megabytes, and those would be old when
/// they arrive.
pub const UNSEEN: u32 = 2;

/// What the server says. When the shell ends, it hangs up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    /// The server refuses the client, for this reason.
    Refused(String),
    Screen(Box<Screen>),
    /// A piece of a picture that the next screen shows for the first time.
    Pixels {
        /// No other picture ever has this number, not even one of another server of the same machine.
        picture: u64,
        size: [u32; 2],
        #[serde(with = "bytes")]
        pixels: Vec<u8>,
    },
    /// Another window shows the screen now. This one may attach again.
    Taken,
    Status(Box<Status>),
    /// Text for the clipboard: the selection, or what a program copied.
    Clipboard(String),
    /// The answer to a `Selected`.
    Selected(String),
    /// The answer to a `Find`.
    Link(Option<Link>),
    /// A paste that was held back, since the program would run each line of it as a command.
    Risky(String),
    /// A program rang the bell. Goes to the window that shows it, or without one to those who watch.
    Bell,
    /// A notification from a program. Goes to the same clients as a `Bell`.
    Notice(Notice),
    /// Whether a program has the alternate screen. Goes to clients that watch and speak `ALTERNATE`, at first and at
    /// each change.
    Alternate(bool),
    /// All of it was typed. The number is that of the last Enter that the shell had got by then, from anybody.
    Typed(u64),
    /// Nothing was typed: somebody else had a line begun for as long as the client would wait.
    Held,
    /// Nothing was done, for this reason.
    Failed(String),
    /// The wait is over, after the Enter with this number.
    Waited {
        turn: u64,
        how: How,
        /// Somebody gave the program something else to do meanwhile, so this may be the end of that.
        mixed: bool,
    },
    Captured {
        text: String,
        /// The beginning is missing.
        is_cut: bool,
    },
    Details(Box<Details>),
    /// A `sofya` at the other end of an ssh asks the window to show that machine. Goes to the window that shows this
    /// shell, if it speaks `COMING`.
    Asks {
        /// The word by which that `sofya` knows its own request.
        token: String,
        /// The arguments of the ssh in front, with its name first. None if there's no ssh.
        ssh: Option<Vec<OsString>>,
    },
    /// Where the next screen is in all that can be scrolled. Goes to a window that speaks `SCROLLED`, when this
    /// changes. Before the first one, nothing is out of sight.
    Scrolled(Scrolled),
    /// The `Details`, and whether a program there reports how it is (OSC 7501). A client that speaks `REPORTED` gets
    /// this instead of `Reply::Details`, also when only that changes.
    Reported {
        details: Box<Details>,
        reports: bool,
        /// When something was last printed, or else when the shell began: in milliseconds since 1970. A change of this
        /// alone isn't sent, so only the first answer is up to date.
        printed: u64,
    },
    /// More about what goes on. A follower that speaks `DOING` gets it right before the details that it belongs to, and
    /// also when only this changes.
    Doing(Doing),
    /// What an app that has just started missed. A follower that speaks `PAST` gets it right before the details that it
    /// belongs to, and also when only this changes.
    Past(Past),
    /// Whether an agent that Sofya knows has the alternate screen itself, and not a tmux where it runs. Goes to clients
    /// that watch and speak `DIRECT`, at each change. Before the first one, it's false.
    Direct(bool),
    /// Whether a window or a command ever gave the shell anything: a key, text, a paste or the mouse. Until then, all
    /// that it does is what its startup files say. A follower that speaks `TOUCHED` gets it right before the first
    /// details, and when it changes.
    Touched(bool),
    /// Goes to a window that asked for it, by `Request::Ahead`.
    Stands(Stand),
    /// The same.
    Rows(Box<Rows>),
}

/// How a shell is, for clients that don't show it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The process of the shell, or of the command that runs instead. None when neither runs.
    pub shell: Option<u32>,
    /// Its current folder.
    pub folder: Option<OsString>,
    /// The programs in front, by the names of their files, with the leader of the group first.
    pub programs: Vec<String>,
    pub title: String,
    pub shown: bool,
    /// Something was printed since a window last showed it.
    pub printed: bool,
    /// The bell rang since then.
    pub rang: bool,
}

/// Serializes bytes as one piece. One by one, a picture would take a hundred times longer.
mod bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_bytes(bytes)
    }

    pub fn deserialize<'from, D: Deserializer<'from>>(from: D) -> Result<Vec<u8>, D::Error> {
        <&[u8]>::deserialize(from).map(<[u8]>::to_vec)
    }
}

/// A desktop notification (OSC 9 or 777), as the program wrote it: it may have any characters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// Where to scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scroll {
    Top,
    Bottom,
    PageUp,
    PageDown,
    /// To the prompt before, if the shell marks them (OSC 133).
    PromptUp,
    PromptDown,
}

/// Which match to go to. The first one is the newest, and the last one is followed by the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seek {
    Older,
    Newer,
}

/// The size of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    /// The size of a cell in pixels, for programs that draw pictures.
    pub cell: [u16; 2],
}

/// The theme of the window. The server needs it because programs may ask for the colors, and change them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// Black, red, green, yellow, blue, magenta, cyan and white, and then their bright versions.
    pub palette: [Rgb; 16],
}

impl Colors {
    #[must_use]
    pub fn is_light(&self) -> bool {
        let level = |color: Rgb| color.map(u32::from).iter().sum::<u32>();
        level(self.background) > level(self.foreground)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// The physical key, whatever letter the layout puts there, by its W3C `code`: "`KeyA`", "Enter".
    pub code: String,
    pub action: Action,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The character of the key without modifiers, which Control and Alt combine with.
    pub plain: Option<char>,
    /// What the key types, with Shift and the layout applied.
    pub text: Option<String>,
}

/// A mouse event. Only the server knows whether the program asked for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pointer {
    pub act: Act,
    /// In pixels from the corner of the first cell. A drag may go outside.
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
    /// Lines, negative for up.
    Wheel(i32),
    /// Columns, negative for left.
    Sideways(i32),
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
    pub start: [u16; 2],
    /// May be more than fit in the row, and then it goes on in the next one.
    pub cells: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Press,
    Repeat,
    Release,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_builds_speak_the_newest_version_that_both_know() {
        assert_eq!(shared(&VERSIONS), Some(*VERSIONS.end()));
        assert_eq!(shared(&(1..=1)), Some(1), "an older server");
        assert_eq!(shared(&(1..=900)), Some(*VERSIONS.end()), "a newer one that remembers us");
        assert_eq!(shared(&(800..=900)), None, "and one that doesn't");
    }

    #[test]
    fn a_build_says_its_commit_when_it_was_given_one() {
        let version = env!("CARGO_PKG_VERSION");
        let said = |commit| name_and_version("sofya", commit);
        assert_eq!(said(Some("29bd557-dirty")), format!("sofya {version} (29bd557-dirty)\n"));
        for none in [None, Some("")] {
            assert_eq!(said(none), format!("sofya {version}\n"));
        }
    }
}
