//! The bar to look for something, over the upper right corner of the terminal as in Ghostty: what's
//! typed there, what that does to the window of the session that it looks in, and what to paint. The server does
//! the looking. What `naming.rs` and the panel have for typing is the same `Search`.

use sofya_wire::{Frame, Matches, Request, Seek};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::{
    painter::Mark,
    row::{Look, rounded, tint, whole},
    settings,
    view::View,
};

/// In logical pixels: the bar, how far it is from the edges, and what's around its text.
const WIDTH: f32 = 280.0;
const HEIGHT: f32 = 28.0;
const MARGIN: f32 = 8.0;
const PADDING: f32 = 10.0;
/// In characters.
const LONGEST: usize = 256;

/// How much of the text's color there is in the bar, and in what's there besides the text.
const BAR: f32 = 0.21;
const FAINT: f32 = 0.6;

/// What's in the bar of a tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Search {
    text: String,
    /// It has the keyboard, and not the terminal.
    pub typing: bool,
    /// All of the text is selected: the next letter takes its place.
    all: bool,
}

/// What a key in the bar asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Nothing,
    /// To look for the text as it is now.
    Search,
    Seek(Seek),
    Close,
}

impl Search {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The next letter takes the place of the text.
    pub const fn is_selected(&self) -> bool {
        self.all
    }

    /// Takes the keyboard, with what was there ready to be typed over.
    pub const fn focus(&mut self) {
        (self.typing, self.all) = (true, true);
    }

    /// Puts this in the place of what is there.
    pub fn set(&mut self, text: &str) {
        self.text.clear();
        self.insert(text);
        self.focus();
    }

    /// Types this, or pastes it: as much of it as is in one line.
    pub fn insert(&mut self, text: &str) {
        if std::mem::take(&mut self.all) {
            self.text.clear();
        }
        let line = text.trim_start_matches(['\r', '\n']).lines().next().unwrap_or_default();
        let room = LONGEST.saturating_sub(self.text.chars().count());
        self.text.extend(line.chars().filter(|character| !character.is_control()).take(room));
    }

    /// `typed` is what the key types.
    pub fn press(&mut self, key: &Key, typed: Option<&str>, modifiers: ModifiersState) -> Wanted {
        match key {
            Key::Named(NamedKey::Escape) => return Wanted::Close,
            Key::Named(NamedKey::Enter) if modifiers.shift_key() => return Wanted::Seek(Seek::Newer),
            Key::Named(NamedKey::Enter) => return Wanted::Seek(Seek::Older),
            Key::Named(NamedKey::Backspace) => {
                if self.all || modifiers.super_key() {
                    self.text.clear();
                } else if modifiers.alt_key() {
                    let word = self.text.trim_end().rfind(char::is_whitespace);
                    self.text.truncate(word.map_or(0, |space| space + 1));
                } else {
                    self.text.pop();
                }
                self.all = false;
            }
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                self.all = false;
                return Wanted::Nothing;
            }
            _ => match typed.filter(|_| !modifiers.control_key() && !modifiers.super_key()) {
                Some(typed) if !typed.chars().any(char::is_control) => self.insert(typed),
                _ => return Wanted::Nothing,
            },
        }
        Wanted::Search
    }
}

/// Each window of a session has a bar of its own.
impl View {
    /// The bar has the keyboard.
    pub fn is_searching(&self) -> bool {
        self.search.as_ref().is_some_and(|search| search.typing)
    }

    /// Opens the bar, with what was there if it's open, and gives it the keyboard.
    pub fn open_search(&mut self) {
        self.search.get_or_insert_default().focus();
    }

    /// Opens it with this in it.
    pub fn search_for(&mut self, text: &str) {
        self.search.get_or_insert_default().set(text);
        self.look();
    }

    /// Gives the keyboard to the bar, if there's one, or back to the terminal.
    pub const fn type_in_search(&mut self, typing: bool) {
        let Some(search) = self.search.as_mut() else { return };
        if typing {
            search.focus();
        } else {
            search.typing = false;
        }
    }

    pub fn insert_in_search(&mut self, text: &str) {
        if let Some(search) = &mut self.search {
            search.insert(text);
            self.look();
        }
    }

    /// `typed` is what the key types.
    pub fn press_in_search(&mut self, key: &Key, typed: Option<&str>, modifiers: ModifiersState) {
        let Some(search) = &mut self.search else { return };
        match search.press(key, typed, modifiers) {
            Wanted::Nothing => {}
            Wanted::Search => self.look(),
            Wanted::Seek(to) => self.send(&Request::Seek(to)),
            Wanted::Close => self.end_search(),
        }
    }

    /// Has the server look for what's in the bar.
    fn look(&self) {
        if let Some(search) = &self.search {
            self.send(&Request::Search(search.text().into()));
        }
    }

    pub fn end_search(&mut self) {
        if self.search.take().is_some() {
            self.send(&Request::Search(String::new()));
        }
    }

