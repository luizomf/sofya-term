//! A window of a session, as the app sees it: its pane in the list, and the link to its server while it's
//! awake.

use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane, Start, readable};
use sofya_wire::{Frame, Request, Size, Status};

use crate::{
    Outcome,
    limiter::Limiter,
    link::{Link, News, Shared, look},
    search::Search,
    tab::one_line,
};

/// Until the program gives a title.
pub const NAME: &str = "Sofya";
/// Those that have windows of their own, or something at the other side that may. `sofya` takes no keys: a command
/// of it is over by the time that a server says so, and Control B is for the tab that it changed.
const WITH_THEIR_OWN: [&str; 6] = ["tmux", "ssh", "mosh", "mosh-client", "screen", "zellij"];

pub struct View {
    /// As the list says.
    pub pane: Pane,
    /// Of its link. No other link ever has it: what the one before was told may still be on its way.
    pub id: u64,
    /// None while it sleeps.
    link: Option<Link>,
    /// What came last.
    frame: Shared,
    /// The one that it's attached with, while it shows.
    grid: Option<Size>,
    status: Option<Status>,
    /// Whether a program has the alternate screen. None while nobody knows, or if its server is of a build that
    /// can't tell.
    pub alternate: Option<bool>,
    /// Another app shows it, or another host.
    taken: bool,
    /// Why there's no link, when it isn't that it sleeps.
    trouble: Option<String>,
    /// What a command had to tell here, and until when it shows.
    pub told: Option<(String, Instant)>,
    /// The title as the program gave it, and as it can be shown.
    said: String,
    title: String,
    /// It rang, or printed something, since somebody was there.
    pub rang: bool,
    pub printed: bool,
    pub limiter: Limiter,
    /// While its bar is open.
    pub search: Option<Search>,
}

/// How long to wait for a server to say how its shell is, while nothing else is drawn. It takes a few
/// milliseconds.
const MOMENT: Duration = Duration::from_millis(100);

impl View {
    pub fn new(pane: Pane) -> Self {
        Self {
            pane,
            id: 0,
            link: None,
            frame: Shared::default(),
            grid: None,
            status: None,
            alternate: None,
            taken: false,
            trouble: None,
            told: None,
            said: String::new(),
            title: String::new(),
            rang: false,
            printed: false,
            limiter: Limiter::default(),
            search: None,
        }
    }

    pub const fn is_awake(&self) -> bool {
        self.link.is_some()
    }

