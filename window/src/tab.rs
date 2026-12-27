//! One shell in a window: the link to its server, and what the window knows of it.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use sofya_wire::{Place, Request, Size};
use winit::window::WindowId;

use crate::{
    Outcome,
    calls::Calls,
    door::{Ask, Caller},
    keys::Shortcut,
    link::{Link, News},
    note::{Note, forget},
    search::Search,
    sessions::{Session, folder, folder_in_sight},
};

/// Until the program gives a title.
pub const NAME: &str = "Sofya";
/// In characters: no screen shows more of a title.
const LONGEST: usize = 256;

/// What reaches the app from outside its windows.
#[derive(Debug)]
pub enum Told {
    /// By the server of this tab.
    Tab(u64, News),
    /// The app was opened again, as by a click in the Dock.
    Opened,
    /// With no window to take the key.
    Pressed(Shortcut),
    /// The user clicked on what a program in this session had to say.
    Called(String),
    /// By another `sofya`, which waits for the answer.
    Asked(Ask, Caller),
    /// The user dragged this into the window.
    Dropped(WindowId, String),
}

pub struct Tab {
    /// No other tab ever has it, not even one that shows the same session later: what the first
    /// one was told may still be on its way.
    pub id: u64,
    pub link: Link,
    /// The name of the session.
    pub session: String,
    pub place: Place,
    /// Where it is, for the window after this one.
    pub note: Note,
    /// As the program gave it.
    said: String,
    title: String,
    /// It rang while nobody looked, and nobody has since.
    pub rang: bool,
    pub calls: Calls,
    /// While its bar is open.
    pub search: Option<Search>,
    grid: Size,
}

impl Tab {
    /// `tell` runs on another thread.
    pub fn open(session: Session, grid: Size, tell: impl Fn(Told) + Send + 'static) -> Outcome<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let id = COUNT.fetch_add(1, Ordering::Relaxed);
        let (name, place, note) = (session.name.clone(), session.place.clone(), session.note.clone());
        // Before the server hears of it: a window that loses the session reads whose it is now.
        note.write(&place);
        let link = Link::open(session, grid, move |news| tell(Told::Tab(id, news)))?;
        let (said, title, calls) = (String::new(), String::new(), Calls::default());
        Ok(Self { id, link, session: name, place, note, said, title, rang: false, calls, search: None, grid })
    }

    /// Tells the program how many cells it has, if it doesn't know.
    pub fn fit(&mut self, grid: Size) {
        if grid != self.grid {
            self.grid = grid;
            self.link.send(&Request::Resize(grid));
        }
    }

    /// Tells the server of a new theme.
    pub fn dress(&self) {
        self.link.attach(self.grid);
        if let Some(search) = &self.search {
            self.link.send(&Request::Search(search.text().into()));
        }
    }

    /// Where its shell is, or was when somebody last looked.
    pub fn folder(&self) -> Option<PathBuf> {
        folder(&self.place).or_else(|| self.note.folder.clone())
    }

    /// Where its user is, for a shell that begins beside it.
    pub fn folder_in_sight(&self) -> Option<PathBuf> {
        folder_in_sight(&self.place).or_else(|| self.note.folder.clone())
    }

    /// Writes down how it is now.
    pub fn renew_note(&mut self, shown: bool) {
        self.note.shown = shown;
        self.note.folder = self.folder();
        self.note.renew(&self.place);
    }

    /// Its session is over, and it does not come back. Or another window has it now, and wrote so.
    pub fn forget_note(&self) {
        if Note::read(&self.place).is_some_and(|note| note.window == self.note.window) {
            forget(&self.place);
        }
    }

    /// Whether the last frame came with another title.
    pub fn takes_title(&mut self) -> bool {
        let frame = self.link.frame();
        let new = frame.title != self.said;
        if new {
            self.said.clone_from(&frame.title);
            self.title = one_line(&frame.title);
        }
        new
    }

    pub fn title(&self) -> &str {
        if self.title.is_empty() { NAME } else { &self.title }
    }

    /// With a bell, if it rang.
    pub fn label(&self) -> String {
        if self.rang { format!("🔔 {}", self.title()) } else { self.title().into() }
    }
}