    /// What the bar says, if it's open.
    pub fn shown_search(&self, composing: &str) -> Option<Shown> {
        let search = self.search.as_ref()?;
        Some(Shown::new(search, if search.typing { composing } else { "" }, &self.frame()))
    }
}

/// What the bar says with no text in it, when it looks for something.
const HINT: &str = "Search";

/// What the bar says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    text: String,
    hint: String,
    count: String,
    caret: bool,
    all: bool,
}

impl Shown {
    /// `composing` is what an input method has yet to finish.
    pub fn new(search: &Search, composing: &str, frame: &Frame) -> Self {
        let count = frame.matches.as_ref().map(|&Matches { total, current, looking, .. }| {
            if looking && total == 0 {
                return "…".into();
            }
            current.map_or_else(|| format!("-/{total}"), |current| format!("{}/{total}", current + 1))
        });
        Self {
            text: format!("{}{composing}", search.text),
            hint: HINT.into(),
            count: count.unwrap_or_else(|| if frame.too_many { "Too many".into() } else { String::new() }),
            caret: search.typing,
            all: search.all && composing.is_empty(),
        }
    }

    /// The same bar, to give something a name. `hint` is the one that it has with nothing there, and `what`
    /// says whose it is, or what's wrong.
    pub fn naming(field: &Search, composing: &str, hint: &str, what: &str) -> Self {
        let text = format!("{}{composing}", field.text);
        Self { text, hint: hint.into(), count: what.into(), caret: true, all: field.all && composing.is_empty() }
    }

    /// `area` is the bar's.
    pub fn marks(&self, area: [i32; 4], scale: f32, look: &mut Look) -> Vec<Mark> {
        let [left, top, width, height] = area;
        let theme = &settings::now().theme;
        let mut marks = rounded([left, top], [width, height], &look.disc, tint(BAR));
        let baseline = look.labels.baseline(top, height);
        let (padding, right) = (f64::from(PADDING * scale), f64::from(left + width));
        #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
        let pixel = |at: f64| at.round() as i16;
        let count = [right - padding - look.labels.width(&self.count), right - padding];
        let gap = if self.count.is_empty() { 0.0 } else { padding };
        let room = [f64::from(left) + padding, count[0] - gap];
        let (text, color) = if self.text.is_empty() { (self.hint.as_str(), FAINT) } else { (self.text.as_str(), 1.0) };
        let (letters, end) = look.labels.tail(text, room, baseline, tint(color));
        let end = if self.text.is_empty() { room[0] } else { end };
        let tall = whole(HEIGHT * scale * 0.6);
        let line = |from: f64, to: f64, color| Mark {
            at: [pixel(from), pixel(f64::from(top) + f64::from(height - i32::from(tall)) / 2.0)],
            size: [pixel(to - from).unsigned_abs(), tall.unsigned_abs()],
            color,
            image: None,
        };
        if self.all && !self.text.is_empty() {
            marks.push(line(room[0], end, theme.selected.background));
        }
        marks.extend(letters);
        marks.extend(look.labels.tail(&self.count, count, baseline, tint(FAINT)).0);
        if self.caret {
            marks.push(line(end, end + f64::from(scale.max(1.0)), theme.colors.cursor));
        }
        marks
    }
}

