//! The windows, all in one process: a Mac gives each process an icon in the Dock.

mod calls;
mod come;
mod going;
mod late;
mod leaving;
mod machines;
mod offer;
mod short;

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs, mem,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use come::Word;
use late::{Arrival, Asked, Spot};
use machines::{Then, Wait};
use offer::Offer;
use rustix::process::{Pid, getppid};
use short::{is_short, tell_damaged};
use sofya_cli::Hop;
use sofya_kernel::{Changes, Notices};
use sofya_panes::{Damage, List, Pane};
use winit::{
    application::ApplicationHandler,
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    window::WindowId,
};

use crate::{
    Outcome, back,
    build::Build,
    calls::Calls,
    door::{self, Ask, Caller, door},
    far::{self, machine_of},
    keys::{Shortcut, without_window},
    leftover::Leftovers,
    link::News,
    memory,
    notice::Board,
    painter::Gpu,
    quit::{Fate, before_quitting, end_leftovers, end_same, is_quitting},
    report, reserve,
    saved::{Area, Closed, Keeper, Saved, SavedTab, SavedWindow},
    sessions::{Named, SpawnRequest, begin},
    settings,
    shells::Shells,
    system,
    tab::{AppEvent, Tab},
    window::TerminalWindow,
};

/// After the list changed, for what else is about to: many windows may end at once, and a server makes its
/// socket a moment before it answers there.
const TOGETHER: Duration = Duration::from_millis(20);

/// Between two looks at the list, while nothing tells when it changes.
const PAUSE: Duration = Duration::from_secs(1);

/// For so long after a closed tab couldn't come back, those that were closed before it go first.
const REST: Duration = Duration::from_secs(10);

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
    /// The same, called this, in the folder of the window that shows and on its machine.
    BeginAs(String),
    /// The next window whose agent needs its user, or answered.
    NextCall,
    /// To read the settings again.
    Reload,
    Quit,
}

/// Whether to go on with no window, as apps do on a Mac. What someone started by hand, in a
/// terminal that waits for it, ends with its last window instead. Shells notice neither.
pub fn stays() -> bool {
    getppid().is_some_and(Pid::is_init)
}