/// A program may write anything in a title, and what it shows may come from anywhere. This leaves
/// what can be read in a line, in the order it was written.
pub fn one_line(title: &str) -> String {
    let hidden = |character: &char| {
        // The last ones turn the direction of the text around, or take no room.
        character.is_control() && !character.is_whitespace()
            || matches!(character, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let shown: String = title.chars().filter(|character| !hidden(character)).take(LONGEST).collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::{env, fs, os::unix::net::UnixStream, process, sync::mpsc};

    use sofya_wire::{Inbox, Reply, Update, pack};

    use super::*;
    use crate::sessions::Claim;

    /// A tab, the server's end of its link, and what the app is told.
    fn open(directory: &str) -> (Tab, UnixStream, mpsc::Receiver<Told>) {
        let directory = env::temp_dir().join(format!("sofya-{directory}-{}", process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        let claim = Claim::new(&place).unwrap();
        assert!(claim.hold());
        let (stream, server) = UnixStream::pair().unwrap();
        let (tell, told) = mpsc::channel();
        let note = Note { window: 1, ..Note::default() };
        let session = Session { name: "main".into(), stream, claim, place, note };
        let tab = Tab::open(session, GRID, move |news| tell.send(news).unwrap_or_default()).unwrap();
        (tab, server, told)
    }

    const GRID: Size = Size { cols: 80, rows: 24, cell: [10, 20] };

    #[test]
    fn a_program_hears_once_of_each_new_size() {
        let (mut tab, mut server, _told) = open("tab-size");
        let shorter = Size { rows: 23, ..GRID };
        for grid in [GRID, shorter, shorter, GRID, GRID] {
            tab.fit(grid);
        }
        fs::remove_dir_all(tab.place.socket.parent().unwrap()).unwrap();
        drop(tab);
        let mut inbox = Inbox::default();
        while inbox.fill(&mut server).unwrap() {}
        assert!(matches!(inbox.take().unwrap(), Some(Request::Attach { size: GRID, .. })));
        let resizes: Vec<Request> = std::iter::from_fn(|| inbox.take().unwrap()).collect();
        assert_eq!(resizes, [Request::Resize(shorter), Request::Resize(GRID)]);
    }

    #[test]
    fn a_closed_tab_leaves_its_session_to_the_next_one() {
        let (tab, _server, _told) = open("tab-claim");
        let next = Claim::new(&tab.place).unwrap();
        assert!(!next.hold());
        let directory = tab.place.socket.with_file_name("");
        drop(tab);
        assert!(next.hold(), "at once, or it couldn't be brought back");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_tab_that_is_over_does_not_come_back_unless_another_window_took_it() {
        let (tab, _server, _told) = open("tab-over");
        assert_eq!(Note::read(&tab.place), Some(tab.note.clone()));
        let theirs = Note { window: 2, ..Note::default() };
        theirs.write(&tab.place);
        tab.forget_note();
        assert_eq!(Note::read(&tab.place), Some(theirs));
        tab.note.write(&tab.place);
        tab.forget_note();
        assert_eq!(Note::read(&tab.place), None);
        fs::remove_dir_all(tab.place.socket.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_tab_is_named_by_its_program() {
        let (mut tab, mut server, told) = open("tab-title");
        assert_eq!(tab.title(), NAME);
        for (title, shown) in [("vim\n", "vim"), ("", NAME)] {
            let mut bytes = vec![];
            pack(&Reply::Update(Update { title: title.into(), ..Update::default() }), &mut bytes).unwrap();
            std::io::Write::write_all(&mut server, &bytes).unwrap();
            assert!(matches!(told.recv().unwrap(), Told::Tab(id, News::NewFrame) if id == tab.id));
            assert!(tab.takes_title());
            assert_eq!(tab.title(), shown);
            assert!(!tab.takes_title(), "the same one");
        }
        fs::remove_dir_all(tab.place.socket.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_title_is_one_line_of_what_can_be_read() {
        assert_eq!(one_line("vim · notes · my-mac"), "vim · notes · my-mac");
        assert_eq!(one_line(" two\r\nlines\tand \u{2028} more "), "two lines and more");
        assert_eq!(one_line("a\u{1b}[31m\u{7}b\u{9b}c"), "a[31mbc", "no control codes");
        assert_eq!(one_line("exe\u{202e}txt.\u{2066}"), "exetxt.", "nothing turned around");
        assert_eq!(
            one_line("👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}"),
            "👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}",
            "emoji stay whole"
        );
        assert_eq!(one_line("\n \u{0}"), "");
        assert_eq!(one_line(&"é".repeat(100_000)).chars().count(), LONGEST);
    }
}