/// Where the bar goes in a window of this width, whose terminal starts so far from the top: its
/// corner and its size, in pixels.
pub fn area(window: u32, top: i16, scale: f32) -> [i32; 4] {
    let [width, height, margin] = [WIDTH, HEIGHT, MARGIN].map(|length| i32::from(whole(length * scale)));
    let window = i32::try_from(window).unwrap_or(i32::MAX);
    let width = width.min(window - 2 * margin).max(0);
    [window - margin - width, i32::from(top) + margin, width, height]
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use sofya_panes::Pane;
    use sofya_wire::Inbox;

    use super::*;

    const NONE: ModifiersState = ModifiersState::empty();

    fn press(search: &mut Search, key: NamedKey, modifiers: ModifiersState) -> Wanted {
        search.press(&Key::Named(key), None, modifiers)
    }

    fn typed(text: &str) -> Search {
        let mut search = Search::default();
        search.focus();
        for letter in text.chars().map(String::from) {
            let key = Key::Character(letter.as_str().into());
            assert_eq!(search.press(&key, Some(&letter), NONE), Wanted::Search, "{letter:?}");
        }
        search
    }

    #[test]
    fn what_is_typed_is_looked_for_and_can_be_corrected() {
        let mut search = typed("two wordsé");
        assert_eq!(press(&mut search, NamedKey::Backspace, NONE), Wanted::Search);
        assert_eq!(search.text(), "two words");
        press(&mut search, NamedKey::Backspace, ModifiersState::ALT);
        assert_eq!(search.text(), "two ");
        press(&mut search, NamedKey::Backspace, ModifiersState::SUPER);
        assert_eq!(search.text(), "");
        for (letter, text, modifiers) in [
            ("c", "\u{3}", ModifiersState::CONTROL),
            ("d", "d", ModifiersState::CONTROL),
            ("d", "d", ModifiersState::SUPER),
        ] {
            let pressed = search.press(&Key::Character(letter.into()), Some(text), modifiers);
            assert_eq!((pressed, search.text()), (Wanted::Nothing, ""), "that types nothing");
        }
    }

    #[test]
    fn enter_goes_up_and_with_shift_down() {
        let mut search = typed("a");
        assert_eq!(press(&mut search, NamedKey::Enter, NONE), Wanted::Seek(Seek::Older));
        assert_eq!(press(&mut search, NamedKey::Enter, ModifiersState::SHIFT), Wanted::Seek(Seek::Newer));
        assert_eq!(press(&mut search, NamedKey::Escape, NONE), Wanted::Close);
    }

    #[test]
    fn coming_back_to_the_bar_types_over_what_was_there() {
        let mut search = typed("old");
        search.focus();
        search.insert("new");
        search.insert("er");
        assert_eq!(search.text(), "newer");
        search.focus();
        press(&mut search, NamedKey::ArrowRight, NONE);
        search.insert("!");
        assert_eq!(search.text(), "newer!", "it wasn't all selected any more");
        search.focus();
        press(&mut search, NamedKey::Backspace, NONE);
        assert_eq!(search.text(), "");
    }

    #[test]
    fn a_paste_brings_one_line_and_not_all_of_a_book() {
        let mut search = Search::default();
        search.set("\nfirst\tline\r\nsecond");
        assert_eq!(search.text(), "firstline");
        search.set(&"é".repeat(100_000));
        assert_eq!(search.text().chars().count(), LONGEST);
    }

    #[test]
    fn the_server_is_asked_for_what_is_in_the_bar_while_it_is_open() {
        let mut view = View::new(Pane::default());
        let (stream, mut server) = UnixStream::pair().unwrap();
        view.link_to(stream, |_| ());
        let type_in = |view: &mut View, text: &str| {
            view.press_in_search(&Key::Character(text.into()), Some(text), NONE);
        };
        type_in(&mut view, "x");
        view.insert_in_search("x");
        view.type_in_search(true);
        view.end_search();
        assert!(!view.is_searching() && view.shown_search("").is_none(), "there's no bar");

        view.open_search();
        assert!(view.is_searching());
        type_in(&mut view, "a");
        view.insert_in_search("b");
        view.press_in_search(&Key::Named(NamedKey::Enter), Some("\r"), NONE);
        assert_eq!(view.shown_search("´").unwrap().text, "ab´");
        view.type_in_search(false);
        assert!(!view.is_searching());
        assert_eq!(view.shown_search("´").unwrap().text, "ab", "that's for the terminal");
        view.open_search();
        type_in(&mut view, "c");
        view.search_for("d");
        view.press_in_search(&Key::Named(NamedKey::Escape), None, NONE);
        assert!(view.shown_search("").is_none());
        drop(view);

        let mut inbox = Inbox::default();
        while inbox.fill(&mut server).unwrap() {}
        let heard: Vec<Request> = std::iter::from_fn(|| inbox.take().unwrap()).collect();
        let look = |text: &str| Request::Search(text.into());
        let wanted = [look("a"), look("ab"), Request::Seek(Seek::Older), look("c"), look("d"), look("")];
        assert!(heard.ends_with(&wanted), "{heard:?}");
        assert_eq!(heard.iter().filter(|one| matches!(one, Request::Search(_))).count(), 5, "nothing before that");
    }

    #[test]
    fn the_count_says_which_one_of_how_many() {
        let count = |total, current, looking| {
            let matches = Some(Matches { total, current, spans: vec![], looking });
            Shown::new(&typed("a"), "", &Frame { matches, ..Frame::default() }).count
        };
        assert_eq!((count(7, None, true), count(7, Some(0), false)), ("-/7".into(), "1/7".into()));
        assert_eq!((count(0, None, true), count(0, None, false)), ("…".into(), "-/0".into()));
        let none = |too_many| Shown::new(&typed("a"), "", &Frame { too_many, ..Frame::default() }).count;
        assert_eq!((none(false), none(true)), (String::new(), "Too many".into()));
    }

    #[test]
    fn everything_stays_in_the_bar_however_narrow_the_window() {
        let mut look = Look::new(2.0);
        let matches = Some(Matches { total: 123_456, current: Some(7), ..Matches::default() });
        let frame = Frame { matches, ..Frame::default() };
        for text in ["a", &"a long text to look for ".repeat(9)] {
            for window in [1920, 300, 40] {
                let area = area(window, 52, 2.0);
                let [left, top, width, height] = area;
                let mut search = typed(text);
                search.focus();
                for mark in Shown::new(&search, "´", &frame).marks(area, 2.0, &mut look) {
                    let [x, y] = mark.at.map(i32::from);
                    let [wide, high] = mark.size.map(i32::from);
                    assert!(y >= top && y + high <= top + height, "{mark:?}");
                    assert!(window < 300 || x >= left - 2 && x + wide <= left + width + 2, "{mark:?}");
                }
            }
        }
    }
}
