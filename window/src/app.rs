//! The windows, all in one process: a Mac gives each process an icon in the Dock.

use std::{ffi::OsString, fs, path::PathBuf, time::Instant};

use rustix::process::{Pid, getppid};
use winit::{
    application::ApplicationHandler,
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::macos::ActiveEventLoopExtMacOS,
    window::WindowId,
};

use crate::{
    Outcome,
    build::Build,
    door::{self, Ask, Caller, door},
    keys::{Shortcut, without_window},
    link::News,
    memory,
    painter::Gpu,
    quit::{before_quitting, end_one},
    report,
    sessions::{self, Session, SpawnRequest, note},
    settings,
    tab::AppEvent,
    window::{Area, SavedWindow, Tabs, TerminalWindow, Wish},
};

#[derive(Clone)]
pub struct Options {
    /// What to say, instead of opening a window.
    pub print: Option<&'static str>,
    /// In logical pixels. None for the usual one.
    pub font_size: Option<f32>,
    /// Where to save a picture, instead of opening a window.
    pub shot: Option<PathBuf>,
    /// Where to write, for each frame, when it was drawn and how long that took.
    pub pace: Option<PathBuf>,
    /// Which one to join, or start, whether or not a window has it.
    pub session: Option<String>,
    /// Empty for the user's shell.
    pub command: Vec<OsString>,
}

impl Options {
    pub fn font_size(&self) -> f32 {
        self.font_size.unwrap_or_else(memory::font_size)
    }

    /// What to show: the session that was asked for, or all there is.
    pub fn windows(&self) -> Outcome<Vec<Tabs>> {
        if self.session.is_none() && self.command.is_empty() { all() } else { Ok(vec![Tabs::one(self.one()?)]) }
    }

    /// Those that run already, or have a name to run by.
    fn sessions(&self) -> Outcome<Vec<Session>> {
        match &self.session {
            Some(name) => Ok(vec![sessions::join(name, &self.command)?]),
            None if self.command.is_empty() => sessions::unseen(),
            None => Ok(vec![]),
        }
    }

    /// One for a picture, which is no reason to bring back what ended with the Mac.
    pub fn one(&self) -> Outcome<Session> {
        self.sessions()?.into_iter().next().map_or_else(
            || sessions::start_new(SpawnRequest { command: self.command.clone(), ..SpawnRequest::default() }),
            Ok,
        )
    }
}

/// All that have no window, or a new one if there is none.
fn all() -> Outcome<Vec<Tabs>> {
    let mut found = sessions::unseen()?;
    found.extend(sessions::lost()?);
    if found.is_empty() {
        found.push(sessions::start_new(SpawnRequest::default())?);
    }
    Ok(Tabs::gather(found))
}

/// Whether to go on with no window, as apps do on a Mac. What someone started by hand, in a
/// terminal that waits for it, ends with its last window instead. Shells notice neither.
fn stays() -> bool {
    getppid().is_some_and(Pid::is_init)
}