/// Runs the app until it's told to quit, or the last window is closed.
pub fn run(options: Options, list: List) -> Outcome<()> {
    let events = system::event_loop()?;
    let proxy = events.create_proxy();
    // It fails when the app is leaving, and nobody is left to tell.
    let list = Shells::new(list, move |told| drop(proxy.send_event(AppEvent::Far(told))))?;
    let mut app = App {
        options,
        keeper: None,
        list,
        waiting: HashMap::new(),
        offered: vec![],
        stays: stays(),
        build: Build::this()?,
        proxy: events.create_proxy(),
        gpu: None,
        windows: vec![],
        last: None,
        used: None,
        rising: None,
        saved: Saved::default(),
        missed: vec![],
        leftovers: Leftovers::default(),
        stale: false,
        error: None,
        damaged: HashMap::new(),
        again: None,
        is_short: false,
        unsaved: false,
        calls: Calls::default(),
        board: Board::default(),
        followed: HashSet::new(),
        asks: false,
    };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct App {
    options: Options,
    list: Shells,
    /// What other machines are about to answer, by the number that comes with it.
    waiting: HashMap<u64, Wait>,
    /// What the user was asked about a machine that has no Sofya.
    offered: Vec<Offer>,
    /// None while another app writes down how its windows are, or when this one gave way to a new build.
    keeper: Option<Keeper>,
    stays: bool,
    build: Build,
    proxy: EventLoopProxy<AppEvent>,
    /// All the windows draw with the same one. The first of them finds it, and the last one takes
    /// it along: it's half of the memory.
    gpu: Option<Gpu>,
    windows: Vec<TerminalWindow>,
    /// How the last one of them was, also when nothing of it can come back.
    last: Option<SavedWindow>,
    /// The window that had the keyboard last.
    used: Option<WindowId>,
    /// The one that comes out of the Dock, to be in front once it's there.
    rising: Option<WindowId>,
    /// The windows that were there the last time and don't show, and what was closed.
    saved: Saved,
    /// Which of the closed ones couldn't come back, and when.
    missed: Vec<(Closed, Instant)>,
    /// What the tabs had, and what of it ends now.
    leftovers: Leftovers,
    /// What's written down isn't how things are.
    stale: bool,
    /// Why the last window closed, when it wasn't the user's wish.
    error: Option<Box<dyn std::error::Error>>,
    /// The panes that can't be read, and that the user was told of.
    damaged: HashMap<u32, Damage>,
    /// When to look again at what couldn't be opened, or to write down what couldn't be.
    again: Option<Instant>,
    /// The last look at the list wasn't all of it, and its user was told.
    is_short: bool,
    /// How things are couldn't be written down.
    unsaved: bool,
    /// What agents do for the user, in any window.
    calls: Calls,
    board: Board,
    /// The panes of this machine that tell of it.
    followed: HashSet<u32>,
    /// Whether to quit is being asked.
    asks: bool,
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
        // As in the one where its user is.
        let used = self.windows.iter().find(|window| Some(window.id()) == self.used).or_else(|| self.windows.last());
        if saved.born == 0 {
            // Its panel lists what that one's did, and its title bar shows if that one's did.
            let like = used.map(TerminalWindow::saved).or_else(|| self.last.clone());
            let like =
                like.or_else(|| self.saved.closed.last().map(|closed| closed.window.clone())).unwrap_or_default();
            (saved.unfolded, saved.other_bar) = (like.unfolded, like.other_bar);
        }
        let font_size = used.map_or_else(|| self.options.font_size(), TerminalWindow::font_size);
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
        let now = damaged.iter().filter_map(|pane| Some((pane.number, pane.damage.clone()?))).collect();
        let before = mem::replace(&mut self.damaged, now);
        let news: Vec<_> = damaged.iter().filter(|pane| before.get(&pane.number) != pane.damage.as_ref()).collect();
        if !news.is_empty() {
            report(&*Box::<dyn std::error::Error>::from(tell_damaged(self.list.here(), &news)));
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
        let keeper = if self.keeper.is_none() { Keeper::take(self.list.here())? } else { self.keeper.take() };
        if keeper.is_some() {
            let mut panes = self.list.read()?;
            // The last app had these out of sight, and they're for `sweep`.
            for pane in &mut panes {
                pane.covered |= pane.way;
            }
            // What goes on elsewhere goes on without a tab too.
            let awake = |pane| machine_of(pane).is_none() && self.list.is_awake(pane);
            let mut found = Saved::read(self.list.here())?;
            if found.is_none() {
                Saved::set_aside(self.list.here());
            }
            self.keeper = keeper; // from now on: without what was read it would write that there was nothing
            if let Some(found) = &mut found {
                let coming = self.coming_back(); // this app wrote those down too, and has them
                found.closed.retain(|closed| !coming.contains(&closed));
            }
            self.saved = Saved::begin(found, &panes, awake);
            // What this app said that it has, the last time, may be more than it has now, and that would keep them.
            self.tell_tabs();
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
            return self.visit(vec![hop], None, Some(self.asked()));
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
        if let Some(pane) = beside.and_then(Self::elsewhere) {
            return self.begin_there(pane, false, Then::Open { beside: id, from: pane });
        }
        let request = beside.map_or_default(TerminalWindow::spawn_request);
        self.open_new(events, self.area_beside(id), request)
    }

    /// Where a new window goes that somebody asked for in this one.
    fn area_beside(&self, id: Option<WindowId>) -> Option<Area> {
        let areas: Vec<_> = self.windows.iter().filter_map(TerminalWindow::own_area).collect();
        self.windows.iter().find(|window| Some(window.id()) == id)?.area_beside(&areas)
    }

    /// Shows a pane where its session has a tab. If it has none, the tab with the pane `from` shows it, or a new one
    /// of the window used last.
    fn show(&mut self, events: &ActiveEventLoop, pane: u32, from: Option<u32>) -> Outcome<()> {
        let index = self.show_here(events, pane, from)?;
        let window = index.map_or_else(|| self.windows.last(), |index| self.windows.get(index));
        // Whoever types in a panel would go on in the shell of another window.
        let window = window.filter(|_| !self.windows.iter().any(TerminalWindow::is_choosing));
        self.rising = window.filter(|window| !window.raise()).map(TerminalWindow::id);
        Ok(())
    }

    /// The same, and brings nothing to the front of other apps. Returns which window has it, or None if it's a new one.
    fn show_here(&mut self, events: &ActiveEventLoop, pane: u32, from: Option<u32>) -> Outcome<Option<usize>> {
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
        let index = shown.or_else(|| self.used_index());
        if let Some(found) = found {
            self.forget_closed(found);
        }
        if shown.is_none() {
            match (index.map(|index| &mut self.windows[index]), Tab::new(&tab, &panes)) {
                (Some(window), Some(tab)) => window.add(tab, window.next()),
                _ => self.open(events, SavedWindow { tabs: vec![tab], ..SavedWindow::default() }, &panes)?,
            }
        }
        Ok(index)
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
    /// another, or whose user left that one, closes, as whoever opened it for a moment expects, unless it's the only one.
    fn follow_list(&mut self, panes: &[Pane], asked: bool) {
        let mut taken = self.taken(panes);
        let is_only = self.tabs().count() == 1;
        // Another app may show what has no tab here.
        let is_alone = self.keeper.is_some();
        let list = &self.list;
        let mut back = |tab: &Tab| {
            let before = tab.before.as_ref().filter(|spot| !spot.left);
            let goes = is_alone && (is_only || before.is_some());
            let awake = |pane| list.is_free(pane);
            // A tab goes on in its own machine, or back to where it came from.
            let machine = far::machine_of_session(&tab.session);
            let is_near = |pane: &&Pane| {
                machine_of(pane.number) == machine || before.is_some_and(|spot| spot.session == pane.session)
            };
            let left = tab.before.as_ref().filter(|spot| spot.left).and_then(|spot| spot.find(panes));
            let is_near = |pane: &&Pane| is_near(pane) && left.is_none_or(|left| left.session != pane.session);
            let near: Vec<_> = panes.iter().filter(is_near).cloned().collect();
            let next = goes.then(|| back::after_end(&near, before, &taken, awake)).flatten()?;
            taken.insert(next.session.clone());
            Some(SavedTab::from(next))
        };
        self.windows.iter_mut().for_each(|window| window.sync(panes, asked, &mut back));
    }

    /// Whether what ends or sleeps may lead there by itself: it's awake, and shows here or nowhere.
    fn may_lead_to(&self, pane: u32) -> bool {
        self.tabs().any(|tab| tab.is_here(pane)) && self.list.is_awake(pane) || self.list.is_free(pane)
    }

    /// Goes to where somebody was before this window, which went to sleep. With nothing awake it stays there.
    fn leave(&mut self, events: &ActiveEventLoop, slept: u32) -> Outcome<()> {
        let mut panes = self.list.read()?;
        let Some(slept) = panes.iter().find(|pane| pane.number == slept).cloned() else { return Ok(()) };
        if self.keeper.is_none() {
            panes.retain(|pane| pane.session == slept.session); // another app may show the others
        }
        let next = back::after_sleep(&panes, &slept, |pane| self.may_lead_to(pane));
        next.map_or(Ok(()), |next| self.show(events, next, Some(self.tab_for(next, slept.number))))
    }

    /// Goes to the session where somebody was before the one of this pane: to its tab, if it has one. With none awake, it says so.
    fn go_back(&mut self, events: &ActiveEventLoop, from: u32) -> Outcome<()> {
        let panes = self.list.read()?;
        let Some(here) = panes.iter().find(|pane| pane.number == from) else { return Ok(()) };
        // Another machine takes a moment to say that a window there woke, and whoever was in it here knows.
        let views = self.tabs().flat_map(|tab| &tab.views).filter(|view| view.is_awake());
        let shown: HashSet<_> = views.map(|view| view.pane.number).collect();
        let next = back::before(&panes, &here.session, |pane| shown.contains(&pane) || self.list.is_awake(pane));
        let Some(next) = next else {
            if let Some(window) = self.windows.iter_mut().find(|window| window.view().pane.number == from) {
                window.remark(back::NO_SESSION.into());
            }
            return Ok(());
        };
        self.show(events, next, Some(self.tab_for(next, from)))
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
        self.show(events, shell, Some(from))?;
        self.windows.iter_mut().for_each(|window| window.note_left(shell));
        Ok(())
    }

    /// Whoever was in a window that ended goes to where they were before it, if a tab beside it has that.
    fn move_on(&mut self, panes: &[Pane]) {
        let used = self.used_index().map(|index| &mut self.windows[index]);
        let Some(window) = used.filter(|window| !window.is_empty()) else { return };
        let ended = window.view().pane.number;
        if panes.iter().any(|pane| pane.number == ended) || !self.list.is_gone(ended) {
            return;
        }
        let is_beside = |pane: &Pane| window.tabs().any(|tab| tab.has(pane.number));
        if let Some(next) = back::last_awake(panes, is_beside, |pane| self.list.is_free(pane)) {
            window.go_to(next.number);
        }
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
        if !stale {
            return;
        }
        let mut saved = self.saved.clone();
        // Until they're back they are closed, for whoever quits meanwhile.
        saved.closed.extend(self.coming_back().into_iter().cloned());
        saved.windows.extend(self.windows.iter().map(TerminalWindow::saved));
        if let Some(Err(error)) = self.keeper.as_mut().map(|keeper| keeper.save(&saved)) {
            eprintln!("where the tabs are is not written down: {error}");
            self.unsaved = true;
            self.again.get_or_insert_with(|| Instant::now() + PAUSE);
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
            // Those that it found and was not asked to show, too, and those on their way back.
            let found = self.saved.windows.iter().flat_map(|window| &window.tabs).flat_map(SavedTab::panes);
            let coming =
                self.coming_back().into_iter().flat_map(|closed| &closed.window.tabs).flat_map(SavedTab::panes);
            let through = self.tabs().flat_map(|tab| tab.through.iter().copied());
            self.list.tell_tabs(&self.had().chain(found).chain(coming).collect(), &through.collect());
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
        let folder = self.list.here().folder().to_owned();
        let mut changes = Changes::of(&folder);
        let watch = move || {
            loop {
                if changes.as_ref().is_ok_and(|changes| changes.wait().is_ok()) {
                    thread::sleep(TOGETHER);
                } else {
                    // The machine may have nothing left for this. Meanwhile it looks now and then.
                    thread::sleep(PAUSE);
                    changes = Changes::of(&folder);
                }
                if proxy.send_event(AppEvent::Listed).is_err() {
                    break; // the app is leaving
                }
            }
        };
        if let Err(error) = thread::Builder::new().name("list".into()).spawn(watch) {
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
                let waits = self.arrival_from(None) != Arrival::Aside;
                let went = self.visit(vec![Hop::from_words(words)], Some(caller), waits.then(|| self.asked()));
                return self.settle(events, went);
            }
            Ask::Open(mut request) => {
                system::note_start(&mut request.environment);
                let from = request.pane();
                let arrival = self.arrival_from(from);
                begin(self.list.here(), request, Named::Automatically)
                    .and_then(|pane| self.bring(events, pane.number, Spot { from, new_tab: true }, arrival))
            }
            Ask::Show(pane) => self.bring(events, pane, Spot::default(), self.arrival_from(None)),
            Ask::Go { pane, from } => {
                let arrival = self.arrival_from(Some(from));
                self.bring(events, pane, Spot { from: Some(from), new_tab: false }, arrival)
            }
            Ask::Door => Ok(()),
            Ask::Has(pane) if self.tabs().any(|tab| tab.is_here(pane)) => Ok(()),
            Ask::Has(_) => Err("no tab here has it, or another window shows it now".into()),
        };
        caller.answer(&done); // it's for them to say what went wrong
        self.settle(events, Ok(()));
    }

    /// Brings back the last tabs that were closed, each where it was. Those that sleep by now come back too, and one
    /// that ended because nobody had named it begins again in its folder.
    fn undo_close(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        self.leftovers.hurry(); // or one could be on its way out
        let asked = self.asked();
        while let Some(closed) = self.take_closed() {
            if self.has_to_wait(&closed, asked) || self.reopen(events, closed, asked)? {
                return Ok(());
            }
        }
        // One that this app found and was not asked to show.
        let Some(window) = self.saved.windows.pop() else { return Ok(()) };
        self.open(events, window, &self.list.read()?)
    }

    /// The last that was closed, but for those that couldn't come back just now, if there's another: while a machine is away
    /// nobody would get to what was closed before a tab of it.
    fn take_closed(&mut self) -> Option<Closed> {
        self.missed.retain(|(_, since)| since.elapsed() < REST);
        let closed = &mut self.saved.closed;
        let is_missed = |one: &Closed| self.missed.iter().any(|(missed, _)| missed == one);
        let last = closed.iter().rposition(|one| !is_missed(one)).or_else(|| closed.len().checked_sub(1))?;
        Some(closed.remove(last))
    }

    /// Brings these back. False if there's nothing left of them. If something goes wrong they're there for another try.
    fn reopen(&mut self, events: &ActiveEventLoop, closed: Closed, asked: Asked) -> Outcome<bool> {
        let back = self.bring_back(events, closed.clone(), asked);
        if back.is_err() {
            self.keep_missed(closed);
        }
        back
    }

    /// For another try.
    fn keep_missed(&mut self, closed: Closed) {
        self.missed.push((closed.clone(), Instant::now()));
        self.keep_closed(closed);
    }

    fn bring_back(&mut self, events: &ActiveEventLoop, mut closed: Closed, asked: Asked) -> Outcome<bool> {
        let machines = closed.window.tabs.iter().filter_map(|tab| machine_of(tab.pane));
        machines.for_each(|machine| self.list.expect(machine, true));
        if self.has_to_wait_for_its_end(&closed, asked) {
            return Ok(true);
        }
        let mut panes = self.list.read()?;
        let taken = self.sessions();
        // It may have another name by now, or another window in front.
        for index in 0..closed.window.tabs.len() {
            let tab = &mut closed.window.tabs[index];
            let ended = tab.pane;
            let pane = match (tab.find(&panes), tab.folder.clone()) {
                (Some(pane), _) => Some(pane.clone()),
                (None, Some(folder)) if machine_of(ended).is_some() => {
                    return self.begin_there_again(closed, ended, &folder, asked).map(|()| true);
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
        let is_aside = self.arrival_since(asked) == Arrival::Aside;
        if let Some(open) = self.windows.iter_mut().find(|open| open.born == window.born) {
            // Only one is closed at a time in a window that stays.
            for tab in tabs {
                let place = open.after(&left);
                if is_aside { open.add_aside(tab, place) } else { open.add(tab, place) }
            }
        } else if let Some(used) = self.used_index().filter(|_| is_aside) {
            // Its window would open over the one where they type.
            let used = &mut self.windows[used];
            for (place, tab) in (used.next()..).zip(tabs) {
                used.add_aside(tab, place);
            }
        } else {
            self.open(events, window, &panes)?;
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
        if reopens {
            self.open_if_nothing_comes(events);
        }
        self.settle(events, opened);
    }

    /// For whoever wanted back what was closed and has no window: what this app didn't close, or a new shell. Not while a tab
    /// waits for its machine, or there would be both. Before `settle`, which has no other window to say in what went wrong.
    fn open_if_nothing_comes(&mut self, events: &ActiveEventLoop) {
        if self.stays && self.windows.is_empty() && self.waiting.is_empty() {
            self.wake(events);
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
            // For the one after it.
            self.options.font_size = Some(last.font_size());
            self.last = Some(last.saved());
        }
        self.drop_empty();
        // On a busy machine many events come before `about_to_wait`, and one may close a tab that nobody took note of yet:
        // its shell would stay.
        self.save();
        match result {
            Err(error) if is_short(&*error) && !self.windows.is_empty() => self.tell_short(&*error),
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
            reserve::keep();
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
            let opened = self.begin(events).map(|()| self.refresh(false));
            self.settle(events, opened);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Link(link, News::Asks { token, ssh }) => {
                let from = self.tabs().flat_map(|tab| &tab.views).find(|view| view.hears(link));
                let from = from.map(|view| view.pane.number);
                let went = from.map_or(Ok(()), |from| self.come(events, from, Word::Token(token), ssh.as_deref()));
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
                    self.refresh(false);
                    self.settle(events, Ok(()));
                }
            }
            AppEvent::Far(told) => self.hear_far(events, told),
            AppEvent::Missing(from, missing) => {
                let went = self.come_to_nobody(events, from, missing);
                self.settle(events, went);
            }
            AppEvent::Answered(way, is_yes) => {
                let went = self.hear_answer(&way, is_yes);
                self.settle(events, went);
            }
            AppEvent::Agent(pane, Some(heard)) => self.hear_agent(pane, Some(heard)),
            AppEvent::Agent(pane, None) => {
                self.followed.remove(&pane);
                self.hear_agent(pane, None);
                self.refresh(false); // it may have another server by now
                self.settle(events, Ok(()));
            }
            AppEvent::Listed => {
                self.refresh(false);
                self.settle(events, Ok(()));
            }
            // With a window, macOS brings it to the front.
            AppEvent::Opened if self.windows.is_empty() => self.wake(events),
            AppEvent::Opened => {}
            AppEvent::Pressed(shortcut) => self.obey(events, &shortcut),
            AppEvent::Leaves(yes) => self.leave_if(events, yes),
            AppEvent::Looked(room) => self.show_notice(room),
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
            AppEvent::Fetched(id, place, what, found) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                    window.take_fetched(place, what, found);
                }
            }
            // None has it if nobody waits for it any more.
            AppEvent::Sent(id, how) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.waits_for(id)) {
                    window.take_sent(id, how);
                }
            }
            AppEvent::Unopened(pane, why) => {
                self.windows.iter_mut().for_each(|window| window.complain(pane, &why));
            }
            AppEvent::Sure { pane, process, fate } if machine_of(pane).is_some() => {
                let is_same = self.shell_there(pane) == process;
                let ended = if is_same { self.end_there_now(pane, fate) } else { Ok(()) };
                self.settle(events, ended);
            }
            AppEvent::Sure { pane, process, fate } => {
                let ended = end_same(self.list.here(), pane, process, fate);
                let left = ended.and_then(|ended| {
                    self.refresh(true);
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

    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            if self.look_again() {
                self.settle(events, Ok(()));
            }
            self.windows.iter().for_each(TerminalWindow::blink);
            self.windows.iter_mut().for_each(TerminalWindow::turn_rings);
            self.windows.iter_mut().for_each(TerminalWindow::enter_full_screen);
            self.windows.iter_mut().for_each(TerminalWindow::glide);
            self.windows.iter_mut().for_each(TerminalWindow::rest);
            self.windows.iter_mut().for_each(TerminalWindow::retry);
            self.windows.iter_mut().for_each(TerminalWindow::look_for_answer);
            self.windows.iter_mut().for_each(|window| window.end_remark(false));
            self.list.write_visits();
            self.windows.iter_mut().for_each(TerminalWindow::settle);
            self.windows.iter_mut().for_each(TerminalWindow::follow_sendings);
            self.windows.iter_mut().for_each(TerminalWindow::look_for_coming);
            self.windows.iter_mut().for_each(TerminalWindow::catch_up_panel);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.save();
        self.look_after_agents();
        let windows = self.windows.iter().filter_map(TerminalWindow::next_wake);
        let next: Option<Instant> = windows
            .chain(self.again)
            .chain(self.list.visits_due())
            .chain(self.calls.due())
            .chain(self.board.due())
            .min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        #[cfg(target_os = "linux")]
        system::catch_up();
    }

    /// Command Q, a shutdown, and the last window if it goes with it.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.save_all();
        self.list.save_far();
        // Whoever quits was asked about a shell that a closed tab left on its way to its first prompt, as about the others, and
        // may open the app again at once. With the last window nobody was, and nobody sees the wait.
        if is_quitting() {
            self.leftovers.hurry();
        } else {
            self.leftovers.wait();
        }
        end_leftovers(self.list.here(), &self.leftovers.panes());
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if event == WindowEvent::CloseRequested && system::desktop_ends() {
            return events.exit(); // nobody closed it, and it's there the next time
        }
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
                let shown = window.tab().id;
                let is_beside = |pane: &Pane| window.tabs().any(|tab| tab.id != shown && tab.has(pane.number));
                let panes = self.list.read().unwrap_or_default(); // without it, the tab beside this one
                let next = back::last_awake(&panes, is_beside, |pane| self.list.is_free(pane));
                let closed = window.close(next.map(|pane| pane.number));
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
                let begun = self.begin_there(pane, true, Then::Show(Spot { from: Some(pane), new_tab: false }));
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
            Some(Wish::NextCall) => {
                let went = self.go_to_call(events, id);
                self.settle(events, went);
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
                let begun = self.begin_in(events, id, folder, new_tab);
                self.settle(events, begun);
            }
            Some(Wish::BeginAs(name)) => {
                let begun = self.begin_as(events, id, name);
                self.settle(events, begun);
            }
            Some(Wish::End) => {
                let ended = window.end_window(Fate::End).map(|_| self.refresh(true));
                self.settle(events, ended);
            }
            Some(Wish::OpenTab) => {
                let opened = if let Some(pane) = Self::elsewhere(window) {
                    self.begin_there(pane, false, Then::Show(Spot { from: Some(pane), new_tab: true }))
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
            Some(Wish::Quit) => self.quit(events),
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
