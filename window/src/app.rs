//! The windows, all in one process: a Mac gives each process an icon in the Dock.

mod come;
mod machines;

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs, mem,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use machines::{Then, Wait};
use rustix::process::{Pid, getppid};
use sofya_cli::Hop;
use sofya_kernel::{Changes, Notices};
use sofya_panes::{List, Pane, index, is_plain};
use winit::{
    application::ApplicationHandler,
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    window::WindowId,
};

use crate::{
    Outcome, back,
    build::Build,
    calls::{self, Calls, Heard},
    door::{self, Ask, Caller, door},
    far::{self, machine_of},
    keys::{Shortcut, without_window},
    leftover::Leftovers,
    link::News,
    memory,
    notice::{self, Board, Notice, Room},
    painter::Gpu,
    quit::{Fate, before_quitting, end_leftovers, end_same},
    report,
    saved::{Area, Closed, Keeper, Saved, SavedTab, SavedWindow},
    sessions::{Named, SpawnRequest, begin},
    settings,
    shells::Shells,
    system,
    tab::{AppEvent, Tab, one_line},
    view::{MOMENT, View},
    window::TerminalWindow,
};

/// After the list changed, for what else is about to: many windows may end at once, and a server makes its
/// socket a moment before it answers there.
const TOGETHER: Duration = Duration::from_millis(20);

/// A window of this machine, whichever.
const HERE: u32 = 0;

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// What to say, instead of opening a window.
    pub print: Option<String>,
    /// In logical pixels. None for the usual one.
    pub font_size: Option<f32>,
    /// Where to save a picture, instead of opening a window.
    pub shot: Option<PathBuf>,
    /// Where to write, for each frame, when it was drawn and how long that took.
    pub pace: Option<PathBuf>,
    /// The pane to show.
    pub show: Option<u32>,
    /// Another machine to show.
    pub visit: Option<Hop>,
    /// Empty for the user's shell.
    pub command: Vec<OsString>,
}

impl Options {
    pub fn font_size(&self) -> f32 {
        self.font_size.unwrap_or_else(memory::font_size)
    }
}

/// What only the app can do, and a window asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Open,
    OpenTab,
    Reopen,
    /// The tab that shows.
    Close,
    /// The window, with all its tabs.
    CloseAll,
    /// Another window in the session that shows.
    OpenWindow,
    /// The window of it that shows, for good.
    End,
    /// The same one, until somebody goes there.
    Sleep,
    /// The session that the tab showed before.
    GoBack,
    /// The terminal that it was before any session.
    Leave,
    /// This pane, in the tab that shows it or in this one, or in a new one.
    Go {
        pane: u32,
        new_tab: bool,
    },
    /// The same, with a new session in this folder.
    Begin {
        folder: PathBuf,
        new_tab: bool,
    },
    /// To read the settings again.
    Reload,
}

/// Whether to go on with no window, as apps do on a Mac. What someone started by hand, in a
/// terminal that waits for it, ends with its last window instead. Shells notice neither.
fn stays() -> bool {
    getppid().is_some_and(Pid::is_init)
}

