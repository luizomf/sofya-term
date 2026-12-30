//! What crosses the socket between the server, which keeps a shell and its screen, and a
//! window, which shows it: requests in, frames out.
//!
//! This is the only thing the two share. The server knows nothing of fonts, windows or
//! which key a person pressed on what keyboard; a window knows nothing of escape sequences.

// A panic here takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

mod frame;
mod pixels;
mod post;
mod turn;

use std::{ffi::OsString, ops::RangeInclusive};

use serde::{Deserialize, Serialize};

pub use frame::{
    Cell, Cursor, Frame, Layer, Line, Look, Matches, Picture, Placement, Progress, Screen, Scrolled, Shape, Span,
    State, Underline,
};
pub use pixels::Pixels;
pub use post::{Inbox, pack};
pub use turn::{Activity, Capture, Details, Doing, How, Part, Past, Step, Stop, Typing, Until};

/// The versions of the messages that this build speaks.
///
/// A shell keeps the server it was born with, and the app is replaced meanwhile, so each side has to
/// get along with an older other one: the server writes its versions down, and whoever connects
/// says the newest that both speak.
///
/// What was said once keeps its bytes. New messages go after the others, in a new version, and none
/// that's here changes.
pub const VERSIONS: RangeInclusive<u32> = 1..=7;

/// Of images on one screen, in bytes, with four for each pixel: as many as in Ghostty, or some nine times a large display. A server
/// keeps no more, and lets the oldest ones go.
pub const IMAGES: usize = 320_000_000;

/// The first version with `Reply::Alternate`.
pub const ALTERNATE: u32 = 2;

/// The first version for who uses a shell without showing it: all from `Request::Type` and `Reply::Typed` on.
pub const COMMANDS: u32 = 3;

/// The first version with `Reply::Asks`.
pub const COMING: u32 = 4;

/// The first version with `Reply::Scrolled`.
pub const SCROLLED: u32 = 5;

/// The first version with `Reply::Reported`.
pub const REPORTED: u32 = 5;

/// The first version whose server refuses `Part::Output` to a window when it would be all that was done in an ssh.
pub const OUTPUTS: u32 = 5;

/// The first version with `Reply::Doing`.
pub const DOING: u32 = 6;

/// The first version with `Reply::Past`.
pub const PAST: u32 = 7;

/// The newest version that both sides speak, or None if there isn't one.
#[must_use]
pub fn shared(theirs: &RangeInclusive<u32>) -> Option<u32> {
    let newest = *VERSIONS.end().min(theirs.end());
    (VERSIONS.contains(&newest) && theirs.contains(&newest)).then_some(newest)
}

/// What a program answers to `--version`, such as `sofya 0.1.0 (29bd557)`. The commit is the `SOFYA_COMMIT` that there was when
/// it was built, which `tools/build.sh` gives. A plain `cargo build` has none.
#[must_use]
pub fn name_and_version(program: &str, commit: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    match commit {
        Some(commit) if !commit.is_empty() => format!("{program} {version} ({commit})\n"),
        _ => format!("{program} {version}\n"),
    }
}

/// A color: red, green and blue.
pub type Rgb = [u8; 3];

/// What a client asks of the server. It may be a window, or a program that only wants to know something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// The version that the client speaks: the first request of any.
    Hello(u32),
    /// Shows the screen in this window, or in the same one with other colors. Another that showed it is
    /// told so with a `Taken`.
    Attach {
        size: Size,
        colors: Box<Colors>,
    },
    /// The window shows something else, and stays connected.
    Detach,
    /// The window took a `Screen`. From the first of these on, no other comes with `UNSEEN` of them on their
    /// way, so one that wants that says it before it attaches: one far away, where megabytes of them may wait.
    /// A socket of the same machine holds little.
    Seen,
    /// Asks for a `Status` now, and for another whenever it changes.
    Watch,
    /// A key press, repeat or release, for the program.
    Key(Key),
    /// A key with Command, for the programs that want those.
    Command(Key),
    /// What an input method made, such as "é".
    Text(String),
    /// A paste, which the server may hold back with a `Risky`.
    Paste(String),
    /// Pastes what a `Risky` brought, once its user wants it all the same.
    PasteAnyway(String),
    /// The mouse did something.
    Pointer(Pointer),
    /// Copies the selected text. The answer is a `Clipboard`, or nothing when no text is selected.
    Copy,
    /// Asks for the link at this column and row. The answer is a `Link`.
    Find([u16; 2]),
    /// Whether the window has the keyboard.
    Focus(bool),
    /// The window's grid has another size.
    Resize(Size),
    /// Empties the screen and what scrolled away.
    Clear,
    SelectAll,
    Scroll(Scroll),
    /// Looks for this from now on, or for nothing if it's empty. The answer is in each screen.
    Search(String),
    /// Goes to another match.
    Seek(Seek),
    /// Asks for the selected text, to search for it. The answer is a `Selected`, or nothing when no text is.
    Selected,
    /// Types this, from who may not show the shell. The answer is a `Typed`, a `Held` or a `Failed`, and what else
    /// the client asks is heard after it.
    Type(Box<Typing>),
    /// Asks to be told when this comes. The answer is a `Waited` or a `Failed`. Who doesn't want to wait any longer
    /// hangs up.
    Wait(Until),
    /// Asks for what's on the screen, or was. The answer is a `Captured` or a `Failed`.
    Capture(Capture),
    /// Asks for the `Details` now, and again whenever they change.
    Follow,
}

