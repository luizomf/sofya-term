//! The windows, all in one process: a Mac gives each process an icon in the Dock.

use std::{ffi::OsString, path::PathBuf, time::Instant};

use winit::{
    application::ApplicationHandler,
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::WindowId,
};

use crate::{
    Outcome,
    link::News,
    painter::Gpu,
    quit::{end_one, may_quit},
    report,
    sessions::{self, Session, note},
    tab::Told,
    window::{Area, Stay, Tabs, TerminalWindow, Wish},
};

#[derive(Clone)]
pub struct Options {
    /// In logical pixels.
    pub font_size: f32,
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
    /// Those to show: the one that was asked for, or all that lost their window, or a new one.
    pub fn sessions(&self) -> Outcome<Vec<Session>> {
        if let Some(name) = &self.session {
            return Ok(vec![sessions::join(name, &self.command)?]);
        }
        let mut found = if self.command.is_empty() { sessions::unseen()? } else { vec![] };
        if found.is_empty() {
            found.push(sessions::start_new(&self.command)?);
        }
        Ok(found)
    }
}

/// Until the last window is closed, which the shells don't notice.
pub fn run(options: Options) -> Outcome<()> {
    let events = EventLoop::with_user_event().build()?;
    let mut app =
        App { options, proxy: events.create_proxy(), gpu: None, windows: vec![], closed: vec![], error: None };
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
    proxy: EventLoopProxy<Told>,
    /// All the windows draw with the same one. The first of them finds it.
    gpu: Option<Gpu>,
    windows: Vec<TerminalWindow>,
    /// The last one at the end.
    closed: Vec<Closed>,
    /// Why the last window closed, when it wasn't the user's wish.
    error: Option<Box<dyn std::error::Error>>,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop, tabs: Tabs, stay: Stay, font_size: f32) -> Outcome<()> {
        // It has room for the frames of one window.
        let pace = self.options.pace.as_deref().filter(|_| self.windows.is_empty());
        let window = TerminalWindow::open(events, &mut self.gpu, &self.proxy, tabs, font_size, stay, pace)?;
        self.windows.push(window);
        Ok(())
    }

    /// Those whose windows are gone, each where it was.
    fn open_all(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        for session in self.options.sessions()? {
            self.reopen(events, Tabs::one(session))?;
        }
        Ok(())
    }

    /// As the one that showed was.
    fn reopen(&mut self, events: &ActiveEventLoop, tabs: Tabs) -> Outcome<()> {
        let shown = tabs.sessions.get(tabs.shown);
        let mut stay = shown.map(|session| Stay::read(&note(&session.place))).unwrap_or_default();
        stay.area = stay.area.filter(|area| is_visible(events, area));
        let font_size = self.windows.last().map_or(self.options.font_size, TerminalWindow::font_size);
        self.open(events, tabs, stay, font_size)
    }

    /// A new shell, in a window beside this one.
    fn open_beside(&mut self, events: &ActiveEventLoop, id: WindowId) -> Outcome<()> {
        let beside = self.windows.iter().find(|window| window.id() == id);
        let stay = Stay { area: beside.and_then(TerminalWindow::area_beside), full_screen: false };
        let font_size = beside.map_or(self.options.font_size, TerminalWindow::font_size);
        self.open(events, Tabs::one(sessions::start_new(&[])?), stay, font_size)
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
            self.reopen(events, Tabs { sessions: found, shown })?;
            // Those that this window had lost before come back to it too.
            if let Some(back) = self.windows.last() {
                self.closed.iter_mut().filter(|one| one.window == window).for_each(|one| one.window = back.born);
            }
            return Ok(());
        }
        Ok(())
    }

    /// Leaves when no window is left, and otherwise says what went wrong while the others go on.
    fn settle(&mut self, events: &ActiveEventLoop, result: Outcome<()>) {
        self.windows.retain(|window| !window.is_empty());
        if self.windows.is_empty() {
            self.error = result.err();
            events.exit();
        } else if let Err(error) = result {
            report(&*error);
        }
    }
}

impl ApplicationHandler<Told> for App {
    /// winit gives a window only once the app is running.
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.windows.is_empty() {
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::ActiveEventLoopExtMacOS;
                // Or a Mac set to prefer tabs makes one of each new window.
                events.set_allows_automatic_window_tabbing(false);
            }
            if !sofya_quit::ask_first(may_quit) {
                eprintln!("quitting will leave the shells running");
            }
            let opened = self.open_all(events);
            self.settle(events, opened);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, told: Told) {
        match told {
            Told::Tab(tab, News::Over(result)) => {
                // One that was closed is over too, and nobody has to know.
                if let Some(window) = self.windows.iter_mut().find(|window| window.has(tab)) {
                    window.lose(tab);
                    self.settle(events, result.map_err(Into::into));
                }
            }
            Told::Tab(tab, news) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.has(tab)) {
                    window.hear(tab, news);
                }
            }
            Told::Dropped(id, text) => {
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
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let next: Option<Instant> = self.windows.iter().filter_map(TerminalWindow::next_wake).min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        match window.handle(event) {
            Some(Wish::Close) => {
                window.note();
                let (session, place) = window.close();
                self.closed.push(Closed { window: window.born, place, sessions: vec![session] });
                self.settle(events, Ok(()));
            }
            Some(Wish::CloseAll) => {
                window.note();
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
                let opened = sessions::start_new(&[]).and_then(|session| window.add(session, place));
                self.settle(events, opened);
            }
            Some(Wish::Open) => {
                let opened = self.open_beside(events, id);
                self.settle(events, opened);
            }
            Some(Wish::Reopen) => {
                let opened = self.undo_close(events);
                self.settle(events, opened);
            }
            None => {}
        }
    }
}

/// Not on a screen that's gone, nor under the edge of one: its middle can be seen.
fn is_visible(events: &ActiveEventLoop, area: &Area) -> bool {
    events.available_monitors().any(|monitor| area.has_middle_in(monitor.position(), monitor.size()))
}