/// Runs the app until it's told to quit, or the last window is closed.
pub fn run(options: Options, list: List) -> Outcome<()> {
    let events = system::event_loop()?;
    let proxy = events.create_proxy();
    // It fails when the app is leaving, and nobody is left to tell.
    let list = Shells::new(list, move |told| drop(proxy.send_event(AppEvent::Far(told))));
    let mut app = App {
        options,
        keeper: None,
        list,
        waiting: HashMap::new(),
        stays: stays(),
        build: Build::this()?,
        proxy: events.create_proxy(),
        gpu: None,
        windows: vec![],
        used: None,
        rising: None,
        saved: Saved::default(),
        leftovers: Leftovers::default(),
        stale: false,
        error: None,
        damaged: HashSet::new(),
        calls: Calls::default(),
        board: Board::default(),
        followed: HashSet::new(),
    };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

/// For its user, who may mend the file or let it go.
fn tell_damaged(list: &List, pane: &Pane) -> String {
    let (number, file, damage) = (pane.number, list.place(pane.number).file, pane.damage.as_deref());
    let (file, damage) = (file.display(), damage.unwrap_or_default());
    format!("A window can't be read, and may have no tab: {file}: {damage}. To end it: sofya kill-window -t %{number}")
}

struct App {
    options: Options,
    list: Shells,
    /// What other machines are about to answer, by the number that comes with it.
    waiting: HashMap<u64, Wait>,
    /// None while another app writes down how its windows are, or when this one gave way to a new build.
    keeper: Option<Keeper>,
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
    /// The windows that were there the last time and don't show, and what was closed.
    saved: Saved,
    /// What the tabs had, and what of it ends now.
    leftovers: Leftovers,
    /// What's written down isn't how things are.
    stale: bool,
    /// Why the last window closed, when it wasn't the user's wish.
    error: Option<Box<dyn std::error::Error>>,
    /// The panes that can't be read, and that the user was told of.
    damaged: HashSet<u32>,
    /// What agents do for the user, in any window.
    calls: Calls,
    board: Board,
    /// The panes of this machine that tell of it.
    followed: HashSet<u32>,
}

impl App {
    /// Opens a window with these tabs, where it was. None of them shows elsewhere, and those that are gone stay so.
    fn open(&mut self, events: &ActiveEventLoop, mut saved: SavedWindow, panes: &[Pane]) -> Outcome<()> {
        let taken = self.sessions();
        let front = saved.tabs.get(saved.front).map(|tab| tab.session.clone());
        let tabs = saved.tabs.iter().filter(|tab| !taken.contains(&tab.session));
        let tabs: Vec<_> = tabs.filter_map(|tab| Tab::new(tab, panes)).collect();
        if tabs.is_empty() {
            return Ok(());
        }
        saved.front = tabs.iter().position(|tab| Some(&tab.session) == front.as_ref()).unwrap_or(0);
        saved.area = saved.area.filter(|area| is_visible(events, area));
        let font_size = self.windows.last().map_or_else(|| self.options.font_size(), TerminalWindow::font_size);
        let mut window = TerminalWindow::open(events, &mut self.gpu, &self.proxy, &self.list, tabs, &saved, font_size)?;
        // It has room for the frames of one window.
        if let Some(file) = self.options.pace.as_deref().filter(|_| self.windows.is_empty()) {
            window.keep_pace(file)?;
        }
        self.windows.push(window);
        Ok(())
    }

    /// Those that have a tab.
    fn sessions(&self) -> HashSet<String> {
        self.tabs().map(|tab| tab.session.clone()).collect()
    }

    fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.windows.iter().flat_map(TerminalWindow::tabs)
    }

    /// The same, by the names that they have in this list.
    fn taken(&self, panes: &[Pane]) -> HashSet<String> {
        let shown = self.tabs().flat_map(|tab| &tab.views).map(|view| view.pane.number).collect();
        back::sessions_of(panes, &shown)
    }

    /// The list, and a word about what can't be read in it, once: no tab shows that.
    fn read_list(&mut self) -> Outcome<Vec<Pane>> {
        let (damaged, panes): (Vec<_>, _) = self.list.read_all()?.into_iter().partition(|pane| pane.damage.is_some());
        let damaged = damaged.iter().filter(|pane| self.damaged.insert(pane.number));
        let lines: Vec<_> = damaged.map(|pane| tell_damaged(self.list.here(), pane)).collect();
        if !lines.is_empty() {
            report(&*Box::<dyn std::error::Error>::from(lines.join("\n")));
        }
        Ok(panes)
    }

    /// Everything that was there the last time, or a new session if there's nothing.
    fn open_all(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        let panes = self.read_list()?;
        let Saved { windows, closed } = mem::take(&mut self.saved);
        self.saved.closed = closed;
        let mut opened = Ok(());
        for window in windows {
            let saved = window.clone();
            if let Err(error) = self.open(events, window, &panes) {
                self.saved.windows.push(saved); // or the next time would know nothing of it
                opened = Err(error);
            }
        }
        if self.windows.is_empty() && opened.is_ok() {
            return self.open_new(events, None, SpawnRequest::default());
        }
        opened
    }

    /// Reads what was there, unless another app has it: then this one is only for what it's asked to show.
    fn remember(&mut self) -> Outcome<()> {
        if self.keeper.is_none() {
            self.keeper = Keeper::take(self.list.here())?;
        }
        if self.keeper.is_some() {
            let panes = self.list.read()?;
            // What goes on elsewhere goes on without a tab too.
            let awake = |pane| machine_of(pane).is_none() && self.list.is_awake(pane);
            self.saved = Saved::begin(Saved::read(self.list.here()), &panes, awake);
            self.leftovers.sweep(&self.list, &panes, &self.saved);
        }
        Ok(())
    }

    fn begin(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        self.remember()?;
        if let Some(pane) = self.options.show.take() {
            return self.show(events, pane, None);
        }
        if let Some(hop) = self.options.visit.take() {
            return self.visit(vec![hop], None);
        }
        if self.options.command.is_empty() {
            return self.open_all(events);
        }
        let request = SpawnRequest { command: mem::take(&mut self.options.command), ..SpawnRequest::default() };
        self.open_new(events, None, request)
    }

    /// A new session in a window of its own.
    fn open_new(&mut self, events: &ActiveEventLoop, area: Option<Area>, request: SpawnRequest) -> Outcome<()> {
        let pane = begin(self.list.here(), request, Named::Automatically)?;
        let tabs = vec![SavedTab::from(&pane)];
        self.open(events, SavedWindow { area, tabs, ..SavedWindow::default() }, &self.list.read()?)
    }

    /// A new session, in a window beside this one if there's one, and in the same folder.
    fn open_beside(&mut self, events: &ActiveEventLoop, id: Option<WindowId>) -> Outcome<()> {
        let beside = self.windows.iter().find(|window| Some(window.id()) == id);
        let area = beside.and_then(TerminalWindow::area_beside);
        if let Some(pane) = beside.and_then(Self::elsewhere) {
            return self.begin_there(pane, false, Then::Open(area));
        }
        let request = beside.map_or_default(TerminalWindow::spawn_request);
        self.open_new(events, area, request)
    }

    /// Shows a pane where its session has a tab. If it has none, the tab with the pane `from` shows it, or a new one
    /// of the window used last.
    fn show(&mut self, events: &ActiveEventLoop, pane: u32, from: Option<u32>) -> Outcome<()> {
        let panes = self.list.read()?;
        let found = panes.iter().find(|one| one.number == pane);
        let tab = SavedTab::from(found.ok_or_else(|| format!("there's no window %{pane}"))?);
        self.follow_list(&panes, true); // it may be newer than what the windows know
        self.drop_empty();
        let mut shown = self.windows.iter_mut().position(|window| window.go_to(pane));
        if let Some(from) = from.filter(|_| shown.is_none()) {
            let turn = |window: &mut TerminalWindow| Tab::new(&tab, &panes).is_some_and(|tab| window.turn(from, tab));
            shown = self.windows.iter_mut().position(turn);
        }
        let used = self.windows.iter().position(|window| Some(window.id()) == self.used);
        let index = shown.or(used).or_else(|| self.windows.len().checked_sub(1));
        if let Some(found) = found {
            self.forget_closed(found);
        }
        if shown.is_none() {
            match (index.map(|index| &mut self.windows[index]), Tab::new(&tab, &panes)) {
                (Some(window), Some(tab)) => window.add(tab, window.next()),
                _ => self.open(events, SavedWindow { tabs: vec![tab], ..SavedWindow::default() }, &panes)?,
            }
        }
        let window = index.map_or_else(|| self.windows.last(), |index| self.windows.get(index));
        // Whoever types in a panel would go on in the shell of another window.
        let window = window.filter(|_| !self.windows.iter().any(TerminalWindow::is_choosing));
        self.rising = window.filter(|window| !window.raise()).map(TerminalWindow::id);
        Ok(())
    }

    /// It has a tab again, or is about to.
    fn forget_closed(&mut self, pane: &Pane) {
        for Closed { window, .. } in &mut self.saved.closed {
            window.tabs.retain(|tab| !tab.is_of(pane));
        }
        for window in &mut self.saved.windows {
            window.tabs.retain(|tab| !tab.is_of(pane));
        }
        self.saved.closed.retain(|closed| !closed.window.tabs.is_empty());
        self.saved.windows.retain(|window| !window.tabs.is_empty());
    }

    /// Has the windows follow the list. When a session ends, its tab goes back to another. One that never showed
    /// another closes, as whoever opened it for a moment expects, unless it's the only one.
    fn follow_list(&mut self, panes: &[Pane], asked: bool) {
        let mut taken = self.taken(panes);
        let is_only = self.tabs().count() == 1;
        // Another app may show what has no tab here.
        let is_alone = self.keeper.is_some();
        let list = &self.list;
        let mut back = |tab: &Tab| {
            let goes = is_alone && (is_only || tab.before.is_some());
            let awake = |pane| list.is_awake(pane);
            // A tab goes on in its own machine, or back to where it came from.
            let machine = far::machine_of_session(&tab.session);
            let is_near = |pane: &&Pane| {
                machine_of(pane.number) == machine
                    || tab.before.as_ref().is_some_and(|spot| spot.session == pane.session)
            };
            let near: Vec<_> = panes.iter().filter(is_near).cloned().collect();
            let next = goes.then(|| back::after_end(&near, tab.before.as_ref(), &taken, awake)).flatten()?;
            taken.insert(next.session.clone());
            Some(SavedTab::from(next))
        };
        self.windows.iter_mut().for_each(|window| window.sync(panes, asked, &mut back));
    }

    /// Goes to where somebody was before this window, which went to sleep. With nothing awake it stays there.
    fn leave(&mut self, events: &ActiveEventLoop, slept: u32) -> Outcome<()> {
        let mut panes = self.list.read()?;
        let Some(slept) = panes.iter().find(|pane| pane.number == slept).cloned() else { return Ok(()) };
        panes.retain(|pane| machine_of(pane.number) == machine_of(slept.number));
        if self.keeper.is_none() {
            panes.retain(|pane| pane.session == slept.session); // another app may show the others
        }
        let next = back::after_sleep(&panes, &slept, &self.taken(&panes), |pane| self.list.is_awake(pane));
        next.map_or(Ok(()), |next| self.show(events, next, Some(slept.number)))
    }

    /// Goes to the session that the tab with this pane showed before, if there's one.
    fn go_back(&mut self, events: &ActiveEventLoop, from: u32) -> Outcome<()> {
        let panes = self.list.read()?;
        let tab = self.tabs().find(|tab| tab.has(from));
        let awake = |pane| self.list.is_awake(pane);
        let next =
            tab.and_then(|tab| back::before(&panes, &tab.session, tab.before.as_ref(), &self.taken(&panes), awake));
        next.map_or(Ok(()), |next| self.show(events, next, Some(from)))
    }

    /// Goes from a session to the terminal that this tab was before it, or to a new one in the same folder if it never
    /// was one, or if that ended or has a tab of its own by now. One that is a terminal already stays.
    fn leave_session(&mut self, events: &ActiveEventLoop, from: u32) -> Outcome<()> {
        let panes = self.list.read()?;
        let found = self.windows.iter().find_map(|window| Some((window, window.tabs().find(|tab| tab.has(from))?)));
        let is_away = |tab: &Tab| machine_of(from).is_some() || !tab.through.is_empty();
        let Some((window, tab)) = found.filter(|(_, tab)| is_away(tab) || !tab.is_plain()) else { return Ok(()) };
        let taken = self.taken(&panes);
        let find = |number: u32| panes.iter().find(|pane| pane.number == number && !taken.contains(&pane.session));
        // Back by the way that it came, first.
        let shell = tab.through.iter().rev().copied().find_map(find).or_else(|| find(tab.shell?));
        let shell = match shell {
            Some(pane) => pane.number,
            None => begin(self.list.here(), window.spawn_request(), Named::Automatically)?.number,
        };
        self.show(events, shell, Some(from))
    }

    /// Takes the list as it is now.
    fn refresh(&mut self, asked: bool) -> Outcome<()> {
        let panes = self.read_list()?;
        self.follow_agents(&panes);
        self.follow_list(&panes, asked);
        Ok(())
    }

    /// Hears what the program in each window that is awake does, with a tab or without one.
    fn follow_agents(&mut self, panes: &[Pane]) {
        for (pane, details) in self.list.details() {
            let was_there = || panes.iter().any(|one| one.number == pane && one.visited > 0);
            if details.is_some() {
                self.calls.meet(pane, was_there(), Instant::now());
            }
            self.hear_agent(pane, details.map(Heard::Does));
        }
        for (pane, word) in self.list.take_words() {
            self.hear_agent(pane, Some(Heard::Word(word)));
        }
        for &Pane { number, visited, .. } in panes.iter().filter(|pane| machine_of(pane.number).is_none()) {
            if self.followed.contains(&number) {
                continue;
            }
            let proxy = self.proxy.clone();
            // It fails when the app is leaving, and nobody is left to call.
            let tell = move |heard| drop(proxy.send_event(AppEvent::Agent(number, heard)));
            match calls::follow(self.list.here(), number, tell) {
                Ok(true) => {
                    self.followed.insert(number);
                    self.calls.meet(number, visited > 0, Instant::now());
                }
                Ok(false) => {}
                Err(error) => eprintln!("nobody will be called for %{number}: {error}"),
            }
        }
    }

    fn hear_agent(&mut self, pane: u32, heard: Option<Heard>) {
        match heard {
            Some(heard) => self.calls.hear(pane, heard, Instant::now()),
            None => self.calls.forget(pane),
        }
    }

    /// Takes what its user did in the windows: what they gave to an agent, and what they had in front of them.
    fn note_hands(&mut self) {
        for window in &mut self.windows {
            for pane in window.take_left() {
                self.calls.see(pane, Instant::now());
                self.board.see(pane, Instant::now());
            }
            for pane in window.take_given() {
                self.calls.give(pane, Instant::now());
            }
        }
    }

    /// Calls its user for the agents that ended or need them, where nobody looks, and marks those.
    fn look_after_agents(&mut self) {
        self.note_hands();
        let now = Instant::now();
        let eyes: HashMap<_, _> = self.windows.iter().filter_map(TerminalWindow::eyes).collect();
        for (pane, touched) in &eyes {
            self.board.see(*pane, *touched);
        }
        let said: Vec<_> = self.windows.iter_mut().flat_map(TerminalWindow::take_notices).collect();
        let calls = self.calls.look(&eyes, now);
        let calls: Vec<_> = calls.into_iter().filter_map(|(pane, what)| self.call(pane, &what)).collect();
        for notice in said.into_iter().chain(calls) {
            self.board.add(notice, now);
            self.show_notice(now);
        }
        self.show_notice(now); // one that waited
        let signs = self.calls.signs();
        self.windows.iter_mut().for_each(|window| window.show_signs(&signs));
    }

    /// Shows what there is to show, if the screen is its user's alone.
    fn show_notice(&mut self, now: Instant) {
        let Some((notice, loud)) = self.board.take(Room::now, now) else { return };
        notice::show(&notice, loud);
        if notice.calls {
            self.windows.first().into_iter().for_each(TerminalWindow::jump);
        }
    }

    /// What to tell its user of an agent there. The window may have no tab, and then nothing here knows what it's called.
    fn call(&self, pane: u32, what: &str) -> Option<Notice> {
        let panes = self.list.read().unwrap_or_default();
        let pane = panes.iter().find(|one| one.number == pane)?;
        let mut view = View::new(pane.clone());
        let known = self.list.known(pane.number);
        let status = known.as_ref().and_then(|known| known.status.clone());
        if let Some(status) = status.or_else(|| self.list.status_within(pane.number, MOMENT)) {
            view.note(status);
        }
        let named = || format!("{}:{} · {}", far::name(&pane.session), index(&panes, pane), view.label());
        let place = if is_plain(&panes, &pane.session) { view.place() } else { named() };
        let place = known.map_or_else(|| place.clone(), |known| format!("{place} · {}", known.host));
        let subtitle = view.own_title().unwrap_or_default().into();
        Some(Notice { pane: pane.number, title: place, subtitle, body: one_line(what), calls: true })
    }

    /// Writes down how the windows are, if that changed, and lets go of what no tab has any more. The other shells
    /// don't depend on it.
    fn save(&mut self) {
        let mut stale = mem::take(&mut self.stale);
        for window in &mut self.windows {
            stale |= mem::take(&mut window.stale);
        }
        if stale {
            self.uncover();
            self.tell_tabs();
            let tabs = self.windows.iter().flat_map(TerminalWindow::tabs);
            self.leftovers.follow(&self.list, tabs);
            self.leave_ways();
            // After that, which may have something for them to do.
            let waiting = self.waiting.values().filter_map(|wait| wait.machine);
            self.list.keep(&self.had().filter_map(machine_of).chain(waiting).collect());
        }
        let Some(keeper) = self.keeper.as_mut().filter(|_| stale) else { return };
        let mut saved = self.saved.clone();
        saved.windows.extend(self.windows.iter().map(TerminalWindow::saved));
        if let Err(error) = keeper.save(&saved) {
            eprintln!("where the tabs are is not written down: {error}");
        }
    }

    /// The windows that the tabs have, in front or not, and those that they can go back to.
    fn had(&self) -> impl Iterator<Item = u32> {
        self.tabs().flat_map(|tab| tab.views.iter().map(|view| view.pane.number).chain(tab.behind()))
    }

    /// Says which windows have a tab, before anything ends. An app that keeps nothing for the next time says nothing: it would
    /// speak for the one that does.
    fn tell_tabs(&self) {
        if self.keeper.is_some() {
            // Those that it found and was not asked to show, too.
            let found = self.saved.windows.iter().flat_map(|window| &window.tabs).flat_map(SavedTab::panes);
            let through = self.tabs().flat_map(|tab| tab.through.iter().copied());
            self.list.tell_tabs(&self.had().chain(found).collect(), &through.collect());
        }
    }

    /// The same, whether or not anything changed.
    fn save_all(&mut self) {
        self.stale = true;
        self.save();
    }

    /// Has the other machines looked for as soon as there may be a way again. A link that's gone may say nothing, and one
    /// that is looked for now and then would come back late.
    fn watch_network(&self) {
        let list = self.list.clone();
        system::when_it_wakes(move || list.look_again());
        let list = self.list.clone();
        let watch = |mut notices: Notices| {
            thread::Builder::new().name("network".into()).spawn(move || {
                while notices.wait().is_ok() {
                    list.look_again();
                }
            })
        };
        if let Err(error) = Notices::of(Notices::NETWORK).and_then(watch) {
            eprintln!("another machine may take a few seconds more to come back: {error}");
        }
    }

    /// Tells the app of each change in the list, whoever makes it.
    fn watch_list(&self) {
        let proxy = self.proxy.clone();
        let watch = |changes: Changes| {
            thread::Builder::new().name("list".into()).spawn(move || {
                while changes.wait().is_ok() {
                    thread::sleep(TOGETHER);
                    if proxy.send_event(AppEvent::Listed).is_err() {
                        break; // the app is leaving
                    }
                }
            })
        };
        if let Err(error) = Changes::of(self.list.here().folder()).and_then(watch) {
            eprintln!("what others do to the windows won't show by itself: {error}");
        }
    }

    /// A door is a comfort: without one, others open windows of their own.
    fn open_door(&self) {
        let proxy = self.proxy.clone();
        // It fails when the app is leaving, and then nobody gets an answer.
        let tell = move |ask, caller| drop(proxy.send_event(AppEvent::Asked(ask, caller)));
        if let Err(error) = door::open(&door(self.list.here()), tell) {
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
            Ask::Visit(words) => {
                let went = self.visit(vec![Hop::from_words(words)], Some(caller));
                return self.settle(events, went);
            }
            Ask::Open(request) => begin(self.list.here(), request, Named::Automatically)
                .and_then(|pane| self.show(events, pane.number, None)),
            Ask::Show(pane) => self.show(events, pane, None),
            Ask::Go { pane, from } => self.show(events, pane, Some(from)),
            Ask::Door => Ok(()),
            Ask::Has(pane) if self.tabs().any(|tab| tab.has(pane)) => Ok(()),
            Ask::Has(_) => Err("no tab here has it".into()),
        };
        caller.answer(&done); // it's for them to say what went wrong
        self.settle(events, Ok(()));
    }

    /// Brings back the last tabs that were closed, each where it was. Those that sleep by now come back too, and one
    /// that ended because nobody had named it begins again in its folder.
    fn undo_close(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        self.leftovers.hurry(); // or one could be on its way out
        while let Some(closed) = self.saved.closed.pop() {
            if self.has_to_wait(&closed) || self.reopen(events, closed)? {
                return Ok(());
            }
        }
        // One that this app found and was not asked to show.
        let Some(window) = self.saved.windows.pop() else { return Ok(()) };
        self.open(events, window, &self.list.read()?)
    }

    /// Brings these back. False if there's nothing left of them.
    fn reopen(&mut self, events: &ActiveEventLoop, mut closed: Closed) -> Outcome<bool> {
        let machines = closed.window.tabs.iter().filter_map(|tab| machine_of(tab.pane));
        machines.for_each(|machine| self.list.expect(machine, true));
        let mut panes = self.list.read()?;
        let taken = self.sessions();
        // It may have another name by now, or another window in front.
        for index in 0..closed.window.tabs.len() {
            let tab = &mut closed.window.tabs[index];
            let ended = tab.pane;
            let pane = match (tab.find(&panes), tab.folder.clone()) {
                (Some(pane), _) => Some(pane.clone()),
                (None, Some(folder)) if machine_of(ended).is_some() => {
                    return self.begin_there_again(closed, ended, &folder).map(|()| true);
                }
                (None, Some(folder)) => Some(self.begin_again(ended, &folder)?),
                (None, None) => None,
            };
            *tab = pane.as_ref().map_or_default(|pane| SavedTab {
                before: tab.before.take(),
                shell: tab.shell,
                ..pane.into()
            });
            panes.extend(pane.filter(|_| panes.iter().all(|pane| pane.number != tab.pane)));
        }
        let Closed { window, left } = closed;
        let tabs = window.tabs.iter().filter(|tab| !taken.contains(&tab.session));
        let tabs: Vec<_> = tabs.filter_map(|tab| Tab::new(tab, &panes)).collect();
        if tabs.is_empty() {
            return Ok(false);
        }
        let Some(open) = self.windows.iter_mut().find(|open| open.born == window.born) else {
            return self.open(events, window, &panes).map(|()| true);
        };
        // Only one is closed at a time in a window that stays.
        for tab in tabs {
            open.add(tab, open.after(&left));
        }
        Ok(true)
    }

    /// Begins a session in the place of one that ended, whose window was this one, for what was closed at its right too.
    fn begin_again(&mut self, ended: u32, folder: &str) -> Outcome<Pane> {
        let folder = (!folder.is_empty()).then(|| folder.into());
        let pane = begin(self.list.here(), SpawnRequest { folder, ..SpawnRequest::default() }, Named::Automatically)?;
        self.replace_closed(ended, pane.number);
        Ok(pane)
    }

    fn replace_closed(&mut self, ended: u32, pane: u32) {
        for closed in &mut self.saved.closed {
            closed.left.iter_mut().filter(|left| **left == ended).for_each(|left| *left = pane);
        }
    }

    fn keep_closed(&mut self, closed: Closed) {
        self.saved.closed.push(closed);
        self.stale = true;
    }

    /// Opens what there is, or lets a newer build do it.
    fn wake(&mut self, events: &ActiveEventLoop) {
        if self.build.is_old() {
            self.save_all();
            self.keeper = None; // the new one wants it, and may be faster than this one leaves
            match give_way(&self.build, self.list.here()) {
                Ok(()) => return events.exit(),
                Err(error) => report(&*error), // and this one opens them
            }
            self.open_door();
        } else {
            self.save_all();
        }
        let opened = self.remember().and_then(|()| self.open_all(events));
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

    fn drop_empty(&mut self) {
        let before = self.windows.len();
        self.windows.retain(|window| !window.is_empty());
        self.stale |= self.windows.len() != before;
    }

    /// Lets go of the windows with no tabs. When none is left it rests, or leaves if something went
    /// wrong, and otherwise says what did while the others go on.
    fn settle(&mut self, events: &ActiveEventLoop, result: Outcome<()>) {
        if let Some(last) = self.windows.last() {
            self.options.font_size = Some(last.font_size()); // for the one after it
        }
        self.drop_empty();
        match result {
            Err(error) if !self.windows.is_empty() => report(&*error),
            Ok(()) if !self.windows.is_empty() || !self.waiting.is_empty() => {}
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
            system::begin(events);
            if !system::ask_first(before_quitting) {
                eprintln!("quitting will leave the shells running");
            }
            let proxy = self.proxy.clone();
            // It fails once the app is leaving, and then there's nobody to open anything.
            if !system::when_opened_again(move || drop(proxy.send_event(AppEvent::Opened))) {
                self.stays = false; // or nothing would bring a window
            }
            let proxy = self.proxy.clone();
            system::watch_keys(move |letter, shift| {
                without_window(letter, shift).is_some_and(|key| proxy.send_event(AppEvent::Pressed(key)).is_ok())
            });
            let proxy = self.proxy.clone();
            system::when_clicked(move |session| drop(proxy.send_event(AppEvent::Called(session))));
            self.open_door();
            self.watch_list();
            self.watch_network();
            let opened = self.begin(events).and_then(|()| self.refresh(false));
            self.settle(events, opened);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Link(link, News::Asks { token, ssh }) => {
                let from = self.tabs().flat_map(|tab| &tab.views).find(|view| view.hears(link));
                let from = from.map(|view| view.pane.number);
                let went = from.map_or(Ok(()), |from| self.come(events, from, token, ssh.as_deref()));
                self.settle(events, went);
            }
            AppEvent::Link(link, news) => {
                let over = matches!(news, News::Over(_));
                let view = self.tabs().flat_map(|tab| &tab.views).find(|view| view.hears(link));
                let pane = view.map(|view| view.pane.number);
                let mut news = self.calls.take(pane, news, Instant::now());
                for window in &mut self.windows {
                    let Some(said) = news.take() else { break };
                    news = window.hear(link, said);
                }
                // One that was closed is over too, and nobody has to know.
                if over && news.is_none() {
                    let followed = self.refresh(false);
                    self.settle(events, followed);
                }
            }
            AppEvent::Far(told) => self.hear_far(events, told),
            AppEvent::Agent(pane, Some(heard)) => self.hear_agent(pane, Some(heard)),
            AppEvent::Agent(pane, None) => {
                self.followed.remove(&pane);
                self.hear_agent(pane, None);
                let followed = self.refresh(false); // it may have another server by now
                self.settle(events, followed);
            }
            AppEvent::Listed => {
                let followed = self.refresh(false);
                self.settle(events, followed);
            }
            // With a window, macOS brings it to the front.
            AppEvent::Opened if self.windows.is_empty() => self.wake(events),
            AppEvent::Opened => {}
            AppEvent::Pressed(shortcut) => self.obey(events, &shortcut),
            AppEvent::Asked(ask, caller) => self.hear(events, ask, caller),
            // macOS brings the app to the front by itself, but not the right window.
            AppEvent::Called(pane) => {
                self.windows.iter_mut().for_each(TerminalWindow::leave_panel);
                let used = self.windows.iter().find(|window| Some(window.id()) == self.used);
                let from = used.or_else(|| self.windows.last()).map(|window| window.view().pane.number);
                // It may have ended meanwhile, and then there's nothing to show or to say.
                let _ = pane.parse().map(|pane| self.show(events, pane, from.map(|from| self.tab_for(pane, from))));
                self.settle(events, Ok(()));
            }
            AppEvent::Dropped(id, pieces) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                    window.take_dropped(pieces);
                }
            }
            // None has it if nobody waits for it any more.
            AppEvent::Sent(id, how) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.waits_for(id)) {
                    window.take_sent(id, how);
                }
            }
            AppEvent::Sure { pane, process, fate } if machine_of(pane).is_some() => {
                let is_same = self.shell_there(pane) == process;
                let ended = if is_same { self.end_there_now(pane, fate) } else { Ok(()) };
                self.settle(events, ended);
            }
            AppEvent::Sure { pane, process, fate } => {
                let ended = end_same(self.list.here(), pane, process, fate);
                let left = ended.and_then(|ended| {
                    self.refresh(true)?;
                    let sleeps = ended && fate == Fate::Sleep && !self.list.is_awake(pane);
                    if sleeps { self.leave(events, pane) } else { Ok(()) }
                });
                self.settle(events, left);
            }
            AppEvent::Folders(id, found) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                    window.take_folders(found);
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
            self.windows.iter_mut().for_each(TerminalWindow::note_visit);
            self.windows.iter_mut().for_each(TerminalWindow::settle);
            self.windows.iter_mut().for_each(TerminalWindow::follow_sendings);
            self.windows.iter_mut().for_each(TerminalWindow::catch_up_panel);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.save();
        self.look_after_agents();
        let windows = self.windows.iter().filter_map(TerminalWindow::next_wake);
        let next: Option<Instant> = windows.chain(self.calls.due()).chain(self.board.due(Instant::now())).min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    /// Command Q, a shutdown, and the last window if it goes with it.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.save_all();
        self.leftovers.wait();
        end_leftovers(self.list.here(), &self.leftovers.panes());
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        if matches!(event, WindowEvent::Focused(true)) {
            self.used = Some(id);
        }
        if self.rising == Some(id) && window.raise() {
            self.rising = None;
        }
        let wish = window.handle(event);
        self.note_hands();
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        match wish {
            Some(Wish::Close) => {
                let closed = window.close();
                self.keep_closed(closed);
                self.settle(events, Ok(()));
            }
            Some(Wish::CloseAll) => {
                let closed = window.close_all();
                self.keep_closed(closed);
                self.settle(events, Ok(()));
            }
            Some(Wish::OpenWindow) if Self::elsewhere(window).is_some() => {
                let pane = window.view().pane.number;
                let begun = self.begin_there(pane, true, Then::Show { from: Some(pane) });
                self.settle(events, begun);
            }
            Some(Wish::OpenWindow) => {
                let opened = window.open_window();
                self.settle(events, opened);
            }
            Some(wish @ (Wish::Sleep | Wish::End)) if Self::elsewhere(window).is_some() => {
                let pane = window.view().pane.number;
                let ended = self.end_there(pane, if wish == Wish::End { Fate::End } else { Fate::Sleep });
                self.settle(events, ended);
            }
            Some(Wish::Sleep) => {
                let (pane, slept) = (window.view().pane.number, window.end_window(Fate::Sleep));
                let left = slept.and_then(|sleeps| if sleeps { self.leave(events, pane) } else { Ok(()) });
                self.settle(events, left);
            }
            Some(Wish::GoBack) => {
                let pane = window.view().pane.number;
                let went = self.go_back(events, pane);
                self.settle(events, went);
            }
            Some(Wish::Leave) => {
                let pane = window.view().pane.number;
                let left = self.leave_session(events, pane);
                self.settle(events, left);
            }
            Some(Wish::Go { pane, new_tab }) => {
                let from = window.view().pane.number;
                let from = (!new_tab).then(|| self.tab_for(pane, from));
                let went = self.show(events, pane, from);
                self.settle(events, went);
            }
            Some(Wish::Begin { folder, new_tab }) => {
                let from = window.view().pane.number;
                let from = (!new_tab).then(|| self.tab_for(HERE, from));
                let request = SpawnRequest { folder: Some(folder), ..SpawnRequest::default() };
                let begun = begin(self.list.here(), request, Named::ByItsUser);
                let went = begun.and_then(|pane| self.show(events, pane.number, from));
                self.settle(events, went);
            }
            Some(Wish::End) => {
                let ended = window.end_window(Fate::End).and_then(|_| self.refresh(true));
                self.settle(events, ended);
            }
            Some(Wish::OpenTab) => {
                let opened = if let Some(pane) = Self::elsewhere(window) {
                    self.begin_there(pane, false, Then::Show { from: None })
                } else {
                    let begun = begin(self.list.here(), window.spawn_request(), Named::Automatically);
                    begun.and_then(|pane| self.show(events, pane.number, None))
                };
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
fn give_way(build: &Build, list: &List) -> Outcome<()> {
    // The new one would ask for the door, and wait for this one, which waits for it to open.
    let _ = fs::remove_file(door(list)); // it may be another's, and gone
    build.open_new()
}

/// Not on a screen that's gone, nor under the edge of one: its middle can be seen.
fn is_visible(events: &ActiveEventLoop, area: &Area) -> bool {
    events.available_monitors().any(|monitor| area.has_middle_in(monitor.position(), monitor.size()))
}
