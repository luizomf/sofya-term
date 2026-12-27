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

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

pub use frame::{
    Cell, Cursor, Extras, Frame, Layer, Line, Look, Matches, Overline, Picture, Placement, Progress, Rest, Shape, Span,
    State, Underline, Update,
};
pub use place::{Place, listen};
pub use post::{Inbox, pack};

/// The versions of the messages that this build speaks.
///
/// A shell keeps the server it was born with, and the app is replaced meanwhile, so each side has to
/// get along with an older other one: the server writes its versions down, and the window attaches
/// with the newest that both speak.
///
/// That takes no code for each version as long as what was said once keeps its bytes. New messages
/// go after the others, in a new version, and none that's here changes.
pub const VERSIONS: RangeInclusive<u32> = 2..=5;

/// The newest one that they speak too.
#[must_use]
pub fn shared(theirs: &RangeInclusive<u32>) -> Option<u32> {
    let newest = *VERSIONS.end().min(theirs.end());
    (VERSIONS.contains(&newest) && theirs.contains(&newest)).then_some(newest)
}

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
    /// What a `Risky` brought, once its user wants it all the same. Since version 3, like the rest.
    PasteAnyway(String),
    /// Empties the screen and what scrolled away.
    Clear,
    SelectAll,
    Scroll(Scroll),
    /// Looks for this from now on, or for nothing if it's empty. The answer is in each screen. Since
    /// version 4, like the rest.
    Search(String),
    /// Goes to another match.
    Seek(Seek),
    /// The answer is a `Selected`, or nothing when no text is.
    Selected,
    /// A key with Command, for the programs that want those. Since version 5.
    Command(Key),
}

impl Request {
    /// The first version that has it. A server of one before would hang up.
    #[must_use]
    pub const fn since(&self) -> u32 {
        match self {
            Self::Pointer(Pointer { act: Act::Sideways(_), .. })
            | Self::Command(_)
            | Self::Scroll(Scroll::PromptUp | Scroll::PromptDown) => 5,
            Self::Attach { .. }
            | Self::Key(_)
            | Self::Text(_)
            | Self::Paste(_)
            | Self::Pointer(_)
            | Self::Copy
            | Self::Find(_)
            | Self::Focus(_)
            | Self::Resize(_) => 2,
            Self::PasteAnyway(_) | Self::Clear | Self::SelectAll | Self::Scroll(_) => 3,
            Self::Search(_) | Self::Seek(_) | Self::Selected => 4,
        }
    }
}

/// What the server answers. When the shell ends, it hangs up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    /// The screen, for a window of version 2.
    Update(Update),
    /// Text for the clipboard: what was selected, or what a program copied.
    Clipboard(String),
    Link(Option<Link>),
    /// And why.
    Refused(String),
    /// The screen, since version 3.
    Screen(Update, Extras),
    /// A paste that was held back: the program would take each line for a command, and run it.
    Risky(String),
    /// A program rang.
    Bell,
    /// A program has something to say to its user, who may be elsewhere.
    Notice(Notice),
    /// The next piece of a picture that the next screen shows for the first time.
    Pixels {
        /// Another one, or other pixels in its place, never has this number, not even from another server.
        picture: u64,
        size: [u32; 2],
        #[serde(with = "bytes")]
        pixels: Vec<u8>,
    },
    /// The screen while there's something to look for, since version 4.
    Searched(Update, Extras, Matches),
    /// What's selected, for who wants to look for it.
    Selected(String),
    /// The screen, since version 5, whether or not there's something to look for.
    Whole(Update, Extras, Option<Matches>, Rest),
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

impl Reply {
    /// The first version that has it. A window of one before would hang up.
    #[must_use]
    pub const fn since(&self) -> u32 {
        match self {
            Self::Update(_) | Self::Clipboard(_) | Self::Link(_) | Self::Refused(_) => 2,
            Self::Screen(..) | Self::Risky(_) | Self::Bell | Self::Notice(_) | Self::Pixels { .. } => 3,
            Self::Searched(..) | Self::Selected(_) => 4,
            Self::Whole(..) => 5,
        }
    }
}