    pub fn frame(&self) -> MutexGuard<'_, Frame> {
        look(&self.frame)
    }

    pub fn send(&self, request: &Request) {
        if let Some(link) = &self.link {
            link.send(request);
        }
    }

    /// Takes up a link to its server, if it's awake and has none. Shows nothing yet.
    pub fn find(&mut self, list: &List, tell: impl Fn(u64, News) + Send + 'static) -> Outcome<()> {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        if self.link.is_some() {
            return Ok(());
        }
        let Some(stream) = list.knock(self.pane.number)? else { return Ok(()) };
        let Some(version) = list.version(self.pane.number) else {
            let end = list.how_to_end(self.pane.number);
            return Err(format!("it's from another version of Sofya. To end it, and what runs in it: {end}").into());
        };
        let id = COUNT.fetch_add(1, Ordering::Relaxed);
        self.frame = Shared::default(); // the one before was of another shell, or of another link's pictures
        self.link = Some(Link::open(stream, version, &self.frame, move |news| tell(id, news))?);
        (self.id, self.trouble, self.taken, self.alternate) = (id, None, false, None);
        Ok(())
    }

    /// The same, and starts a server if there's none. What goes wrong is for its user to read.
    pub fn wake(&mut self, list: &List, tell: impl Fn(u64, News) + Send + 'static) {
        let start = || list.start(&self.pane, Start { command: self.pane.runs(), ..Start::default() });
        let started = if self.link.is_some() { Ok(()) } else { start().map(drop).map_err(Into::into) };
        self.trouble = None;
        if let Err(error) = started.and_then(|()| self.find(list, tell)) {
            self.trouble = Some(one_line(&error.to_string()));
        }
    }

    /// Asks its server how the shell is, if that's not known yet, for who shows it: what was typed meanwhile comes
    /// next, and Control B may be for a tmux there.
    pub fn learn(&mut self, list: &List) {
        if self.link.is_some()
            && self.status.is_none()
            && let Some(status) = list.status_within(self.pane.number, MOMENT)
        {
            self.note(status);
        }
    }

    /// Shows it with so many cells, from now on, or again with other colors.
    pub fn attach(&mut self, grid: Size) {
        let Some(link) = &self.link else { return };
        link.attach(grid);
        (self.grid, self.taken, self.printed) = (Some(grid), false, false);
        if let Some(search) = &self.search {
            link.send(&Request::Search(search.text().into())); // the server forgot it
        }
    }

    pub fn detach(&mut self) {
        if self.grid.take().is_some() {
            self.send(&Request::Detach);
        }
    }

    /// Tells the program how many cells it has, if it shows and doesn't know.
    pub fn fit(&mut self, grid: Size) {
        if self.grid.is_some_and(|before| before != grid) {
            self.grid = Some(grid);
            self.send(&Request::Resize(grid));
        }
    }

    /// Another window has it now.
    pub const fn lose(&mut self) {
        (self.grid, self.taken) = (None, true);
    }

    /// Its server is gone. That it slept, or why else, can be read there.
    pub fn end(&mut self, trouble: Option<String>) {
        (self.link, self.grid, self.status) = (None, None, None);
        (self.taken, self.trouble) = (false, trouble);
        (self.printed, self.search) = (false, None);
        self.frame = Shared::default();
    }

    /// What to say over it, when it isn't a shell to type in.
    pub fn notice(&self) -> Option<String> {
        if self.grid.is_some() {
            None
        } else if let Some(trouble) = &self.trouble {
            Some(trouble.clone())
        } else if self.taken {
            Some("open in another window, Enter brings it back".into())
        } else if self.link.is_none() {
            Some("asleep, Enter wakes it".into())
        } else {
            None
        }
    }

    /// What it shows is from before another window took it.
    pub const fn is_taken(&self) -> bool {
        self.taken
    }

    /// Hears how the shell is.
    pub fn note(&mut self, status: Status) {
        if self.grid.is_none() {
            (self.printed, self.rang) = (status.printed, self.rang || status.rang);
        }
        self.set_title(&status.title);
        self.status = Some(status);
    }

    /// Whether the last frame came with another title.
    pub fn takes_title(&mut self) -> bool {
        let title = self.frame().title.clone();
        self.set_title(&title)
    }

    fn set_title(&mut self, said: &str) -> bool {
        let new = said != self.said;
        if new {
            said.clone_into(&mut self.said);
            self.title = one_line(said);
        }
        new
    }

    /// The program's. None if it gave none.
    pub fn own_title(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }

    /// What runs in front, by the name of its file. None while nobody knows.
    pub fn program(&self) -> Option<&str> {
        self.status.as_ref()?.programs.first().map(String::as_str)
    }

    /// The process of that.
    pub fn front(&self) -> Option<u32> {
        sofya_kernel::foreground(self.status.as_ref()?.shell?)
    }

    /// Whether what runs there may have windows of its own, here or on another machine.
    pub fn may_have_its_own_windows(&self) -> bool {
        self.fronts(|_| true)
    }

    /// Whether Control B is for what runs there. An ssh alone may only show a shell: what has windows at the other side
    /// takes the alternate screen, and so does an editor, which nothing here tells from a tmux. The client of mosh
    /// takes it by itself, whatever is there.
    pub fn takes_control_b(&self) -> bool {
        self.fronts(|program| program != "ssh" || self.alternate != Some(false))
    }

    /// Whether one of `WITH_THEIR_OWN` that is so runs there. Nobody knows before the server says it, and it may be.
    fn fronts(&self, is_so: impl Fn(&str) -> bool) -> bool {
        let own = |program: &String| WITH_THEIR_OWN.contains(&program.as_str()) && is_so(program);
        self.link.is_some() && self.status.as_ref().is_none_or(|status| status.programs.iter().any(own))
    }

    /// Where its shell is, as far as anyone knows.
    pub fn folder(&self) -> Option<PathBuf> {
        let now = self.status.as_ref().and_then(|status| status.folder.clone()).map(PathBuf::from);
        now.or_else(|| self.pane.folder.clone())
    }

    /// Its own name, or what runs there.
    pub fn label(&self) -> String {
        if self.pane.name.is_empty() { self.what_runs() } else { self.pane.name.clone() }
    }

    /// The program in front, or the one that starts when it wakes.
    pub fn what_runs(&self) -> String {
        self.program().map_or_else(|| wakes_with(&self.pane), readable)
    }

    /// What there is to tell it by when nobody gave a name to it or to its session.
    pub fn place(&self) -> String {
        let folder = self.folder().map(|folder| format!(" · {}", last_name(&folder)));
        format!("{}{}", self.label(), folder.unwrap_or_default())
    }

    #[cfg(test)]
    pub fn link_to(&mut self, stream: std::os::unix::net::UnixStream, tell: impl Fn(News) + Send + 'static) {
        self.link = Some(Link::open(stream, 1, &self.frame, tell).unwrap());
    }
}