/// How many screens may be on their way to a window. The socket alone doesn't tell: whatever carries
/// it further keeps megabytes of its own, all of them old by the time they arrive.
pub const UNSEEN: u32 = 2;

/// What the server answers. When the shell ends, it hangs up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    /// The server refuses the client, for this reason.
    Refused(String),
    Screen(Box<Screen>),
    /// The next piece of a picture that the next screen shows for the first time.
    Pixels {
        /// Another one, or other pixels in its place, never has this number, not even from another server of the same machine.
        picture: u64,
        size: [u32; 2],
        #[serde(with = "bytes")]
        pixels: Vec<u8>,
    },
    /// Another window shows it now. This one may attach again.
    Taken,
    Status(Box<Status>),
    /// Text for the clipboard: what was selected, or what a program copied.
    Clipboard(String),
    /// The selected text that a `Selected` request asked for.
    Selected(String),
    /// The link that a `Find` asked for, if there's one.
    Link(Option<Link>),
    /// A paste that was held back: the program would take each line for a command, and run it.
    Risky(String),
    /// A program rang. It comes to the window that shows it, or to those who watch if there's none.
    Bell,
    /// A program has something to say to its user, who may be elsewhere. It comes to the same ones.
    Notice(Notice),
    /// Whether a program has the alternate screen, as those that take all of it do. It comes to those who watch and
    /// speak `ALTERNATE`, at first and whenever it changes.
    Alternate(bool),
    /// All of it was typed. The number is that of the last Enter that the shell got, by then, from anybody.
    Typed(u64),
    /// Nothing was typed: somebody else has a line begun there, and had it for as long as the client would wait.
    Held,
    /// What was asked can't be done, for this reason, and nothing was.
    Failed(String),
    /// What was waited for came, after the Enter with this number.
    Waited {
        turn: u64,
        how: How,
        /// Somebody gave it something else to do since then, so this may be how that went.
        mixed: bool,
    },
    Captured {
        text: String,
        /// The beginning of it is lost.
        is_cut: bool,
    },
    Details(Box<Details>),
    /// Somebody at the other end of an ssh wants the window that shows this one to show their machine. It comes to that
    /// window, if it speaks `COMING`.
    Asks {
        /// What they said to be known by, there.
        token: String,
        /// What the ssh in front was started with, its own name first. None if there's none.
        ssh: Option<Vec<OsString>>,
    },
    /// Where the next screen is, in all that there is to see. It comes to a window that speaks `SCROLLED`, when that's another
    /// place than the last. Until the first there's nothing out of sight.
    Scrolled(Scrolled),
    /// The `Details`, and whether a program there says how it is by itself (OSC 7501). To one that speaks `REPORTED` it comes
    /// in the place of each `Reply::Details`, and also when only that changed.
    Reported {
        details: Box<Details>,
        reports: bool,
        /// When something was last printed there, or when it began: in milliseconds since 1970. Nothing is said for this alone,
        /// so it's only for who has just asked.
        printed: u64,
    },
    /// More of what goes on there. It comes to one that asked for the details and speaks `DOING`, right before those that it's
    /// about, and also when only this changed.
    Doing(Doing),
    /// What an app that has just begun missed of it. It comes to one that asked for the details and speaks `PAST`, right before
    /// those that it's about, and also when only this changed.
    Past(Past),
}

/// How a shell is, for whoever doesn't look at it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The process of the shell, or of the command that runs instead. None when neither does.
    pub shell: Option<u32>,
    /// Where it is.
    pub folder: Option<OsString>,
    /// The programs in front, by the names of their files: the one that leads the others comes first.
    pub programs: Vec<String>,
    /// What the program calls itself. Empty when it doesn't say.
    pub title: String,
    /// Whether a window shows it.
    pub shown: bool,
    /// It printed something since a window showed it.
    pub printed: bool,
    /// It rang since then.
    pub rang: bool,
}

/// Bytes all at once. One by one, a picture would take a hundred times longer.
mod bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_bytes(bytes)
    }

    pub fn deserialize<'from, D: Deserializer<'from>>(from: D) -> Result<Vec<u8>, D::Error> {
        <&[u8]>::deserialize(from).map(<[u8]>::to_vec)
    }
}

/// A desktop notification (OSC 9 or 777), as the program wrote it, which may be anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// Empty when it gave none.
    pub title: String,
    pub body: String,
}

/// Where to scroll, through what left the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scroll {
    Top,
    Bottom,
    PageUp,
    PageDown,
    /// To where the command before began, if the shell marks them (OSC 133).
    PromptUp,
    PromptDown,
}

/// Which match to go to from this one. The first is the newest, and after the last one comes the first again.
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

impl Colors {
    /// Whether what isn't text is lighter than the text.
    #[must_use]
    pub fn is_light(&self) -> bool {
        let level = |color: Rgb| color.map(u32::from).iter().sum::<u32>();
        level(self.background) > level(self.foreground)
    }
}

/// A key event.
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

/// A mouse event. The server knows whether the program asked for it.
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
    /// By so many columns, left being negative.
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