/// Runs the app until it's told to quit, or the last window is closed.
pub fn run(options: Options) -> Outcome<()> {
    let events = EventLoop::with_user_event().build()?;
    let mut app = App {
        options,
        stays: stays(),
        build: Build::this()?,
        proxy: events.create_proxy(),
        gpu: None,
        windows: vec![],
        used: None,
        rising: None,
        closed: vec![],
        error: None,
    };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

/// Tabs that were closed at once: one of a window, or all of them.
struct Closed {
    /// When their window was born.
    window: u128,
    /// Where that one was, or which of them showed.
    place: usize,
    sessions: Vec<String>,
}

struct App {
    options: Options,
    stays: bool,
    build: Build,
    proxy: EventLoopProxy<AppEvent>,
    /// All the windows draw with the same one. The first of them finds it, and the last one takes
    /// it along: it's half of the memory.
    gpu: Option<Gpu>,
    windows: Vec<TerminalWindow>,
    /// The window that had the keyboard last.
    used: Option<WindowId>,
    /// The one that comes out of the Dock, to be in front once it's there.
    rising: Option<WindowId>,
    /// The last one at the end.
    closed: Vec<Closed>,
    /// Why the last window closed, when it wasn't the user's wish.
    error: Option<Box<dyn std::error::Error>>,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop, tabs: Tabs, saved: SavedWindow, font_size: f32) -> Outcome<()> {
        // It has room for the frames of one window.
        let pace = self.options.pace.as_deref().filter(|_| self.windows.is_empty());
        let window = TerminalWindow::open(events, &mut self.gpu, &self.proxy, tabs, font_size, saved, pace)?;
        self.windows.push(window);
        Ok(())
    }

    /// Each where it was.
    fn open_all(&mut self, events: &ActiveEventLoop, windows: Vec<Tabs>) -> Outcome<()> {
        windows.into_iter().try_for_each(|tabs| self.reopen(events, tabs))
    }

    /// As the one that showed was.
    fn reopen(&mut self, events: &ActiveEventLoop, tabs: Tabs) -> Outcome<()> {
        let shown = tabs.sessions.get(tabs.shown);
        let mut saved = shown.map_or_default(|session| SavedWindow::read(&note(&session.place)));
        saved.area = saved.area.filter(|area| is_visible(events, area));
        let font_size = self.windows.last().map_or_else(|| self.options.font_size(), TerminalWindow::font_size);
        self.open(events, tabs, saved, font_size)
    }

    /// A new shell, in a window beside this one if there's one, and in the same folder.
    fn open_beside(&mut self, events: &ActiveEventLoop, id: Option<WindowId>) -> Outcome<()> {
        let beside = self.windows.iter().find(|window| Some(window.id()) == id);
        let saved = SavedWindow { area: beside.and_then(TerminalWindow::area_beside), full_screen: false };
        let font_size = beside.map_or_else(|| self.options.font_size(), TerminalWindow::font_size);
        let session = sessions::start_new(beside.map_or_default(TerminalWindow::spawn_request))?;
        self.open(events, Tabs::one(session), saved, font_size)
    }

    /// In a tab of the window used last, which is where it was typed if it was in one of ours.
    fn run(&mut self, events: &ActiveEventLoop, request: SpawnRequest) -> Outcome<()> {
        let session = sessions::start_new(request)?;
        let used = self.windows.iter().position(|window| Some(window.id()) == self.used);
        let index = used.or_else(|| self.windows.len().checked_sub(1));
        if let Some(window) = index.map(|index| &mut self.windows[index]) {
            window.add(session, window.next())?;
        } else {
            self.reopen(events, Tabs::one(session))?;
        }
        let window = index.map_or_else(|| self.windows.last(), |index| self.windows.get(index));
        self.rising = window.filter(|window| !window.raise()).map(TerminalWindow::id);
        Ok(())
    }

    /// A door is a comfort: without one, others open windows of their own.
    fn open_door(&self) {
        let proxy = self.proxy.clone();
        // It fails when the app is leaving, and then nobody gets an answer.
        let tell = move |ask, caller| drop(proxy.send_event(AppEvent::Asked(ask, caller)));
        if let Err(error) = door().and_then(|door| Ok(door::open(&door, tell)?)) {
            eprintln!("sofya -e will open a window: {error}");
        }
    }

    /// One that has to give way leaves without a word, and whoever asked does as if nobody was there.
    fn hear(&mut self, events: &ActiveEventLoop, ask: Ask, mut caller: Caller) {
        if self.windows.is_empty() && self.build.is_old() {
            return events.exit();
        }
        if !caller.waits() {
            return;
        }
        let done = match ask {
            Ask::Open(request) => self.run(events, request),
            Ask::Door => Ok(()),
        };
        caller.answer(&done); // it's for them to say what went wrong
        self.settle(events, Ok(()));
    }

    /// Brings back the last tabs that were closed and whose shells are still there.
    fn undo_close(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        while let Some(Closed { window, place, sessions }) = self.closed.pop() {
            let found = sessions.iter().filter_map(|name| sessions::take(name).transpose());
            let found = found.collect::<Outcome<Vec<_>>>()?;
            if found.is_empty() {
                continue;
            }
            if let Some(window) = self.windows.iter_mut().find(|one| one.born == window) {
                return found.into_iter().try_for_each(|session| window.add(session, place));
            }
            let shown = place.min(found.len() - 1);
            return self.reopen(events, Tabs { sessions: found, shown });
        }
        Ok(())
    }

    /// Opens what there is, or lets a newer build do it.
    fn wake(&mut self, events: &ActiveEventLoop) {
        if self.build.is_old() {
            match give_way(&self.build) {
                Ok(()) => return events.exit(),
                Err(error) => report(&*error), // and this one opens them
            }
            self.open_door();
        }
        let opened = all().and_then(|windows| self.open_all(events, windows));
        self.settle(events, opened);
    }

    /// Shows what the settings say by now. Quitting would do it too, and end every shell.
    fn reload(&mut self) {
        let before = settings::now().size;
        settings::load();
        let size = Some(settings::now().size).filter(|size| size.total_cmp(&before).is_ne());
        self.windows.iter_mut().for_each(|window| window.dress(size));
    }

    /// A key that no window had.
    fn obey(&mut self, events: &ActiveEventLoop, shortcut: &Shortcut) {
        if self.windows.is_empty() && self.build.is_old() {
            return self.wake(events);
        }
        let reopens = *shortcut == Shortcut::Reopen;
        let opened = if reopens { self.undo_close(events) } else { self.open_beside(events, None) };
        self.settle(events, opened);
        if reopens && self.windows.is_empty() {
            self.wake(events); // what this app didn't close, or a new shell
        }
    }

    /// Lets go of the windows with no tabs. When none is left it rests, or leaves if something went
    /// wrong, and otherwise says what did while the others go on.
    fn settle(&mut self, events: &ActiveEventLoop, result: Outcome<()>) {
        if let Some(last) = self.windows.last() {
            self.options.font_size = Some(last.font_size()); // for the one after it
        }
        self.windows.retain(|window| !window.is_empty());
        match result {
            Err(error) if !self.windows.is_empty() => report(&*error),
            Ok(()) if !self.windows.is_empty() => {}
            Ok(()) if self.stays => self.gpu = None,
            result => {
                self.error = result.err();
                events.exit();
            }
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    /// winit gives a window only once the app is running.
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.windows.is_empty() {
            // Or a Mac set to prefer tabs makes one of each new window.
            events.set_allows_automatic_window_tabbing(false);
            if !sofya_app::ask_first(before_quitting) {
                eprintln!("quitting will leave the shells running");
            }
            let proxy = self.proxy.clone();
            // It fails once the app is leaving, and then there's nobody to open anything.
            if !sofya_app::when_opened_again(move || drop(proxy.send_event(AppEvent::Opened))) {
                self.stays = false; // or nothing would bring a window
            }
            let proxy = self.proxy.clone();
            sofya_app::watch_keys(move |letter, shift| {
                without_window(letter, shift).is_some_and(|key| proxy.send_event(AppEvent::Pressed(key)).is_ok())
            });
            let proxy = self.proxy.clone();
            sofya_notify::when_clicked(move |session| drop(proxy.send_event(AppEvent::Called(session))));
            self.open_door();
            let opened = self.options.windows().and_then(|windows| self.open_all(events, windows));
            self.settle(events, opened);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Tab(tab, News::Over(result)) => {
                // One that was closed is over too, and nobody has to know.
                if let Some(window) = self.windows.iter_mut().find(|window| window.has(tab)) {
                    window.lose(tab);
                    self.settle(events, result.map_err(Into::into));
                }
            }
            AppEvent::Tab(tab, news) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.has(tab)) {
                    window.hear(tab, news);
                }
            }
            // With a window, macOS brings it to the front.
            AppEvent::Opened if self.windows.is_empty() => self.wake(events),
            AppEvent::Opened => {}
            AppEvent::Pressed(shortcut) => self.obey(events, &shortcut),
            AppEvent::Asked(ask, caller) => self.hear(events, ask, caller),
            // macOS brings the app to the front by itself, but not the right window.
            AppEvent::Called(session) => {
                if let Some(window) = self.windows.iter_mut().find_map(|one| one.answer(&session).then_some(one)) {
                    self.rising = (!window.raise()).then(|| window.id());
                }
            }
            AppEvent::Dropped(id, text) => {
                if let Some(window) = self.windows.iter().find(|window| window.id() == id) {
                    window.paste(text);
                }
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            self.windows.iter().for_each(TerminalWindow::blink);
            self.windows.iter_mut().for_each(TerminalWindow::enter_full_screen);
            self.windows.iter_mut().for_each(TerminalWindow::rest);
            self.windows.iter_mut().for_each(TerminalWindow::retry);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let next: Option<Instant> = self.windows.iter().filter_map(TerminalWindow::next_wake).min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    /// Command Q, a shutdown, and the last window if it goes with it.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.windows.iter_mut().for_each(TerminalWindow::note);
        if let Err(error) = sessions::sweep() {
            eprintln!("a tab that's over may come back: {error}");
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        if matches!(event, WindowEvent::Focused(true)) {
            self.used = Some(id);
        }
        if self.rising == Some(id) && window.raise() {
            self.rising = None;
        }
        match window.handle(event) {
            Some(Wish::Close) => {
                let (session, place) = window.close();
                self.closed.push(Closed { window: window.born, place, sessions: vec![session] });
                self.settle(events, Ok(()));
            }
            Some(Wish::CloseAll) => {
                let (sessions, place) = window.close_all();
                self.closed.push(Closed { window: window.born, place, sessions });
                self.settle(events, Ok(()));
            }
            Some(Wish::End) => {
                let ended = end_one(&window.tab().place);
                self.settle(events, ended);
            }
            Some(Wish::OpenTab) => {
                let place = window.next();
                let opened = sessions::start_new(window.spawn_request()).and_then(|session| window.add(session, place));
                self.settle(events, opened);
            }
            Some(Wish::Open) => {
                let opened = self.open_beside(events, Some(id));
                self.settle(events, opened);
            }
            Some(Wish::Reload) => self.reload(),
            Some(Wish::Reopen) => {
                let opened = self.undo_close(events);
                self.settle(events, opened);
            }
            None => {}
        }
    }
}

/// Opens the build that took the place of this one, which has to leave then.
fn give_way(build: &Build) -> Outcome<()> {
    // The new one would ask for the door, and wait for this one, which waits for it to open.
    let _ = fs::remove_file(door()?); // it may be another's, and gone
    build.open_new()
}

/// Not on a screen that's gone, nor under the edge of one: its middle can be seen.
fn is_visible(events: &ActiveEventLoop, area: &Area) -> bool {
    events.available_monitors().any(|monitor| area.has_middle_in(monitor.position(), monitor.size()))
}