/// What a window that sleeps runs when it wakes.
pub fn wakes_with(pane: &Pane) -> String {
    let shell = env::var_os("SHELL").unwrap_or_else(|| "sh".into());
    let program = Path::new(pane.runs().first().unwrap_or(&shell));
    readable(&program.file_name().unwrap_or(program.as_os_str()).to_string_lossy())
}

/// Of a folder, as a prompt that has no room for the rest.
fn last_name(folder: &Path) -> String {
    if env::home_dir().is_some_and(|home| home == folder) {
        return "~".into();
    }
    readable(&folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy()) // the root has none
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixStream, sync::mpsc};

    use sofya_wire::{Inbox, Reply, Screen, pack};

    use super::*;

    const GRID: Size = Size { cols: 80, rows: 24, cell: [10, 20] };

    /// A view that is awake, the server's end of its link, and what it's told.
    fn open() -> (View, UnixStream, mpsc::Receiver<News>) {
        let mut view = View::new(Pane { folder: Some("/me/notes".into()), ..Pane::default() });
        let (stream, server) = UnixStream::pair().unwrap();
        let (tell, told) = mpsc::channel();
        view.link_to(stream, move |news| tell.send(news).unwrap_or_default());
        (view, server, told)
    }

    fn heard(server: &mut UnixStream) -> Vec<Request> {
        let mut inbox = Inbox::default();
        while inbox.fill(server).unwrap() {}
        std::iter::from_fn(|| inbox.take().unwrap()).collect()
    }

    #[test]
    fn a_program_hears_of_each_new_size_once_and_only_while_it_shows() {
        let (mut view, mut server, _told) = open();
        let shorter = Size { rows: 23, ..GRID };
        view.fit(shorter);
        view.attach(GRID);
        for grid in [GRID, shorter, shorter, GRID, GRID] {
            view.fit(grid);
        }
        view.detach();
        view.detach();
        view.fit(shorter);
        drop(view);
        let heard = heard(&mut server);
        assert!(matches!(heard[2], Request::Attach { size: GRID, .. }), "{heard:?}");
        assert_eq!(heard[3..], [Request::Resize(shorter), Request::Resize(GRID), Request::Detach]);
    }

    #[test]
    fn a_window_is_named_by_what_runs_there_or_by_its_user() {
        let (mut view, _server, _told) = open();
        (view.pane.command, view.pane.rerun) = (vec!["/usr/bin/ssh".into(), "somewhere".into()], true);
        assert_eq!((view.label(), view.place()), ("ssh".into(), "ssh · notes".into()), "or what will");
        let status = |program: &str, folder: &str| Status {
            programs: vec![program.into(), "less".into()],
            folder: Some(folder.into()),
            ..Status::default()
        };
        view.note(status("vim", "/me/code"));
        assert_eq!((view.label(), view.place()), ("vim".into(), "vim · code".into()), "its shell went there");
        view.note(status("a\nb", "/"));
        assert_eq!(view.place(), "a?b · /");
        view.pane.name = "tests".into();
        assert_eq!(view.label(), "tests");
        view.end(None);
        view.pane.name.clear();
        (view.pane.rerun, view.pane.folder) = (false, None);
        assert_eq!((view.place(), view.what_runs()), (view.what_runs(), wakes_with(&Pane::default())), "a shell");
    }

    #[test]
    fn a_program_gives_its_title_in_a_frame_or_out_of_sight() {
        let (mut view, mut server, told) = open();
        assert_eq!(view.own_title(), None);
        for (title, shown) in [("vim\n", Some("vim")), ("", None)] {
            let mut bytes = vec![];
            pack(&Reply::Screen(Box::new(Screen { title: title.into(), ..Screen::default() })), &mut bytes).unwrap();
            std::io::Write::write_all(&mut server, &bytes).unwrap();
            assert_eq!(told.recv().unwrap(), News::NewFrame);
            assert!(view.takes_title());
            assert_eq!(view.own_title(), shown);
            assert!(!view.takes_title(), "the same one");
        }
        view.note(Status { title: "top".into(), ..Status::default() });
        assert_eq!(view.own_title(), Some("top"));
    }

    #[test]
    fn what_happens_where_nobody_looks_is_marked_until_somebody_does() {
        let (mut view, _server, _told) = open();
        view.note(Status { printed: true, rang: true, ..Status::default() });
        assert!(view.printed && view.rang);
        view.attach(GRID);
        view.rang = false; // the window that shows it has the keyboard
        view.note(Status { printed: true, rang: true, ..Status::default() });
        assert!(!view.printed && !view.rang, "from before it showed");
    }

    #[test]
    fn control_b_is_for_what_may_have_windows_of_its_own_and_nobody_knows_at_first() {
        let (mut view, _server, _told) = open();
        assert!(view.takes_control_b(), "it may be a tmux");
        let (always, never, whole) = ([true; 3], [false; 3], [true, false, true]);
        for (programs, own) in [
            (&["zsh"][..], never),
            (&["vim"], never),
            (&["tmux"], always),
            (&["screen"], always),
            (&["mosh-client"], always),
            (&["ssh"], whole),
            (&["sh", "ssh"], whole), // a script that goes somewhere
            (&["sshd"], never),
            (&["sofya", "sofya-server"], never), // what was typed to come here, as it was then
            (&[], never),
        ] {
            let programs = programs.iter().copied().map(String::from).collect();
            view.note(Status { programs, ..Status::default() });
            // The first is all that a server from an older build says.
            for (alternate, own) in [None, Some(false), Some(true)].into_iter().zip(own) {
                view.alternate = alternate;
                assert_eq!(view.takes_control_b(), own, "{:?}, {alternate:?}", view.status);
            }
        }
        view.end(None);
        assert!(!view.takes_control_b(), "it sleeps, and there's no other way out of it");
    }

    #[test]
    fn whoever_cannot_type_reads_why() {
        let (mut view, _server, _told) = open();
        view.attach(GRID);
        assert_eq!(view.notice(), None);
        view.lose();
        assert!(view.notice().unwrap().starts_with("open in another window"));
        view.attach(GRID);
        assert_eq!(view.notice(), None, "it's back");
        view.end(None);
        assert!(view.notice().unwrap().starts_with("asleep"));
        view.end(Some("vim didn't start".into()));
        assert_eq!(view.notice().unwrap(), "vim didn't start");
    }
}