/// As the program wrote it, which may be anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// Empty when it gave none.
    pub title: String,
    pub body: String,
}

/// Through what scrolled away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scroll {
    Top,
    Bottom,
    PageUp,
    PageDown,
    /// To where the command before began, if the shell marks them (OSC 133). Since version 5.
    PromptUp,
    PromptDown,
}

/// From one match to the next. The first is the newest, and after the last one comes the first again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seek {
    Older,
    Newer,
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

impl Colors {
    /// Whether what isn't text is lighter than the text.
    #[must_use]
    pub fn is_light(&self) -> bool {
        let level = |color: Rgb| color.map(u32::from).iter().sum::<u32>();
        level(self.background) > level(self.foreground)
    }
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
    /// By so many columns, left being negative. Since version 5.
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
        assert_eq!(shared(&(2..=2)), Some(2), "an older server");
        assert_eq!(shared(&(3..=900)), Some(*VERSIONS.end()), "a newer one that remembers us");
        assert_eq!(shared(&(1..=1)), None);
        assert_eq!(shared(&(800..=900)), None, "and one that doesn't");
    }

    /// Whoever changes one of these leaves the shells that run without a window. The bytes are from
    /// the last build that spoke version 2 alone.
    #[test]
    fn what_version_2_said_keeps_its_bytes() {
        let size = Size { cols: 80, rows: 24, cell: [10, 20] };
        let colors = Colors { foreground: [1, 2, 3], background: [4, 5, 6], cursor: [7, 8, 9], palette: [[10; 3]; 16] };
        let key = Key {
            code: "KeyA".into(),
            action: Action::Repeat,
            shift: true,
            ctrl: false,
            alt: true,
            plain: Some('a'),
            text: Some("A".into()),
        };
        let pointer = Pointer { act: Act::Wheel(-3), at: [300, -5], shift: false, ctrl: true, alt: false };
        let click = Pointer { act: Act::Press(Button::Right), ..pointer };
        let requests = [
            Request::Attach { version: 2, size, colors: Box::new(colors) },
            Request::Key(key),
            Request::Text("é".into()),
            Request::Paste("a\n".into()),
            Request::Pointer(pointer),
            Request::Pointer(click),
            Request::Copy,
            Request::Find([3, 400]),
            Request::Focus(true),
            Request::Resize(size),
        ];
        assert!(requests.iter().all(|request| request.since() == 2));
        let look = Look { wide: true, bold: false, italic: true, strikethrough: false };
        let underline = Some((Underline::Curly, [1, 2, 3]));
        let cell = Cell { text: "日".into(), look, fg: [9; 3], bg: Some([8; 3]), underline };
        let cursor = Cursor { col: 1, row: 2, shape: Shape::Bar, blinking: true, color: [5; 3] };
        let update = Update {
            cols: 2,
            rows: 1,
            background: [1; 3],
            foreground: [2; 3],
            cursor: Some(cursor),
            title: "vim".into(),
            lines: vec![Line { row: 0, selected: Some([0, 1]), cells: vec![cell, Cell::default()] }],
            parsing: std::time::Duration::new(1, 300),
        };
        let link = Link { address: "https://a.b".into(), start: [1, 2], cells: 300 };
        let replies = [
            Reply::Update(update),
            Reply::Clipboard("x".into()),
            Reply::Link(Some(link)),
            Reply::Link(None),
            Reply::Refused("no".into()),
        ];
        assert!(replies.iter().all(|reply| reply.since() == 2));
        let mut bytes = vec![];
        for request in &requests {
            pack(request, &mut bytes).unwrap();
        }
        for reply in &replies {
            pack(reply, &mut bytes).unwrap();
        }
        assert_eq!(bytes, include_bytes!("version2.bin"));
    }

    /// The same for what came with version 3, as it was when it was first installed.
    #[test]
    fn what_version_3_said_keeps_its_bytes() {
        let requests = [
            Request::PasteAnyway("a\nb".into()),
            Request::Clear,
            Request::SelectAll,
            Request::Scroll(Scroll::Top),
            Request::Scroll(Scroll::Bottom),
            Request::Scroll(Scroll::PageUp),
            Request::Scroll(Scroll::PageDown),
        ];
        let progress = |state, percent| Some(Progress { state, percent });
        let placement = |layer| Placement {
            picture: 1 << 41 | 7,
            layer,
            at: [-3, 300],
            size: [640, 480],
            from: [[1, 2], [320, 240]],
        };
        let placements = [Layer::Back, Layer::BelowText, Layer::AboveText].map(placement).into();
        let extras = [
            Extras { caret: Some([3, 200]), progress: progress(State::Going, Some(50)), placements },
            Extras { progress: progress(State::Failed, None), ..Extras::default() },
            Extras { progress: progress(State::Paused, Some(100)), ..Extras::default() },
        ];
        let replies = [
            Reply::Risky("a\nb".into()),
            Reply::Bell,
            Reply::Notice(Notice { title: "é".into(), body: "done".into() }),
            Reply::Pixels { picture: 1 << 41 | 7, size: [1, 2], pixels: vec![0, 127, 128, 255, 1, 2, 3, 4] },
        ];
        assert!(requests.iter().all(|request| request.since() == 3));
        assert!(replies.iter().all(|reply| reply.since() == 3));
        let mut bytes = vec![];
        for request in &requests {
            pack(request, &mut bytes).unwrap();
        }
        for extras in extras {
            pack(&Reply::Screen(Update::default(), extras), &mut bytes).unwrap();
        }
        for reply in &replies {
            pack(reply, &mut bytes).unwrap();
        }
        assert_eq!(bytes, include_bytes!("version3.bin"));
    }

    /// And with version 4.
    #[test]
    fn what_version_4_said_keeps_its_bytes() {
        let requests =
            [Request::Search("é".into()), Request::Seek(Seek::Older), Request::Seek(Seek::Newer), Request::Selected];
        let span = |current| Span { row: 300, cols: [2, 200], current };
        let matches =
            Matches { total: 70_000, current: Some(300), spans: vec![span(true), span(false)], looking: true };
        let replies = [
            Reply::Searched(Update::default(), Extras::default(), matches),
            Reply::Searched(Update::default(), Extras::default(), Matches::default()),
            Reply::Selected("é".into()),
        ];
        assert!(requests.iter().all(|request| request.since() == 4));
        assert!(replies.iter().all(|reply| reply.since() == 4));
        let mut bytes = vec![];
        for request in &requests {
            pack(request, &mut bytes).unwrap();
        }
        for reply in &replies {
            pack(reply, &mut bytes).unwrap();
        }
        assert_eq!(bytes, include_bytes!("version4.bin"));
    }

    /// And with version 5.
    #[test]
    fn what_version_5_said_keeps_its_bytes() {
        let key = Key {
            code: "KeyS".into(),
            action: Action::Press,
            shift: false,
            ctrl: false,
            alt: false,
            plain: Some('s'),
            text: None,
        };
        let pointer = Pointer { act: Act::Sideways(-3), at: [300, -5], shift: false, ctrl: false, alt: true };
        let requests = [
            Request::Command(key),
            Request::Pointer(pointer),
            Request::Scroll(Scroll::PromptUp),
            Request::Scroll(Scroll::PromptDown),
        ];
        let rest = Rest { too_many: true, overlines: vec![Overline { row: 300, cols: [2, 200] }] };
        let replies = [
            Reply::Whole(Update::default(), Extras::default(), Some(Matches::default()), Rest::default()),
            Reply::Whole(Update::default(), Extras::default(), None, rest),
        ];
        assert!(requests.iter().all(|request| request.since() == 5));
        assert!(replies.iter().all(|reply| reply.since() == 5));
        let mut bytes = vec![];
        for request in &requests {
            pack(request, &mut bytes).unwrap();
        }
        for reply in &replies {
            pack(reply, &mut bytes).unwrap();
        }
        assert_eq!(bytes, include_bytes!("version5.bin"));
    }
}
