//! The app: all its windows, in one process, since a Mac gives each process an icon in the Dock.

mod calls;
mod closing;
mod come;
mod ending;
mod going;
mod late;
mod leaving;
mod machines;
#[cfg(target_os = "macos")]
mod menus;
mod offer;
mod short;
mod splitting;
mod status;
mod walk;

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
use sofya_panes::{Damage, List, Pane, Side, Windows};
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
    group::Group,
    keys::{Shortcut, without_window},
    leftover::Leftovers,
    link::News,
    memory,
    notice::Board,
    painter::Gpu,
    quit::{Ending, Fate, before_quitting, end_leftovers, end_same, is_quitting},
    report, reserve,
    saved::{Area, Closed, Keeper, Saved, SavedTab, SavedWindow},
    sessions::{Named, SpawnRequest},
    settings,
    shells::{Listed, Shells},
    system,
    tab::{AppEvent, Tab},
    view::View,
    walk::{Landing, Walk, Way},
    window::{TerminalWindow, is_act},
};

/// After a change in the list, how long to wait for others. Many windows may end at once, and a new server only answers
/// a moment after it makes its socket.
const TOGETHER: Duration = Duration::from_millis(20);

const PAUSE: Duration = Duration::from_secs(1);

/// After a closed tab couldn't come back, how long the ones closed before it are tried first.
const REST: Duration = Duration::from_secs(10);

/// Stands for this machine where a pane is expected.
const HERE: u32 = 0;

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Text to print, instead of opening a window.
    pub print: Option<String>,
    /// In logical pixels. None for the size of the settings.
    pub font_size: Option<f32>,
    /// Where to save a picture, instead of opening a window.
    pub shot: Option<PathBuf>,
    /// Where to log when each frame was drawn and how long it took.
    pub pace: Option<PathBuf>,
    pub show: Option<u32>,
    pub visit: Option<Hop>,
    pub command: Vec<OsString>,
}

impl Options {
    pub fn font_size(&self) -> f32 {
        self.font_size.unwrap_or_else(memory::font_size)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Open,
    OpenTab,
    Reopen,
    /// Opens another shell at this side of the one with the keyboard.
    Split(Side),
    /// Makes the shell with the keyboard a window of its own.
    BreakOff,
    /// Takes this shell to that place in another session.
    CarryTo(u32, sofya_panes::Spot),
    /// Makes this shell a session of its own, in a tab after the one with this id, or before all.
    CarryOut(u32, Option<u64>),
    /// One shell of a split window, or the tab if it's alone.
    Close,
    CloseTab,
    CloseAll,
    /// Opens another window in the session in front.
    OpenWindow,
    /// Ends the shell with the keyboard.
    End,
    /// The same for all the shells of its window.
    EndWindow,
    /// Puts the pane in front to sleep, until somebody goes there.
    Sleep,
    GoBack,
    /// Goes from a session back to the plain terminal that the tab was before.
    Leave,
    /// Shows this pane, in the tab that has it, in this one, or in a new one.
    Go {
        pane: u32,
        new_tab: bool,
    },
    /// The same, with a new session in this folder.
    Begin {
        folder: PathBuf,
        new_tab: bool,
    },
    /// The same, with a new session of this name, in the folder and on the machine of the pane in front.
    BeginAs(String),
    /// Ends what was chosen in the panel, or puts it to sleep.
    Finish(Ending),
    /// Goes to the next window whose agent needs its user, or has answered.
    NextCall,
    /// Goes to the next pane that is awake, in the order of the panel.
    Walk(Way),
    /// Marks this pane as not seen, or as seen. The name is what the panel calls it, if it was chosen there.
    Mark(u32, Option<String>),
    Settings,
    Reload,
    Quit,
}

/// Whether the app goes on with no window, as apps do on a Mac. One that was started by hand in a terminal ends with
/// its last window, since that terminal waits for it. The shells go on either way.
pub fn stays() -> bool {
    getppid().is_some_and(Pid::is_init)
}

/// Runs until the app is told to quit, or its last window closes and it doesn't stay.
pub fn run(options: Options, list: List) -> Outcome<()> {
    let events = system::event_loop()?;
    let proxy = events.create_proxy();
    // It fails when the app is leaving.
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
        is_new: false,
        calls: Calls::default(),
        counted: 0,
        board: Board::default(),
        followed: HashSet::new(),
        walk: None,
        landing: None,
        asks: false,
    };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct App {
    options: Options,
    list: Shells,
    /// Requests that other machines have yet to answer, by the number that comes with the answer.
    waiting: HashMap<u64, Wait>,
    /// Machines with no Sofya that the user was asked about.
    offered: Vec<Offer>,
    /// Lets this app save its windows. None while another app does, or after this one gave way to a new build.
    keeper: Option<Keeper>,
    stays: bool,
    build: Build,
    proxy: EventLoopProxy<AppEvent>,
    /// Shared by all windows. The first one finds it, and it goes with the last: it's half of the memory.
    gpu: Option<Gpu>,
    windows: Vec<TerminalWindow>,
    /// How the last window was, even if nothing in it can come back.
    last: Option<SavedWindow>,
    used: Option<WindowId>,
    /// A window on its way out of the Dock, to be brought to the front once it's there.
    rising: Option<WindowId>,
    /// Windows of the last time that weren't opened again, and what was closed since.
    saved: Saved,
    /// Closed tabs that couldn't come back, and when that was tried.
    missed: Vec<(Closed, Instant)>,
    /// Shells that lost their tab, until it's known whether they end.
    leftovers: Leftovers,
    /// Something changed that has to be saved.
    stale: bool,
    /// Why the last window closed, if the user didn't close it.
    error: Option<Box<dyn std::error::Error>>,
    /// Panes that can't be read, and that the user was told about.
    damaged: HashMap<u32, Damage>,
    /// When to try again to open or to save something that failed.
    again: Option<Instant>,
    /// The list could only be read in part, and the user was told.
    is_short: bool,
    unsaved: bool,
    /// Nobody has used Sofya here before, and no window has opened yet.
    is_new: bool,
    /// What agents do, in any window, and whether to call the user for it.
    calls: Calls,
    /// How many of them wait for the user, as the icon of the app says.
    counted: usize,
    board: Board,
    /// The panes of this machine whose server tells this app what runs there.
    followed: HashSet<u32>,
    walk: Option<Walk>,
    /// Where the last walk ended, since whoever leaves that at once hasn't seen it either.
    landing: Option<Landing>,
    asks: bool,
}

impl App {
    /// Opens a window with these tabs, in its old place. Tabs that another window shows are left out, and so are those
    /// whose shell is gone.
    fn open(&mut self, events: &ActiveEventLoop, mut saved: SavedWindow, windows: &Windows<'_>) -> Outcome<()> {
        let taken = self.sessions();
        let front = saved.tabs.get(saved.front).map(|tab| tab.session.clone());
        let tabs = saved.tabs.iter().filter(|tab| !taken.contains(&tab.session));
        let tabs: Vec<_> = tabs.filter_map(|tab| Tab::new(tab, windows)).collect();
        if tabs.is_empty() {
            return Ok(());
        }
        saved.front = tabs.iter().position(|tab| Some(&tab.session) == front.as_ref()).unwrap_or(0);
        saved.area = saved.area.filter(|area| is_visible(events, area));
        // As in the window that was used last.
        let used = self.windows.iter().find(|window| Some(window.id()) == self.used).or_else(|| self.windows.last());
        if saved.born == 0 {
            // The panel, the title bar and the status line are as in that window.
            let like = used.map_or_else(|| self.remembered(), TerminalWindow::saved);
            (saved.unfolded, saved.other_bar, saved.no_status) = (like.unfolded, like.other_bar, like.no_status);
        }
        let font_size = used.map_or_else(|| self.options.font_size(), TerminalWindow::font_size);
        let mut window = TerminalWindow::open(events, &mut self.gpu, &self.proxy, &self.list, tabs, &saved, font_size)?;
        // The log is for one window.
        if let Some(file) = self.options.pace.as_deref().filter(|_| self.windows.is_empty()) {
            window.keep_pace(file)?;
        }
        self.windows.push(window);
        Ok(())
    }

    fn sessions(&self) -> HashSet<String> {
        self.tabs().map(|tab| tab.session.clone()).collect()
    }

    fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.windows.iter().flat_map(TerminalWindow::tabs)
    }

    /// The panes that a tab shows, in any window. `show_here` goes to that tab, and opens no other.
    fn shown(&self) -> HashSet<u32> {
        self.tabs().flat_map(Tab::views).map(|view| view.pane.number).collect()
    }

    /// Their sessions, with the names that they have in this list.
    fn taken(&self, panes: &[Pane]) -> HashSet<String> {
        back::sessions_of(panes, &self.shown())
    }

    /// Reads the list. Tells the user about panes that can't be read, once for each, since no tab shows them.
    fn read_list(&mut self) -> Outcome<Listed> {
        let Listed { panes, splits } = self.list.read_all()?;
        let (damaged, panes): (Vec<_>, _) = panes.into_iter().partition(|pane| pane.damage.is_some());
        let now = damaged.iter().filter_map(|pane| Some((pane.number, pane.damage.clone()?))).collect();
        let before = mem::replace(&mut self.damaged, now);
        let news: Vec<_> = damaged.iter().filter(|pane| before.get(&pane.number) != pane.damage.as_ref()).collect();
        if !news.is_empty() {
            report(&*Box::<dyn std::error::Error>::from(tell_damaged(self.list.here(), &news)));
        }
        Ok(Listed { panes, splits })
    }

    /// Opens the windows of the last time, or a new session if there are none.
    fn open_all(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        // Before the list is read, or a panel would open with the windows of a machine that has no tab any more.
        let tabs = self.saved.windows.iter().flat_map(|window| &window.tabs);
        self.list.list_only(&self.machines_of(tabs.flat_map(SavedTab::panes)));
        let listed = self.read_list()?;
        let windows = mem::take(&mut self.saved.windows);
        let mut opened = Ok(());
        for window in windows {
            let saved = window.clone();
            if let Err(error) = self.open(events, window, &listed.windows()) {
                self.saved.windows.push(saved); // or it wouldn't be saved for the next start
                opened = Err(error);
            }
        }
        if self.windows.is_empty() && opened.is_ok() {
            self.open_new(events, None, SpawnRequest::default())?;
            if mem::take(&mut self.is_new) {
                self.windows.iter_mut().for_each(TerminalWindow::greet);
            }
        }
        opened
    }

    /// Reads what the last app saved. If another app has that now, this one only shows what it was asked for.
    fn remember(&mut self) -> Outcome<()> {
        let keeper = if self.keeper.is_none() { Keeper::take(self.list.here())? } else { self.keeper.take() };
        if keeper.is_some() {
            let mut found = Saved::read(self.list.here())?;
            // A new app lists every machine. One that stayed after its last window has those of its tabs alone, so of
            // none, and a tab that it wrote down would be taken for one whose session ended.
            if let Some(found) = &found {
                let closed = found.closed.iter().map(|closed| &closed.window);
                let tabs = found.windows.iter().chain(closed).flat_map(|window| &window.tabs);
                self.list.list_too(&tabs.flat_map(SavedTab::panes).filter_map(machine_of).collect());
            }
            let mut listed = self.list.read()?;
            // The last app covered these. `sweep` decides what becomes of them.
            for pane in &mut listed.panes {
                pane.covered |= pane.way;
            }
            // A window of another machine doesn't need a tab to go on.
            let awake = |pane| machine_of(pane).is_none() && self.list.is_awake(pane);
            let is_first = found.is_none() && !Saved::set_aside(self.list.here());
            self.is_new = is_first && listed.panes.is_empty();
            self.keeper = keeper; // only after the read, or this app would save an empty state over it
            if let Some(found) = &mut found {
                let coming = self.coming_back(); // this app saved these itself, and has them already
                found.closed.retain(|closed| !coming.contains(&closed));
            }
            self.saved = Saved::begin(found, &listed.windows(), awake);
            self.last = self.last.take().or_else(|| self.saved.last.take());
            let known = [&*self.saved.waiting, &*self.saved.speaking];
            self.calls.take_back(&self.saved.marked, &self.saved.answers, known);
            // Lists only the tabs that this app has now. The last list may have more, and `sweep` would keep those.
            self.tell_tabs();
            self.leftovers.sweep(&self.list, &listed.panes, &self.saved);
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

    fn open_new(&mut self, events: &ActiveEventLoop, area: Option<Area>, request: SpawnRequest) -> Outcome<()> {
        let pane = self.list.begin(request, Named::Automatically)?;
        let tabs = vec![SavedTab::from(&pane)];
        self.open(events, SavedWindow { area, tabs, ..SavedWindow::default() }, &self.list.read()?.windows())
    }

    fn open_beside(&mut self, events: &ActiveEventLoop, id: Option<WindowId>) -> Outcome<()> {
        let beside = self.windows.iter().find(|window| Some(window.id()) == id);
        if let Some(pane) = beside.and_then(Self::elsewhere) {
            return self.begin_there(pane, false, Then::Open { beside: id, from: pane });
        }
        let request = beside.map_or_default(TerminalWindow::spawn_request);
        self.open_new(events, self.area_beside(id), request)
    }

    fn area_beside(&self, id: Option<WindowId>) -> Option<Area> {
        let areas: Vec<_> = self.windows.iter().filter_map(TerminalWindow::own_area).collect();
        self.windows.iter().find(|window| Some(window.id()) == id)?.area_beside(&areas)
    }

    /// Shows a pane in the tab of its session. If there's none, in the tab with the pane `from`, or in a new one of the
    /// window that was used last.
    fn show(&mut self, events: &ActiveEventLoop, pane: u32, from: Option<u32>) -> Outcome<()> {
        let index = self.show_here(events, pane, from)?;
        let window = index.map_or_else(|| self.windows.last(), |index| self.windows.get(index));
        // While somebody types in a panel, another window at the front would send the next keys to its shell.
        let window = window.filter(|_| !self.windows.iter().any(TerminalWindow::is_choosing));
        self.rising = window.filter(|window| !window.raise()).map(TerminalWindow::id);
        Ok(())
    }

    /// The same, without bringing the app to the front. Returns the window that shows it, or None if it's a new one.
    fn show_here(&mut self, events: &ActiveEventLoop, pane: u32, from: Option<u32>) -> Outcome<Option<usize>> {
        let listed = self.list.read()?;
        let (found, windows) = (listed.pane(pane), listed.windows());
        let tab = SavedTab::from(found.ok_or_else(|| format!("there's no window %{pane}"))?);
        self.follow_list(&listed, true); // the windows may know an older list
        self.drop_empty();
        let mut shown = self.windows.iter_mut().position(|window| window.go_to(pane));
        if let Some(from) = from.filter(|_| shown.is_none()) {
            let turn = |window: &mut TerminalWindow| Tab::new(&tab, &windows).is_some_and(|tab| window.turn(from, tab));
            shown = self.windows.iter_mut().position(turn);
        }
        let index = shown.or_else(|| self.used_index());
        if let Some(found) = found {
            self.forget_closed(found);
        }
        if shown.is_none() {
            match (index.map(|index| &mut self.windows[index]), Tab::new(&tab, &windows)) {
                (Some(window), Some(tab)) => window.add(tab, window.next()),
                _ => self.open(events, SavedWindow { tabs: vec![tab], ..SavedWindow::default() }, &windows)?,
            }
        }
        Ok(index)
    }

    /// Forgets that this pane was closed, since it's about to have a tab again.
    fn forget_closed(&mut self, pane: &Pane) {
        for Closed { window, .. } in self.saved.closed.iter_mut().filter(|closed| closed.split.is_none()) {
            window.tabs.retain(|tab| !tab.is_of(pane));
        }
        for window in &mut self.saved.windows {
            window.tabs.retain(|tab| !tab.is_of(pane));
        }
        self.saved.closed.retain(|closed| !closed.window.tabs.is_empty());
        self.saved.windows.retain(|window| !window.tabs.is_empty());
    }

    /// Has the windows follow the list. When a session ends, its tab goes back to the one that it showed before. A tab
    /// that never showed another closes, unless it's the only one, since it was opened just for that. So does one whose
    /// user chose to leave the earlier session.
    ///
    /// A command may carry the last pane of a session to another one that has a tab. Then the first tab follows it there,
    /// with nothing of its own any more, and it's the one that goes.
    fn follow_list(&mut self, listed: &Listed, asked: bool) {
        self.follow_but(listed, asked, &HashSet::new());
        let mut tabs: Vec<_> = self.tabs().collect();
        tabs.sort_by_key(|tab| tab.since);
        let mut sessions = HashSet::new();
        let twice: HashSet<_> = tabs.iter().filter(|tab| !sessions.insert(&tab.session)).map(|tab| tab.id).collect();
        if !twice.is_empty() {
            self.follow_but(listed, asked, &twice);
        }
    }

    fn follow_but(&mut self, listed: &Listed, asked: bool, twice: &HashSet<u64>) {
        let (panes, windows) = (&listed.panes, listed.windows());
        let mut taken = self.taken(panes);
        let is_only = self.tabs().count() == 1;
        // Without the keeper, another app may be showing the sessions that have no tab here.
        let is_alone = self.keeper.is_some();
        let list = &self.list;
        let mut back = |tab: &Tab| {
            let before = tab.before.as_ref().filter(|spot| !spot.left);
            let goes = is_alone && (is_only || before.is_some());
            let awake = |pane| list.is_free(pane);
            // A tab stays on its machine, or goes back to where it came from.
            let machine = far::machine_of_session(&tab.session);
            let is_near = |pane: &Pane| {
                machine_of(pane.number) == machine || before.is_some_and(|spot| spot.session == pane.session)
            };
            let left = tab.before.as_ref().filter(|spot| spot.left).and_then(|spot| spot.find(&windows));
            let is_near = |pane: &Pane| is_near(pane) && left.is_none_or(|left| left.session != pane.session);
            let next = goes.then(|| back::after_end(&windows, is_near, before, &taken, awake)).flatten()?;
            taken.insert(next.session.clone());
            Some(SavedTab::from(next))
        };
        self.windows.iter_mut().for_each(|window| window.sync(listed, asked, twice, &mut back));
    }

    /// Whether a tab may go to this pane by itself: it's awake, and shown here or nowhere.
    fn may_lead_to(&self, pane: u32) -> bool {
        self.tabs().any(|tab| tab.is_here(pane)) && self.list.is_awake(pane) || self.list.is_free(pane)
    }

    /// Goes from a pane that was put to sleep to the one used before it. If nothing is awake, it stays. So it does
    /// while another shell of its window is awake, since the window still shows.
    fn leave(&mut self, events: &ActiveEventLoop, slept: u32) -> Outcome<()> {
        let is_awake = |view: &View| view.pane.number != slept && view.is_awake();
        let still_shows = |group: &Group| group.has(slept) && group.views.iter().any(is_awake);
        if self.tabs().any(|tab| tab.groups.iter().any(still_shows)) {
            return Ok(());
        }
        let Listed { mut panes, .. } = self.list.read()?;
        let Some(slept) = panes.iter().find(|pane| pane.number == slept).cloned() else { return Ok(()) };
        if self.keeper.is_none() {
            panes.retain(|pane| pane.session == slept.session); // another app may show the other sessions
        }
        let next = back::after_sleep(&panes, &slept, |pane| self.may_lead_to(pane));
        next.map_or(Ok(()), |next| self.show(events, next, Some(self.tab_for(next, slept.number))))
    }

    /// Goes to the session that was used before the one of this pane, in its own tab if it has one. If none is awake,
    /// it says so.
    fn go_back(&mut self, events: &ActiveEventLoop, from: u32) -> Outcome<()> {
        let listed = self.list.read()?;
        let panes = &listed.panes;
        let Some(here) = panes.iter().find(|pane| pane.number == from) else { return Ok(()) };
        // Another machine takes a moment to report that a window woke there, and the tab that has it knows already.
        let views = self.tabs().flat_map(Tab::views).filter(|view| view.is_awake());
        let shown: HashSet<_> = views.map(|view| view.pane.number).collect();
        let is_awake = |pane| self.list.is_awake_for_a_visit(pane, shown.contains(&pane).then_some(true));
        // Going there wakes every shell that the window shows, so one that sleeps beside it counts too.
        let next = back::before(panes, &here.session, |pane| listed.is_all_awake(pane, is_awake));
        let Some(next) = next else {
            if let Some(window) = self.windows.iter_mut().find(|window| window.view().pane.number == from) {
                window.remark(back::NO_SESSION.into());
            }
            return Ok(());
        };
        self.show(events, next, Some(self.tab_for(next, from)))
    }

    /// Goes from a session back to the plain terminal that this tab was before. If there was none, or it ended or has a
    /// tab of its own, a new one begins in the same folder. In a plain terminal this does nothing.
    fn leave_session(&mut self, events: &ActiveEventLoop, from: u32) -> Outcome<()> {
        let Listed { panes, .. } = self.list.read()?;
        let found = self.windows.iter().find_map(|window| Some((window, window.tabs().find(|tab| tab.has(from))?)));
        let is_away = |tab: &Tab| machine_of(from).is_some() || !tab.through.is_empty();
        let Some((window, tab)) = found.filter(|(_, tab)| is_away(tab) || !tab.is_plain()) else { return Ok(()) };
        let taken = self.taken(&panes);
        let find = |number: u32| panes.iter().find(|pane| pane.number == number && !taken.contains(&pane.session));
        // First the ones that this tab came through.
        let shell = tab.through.iter().rev().copied().find_map(find).or_else(|| find(tab.shell?));
        let shell = match shell {
            Some(pane) => pane.number,
            None => self.list.begin(window.spawn_request(), Named::Automatically)?.number,
        };
        self.show(events, shell, Some(from))?;
        self.windows.iter_mut().for_each(|window| window.note_left(shell));
        Ok(())
    }

    /// When the pane in front ended, goes to the one used before it, if a tab of the same window has that. If it had
    /// others beside it, the tab goes to one of those by itself.
    fn move_on(&mut self, panes: &[Pane]) {
        let used = self.used_index().map(|index| &mut self.windows[index]);
        let Some(window) = used.filter(|window| !window.is_empty()) else { return };
        let ended = window.view().pane.number;
        if panes.iter().any(|pane| pane.number == ended) || !self.list.is_gone(ended) {
            return;
        }
        if panes.iter().any(|pane| window.tab().group().has(pane.number)) {
            return;
        }
        let is_beside = |pane: &Pane| window.tabs().any(|tab| tab.has(pane.number));
        if let Some(next) = back::last_awake(panes, is_beside, |pane| self.list.is_free(pane)) {
            window.go_to(next.number);
        }
    }

    /// Saves the windows if something changed, and lets go of shells that no tab has any more. The shells don't depend
    /// on what is saved.
    fn save(&mut self) {
        let mut stale = mem::take(&mut self.stale);
        for window in &mut self.windows {
            stale |= mem::take(&mut window.stale);
        }
        let (marked, answers, [waiting, speaking]) = (self.calls.marked(), self.calls.answers(), self.calls.known());
        stale |= marked != self.saved.marked || answers != self.saved.answers;
        stale |= waiting != self.saved.waiting || speaking != self.saved.speaking;
        (self.saved.marked, self.saved.answers) = (marked, answers);
        (self.saved.waiting, self.saved.speaking) = (waiting, speaking);
        if stale {
            self.uncover();
            self.tell_tabs();
            let tabs = self.windows.iter().flat_map(TerminalWindow::tabs);
            self.leftovers.follow(&self.list, tabs);
            self.leave_ways();
            // At the end, since what comes before may still need these machines.
            self.list.keep(&self.machines_of(self.had()));
        }
        if !stale {
            return;
        }
        let mut saved = self.saved.clone();
        // Tabs on their way back are saved as closed, in case the app quits before they come.
        saved.closed.extend(self.coming_back().into_iter().cloned());
        saved.windows.extend(self.windows.iter().map(TerminalWindow::saved));
        let last = self.last.clone().filter(|_| saved.windows.is_empty());
        saved.last = last.map(|last| SavedWindow { tabs: vec![], ..last });
        if let Some(Err(error)) = self.keeper.as_mut().map(|keeper| keeper.save(&saved)) {
            eprintln!("where the tabs are is not written down: {error}");
            self.unsaved = true;
            self.again.get_or_insert_with(|| Instant::now() + PAUSE);
        }
    }

    /// The other machines of these panes, and those that something waits for.
    fn machines_of(&self, panes: impl Iterator<Item = u32>) -> HashSet<u32> {
        let waiting = self.waiting.values().filter_map(|wait| wait.machine);
        panes.filter_map(machine_of).chain(waiting).collect()
    }

    /// The panes of all tabs, in front or not, and those that the tabs can go back to.
    fn had(&self) -> impl Iterator<Item = u32> {
        self.tabs().flat_map(|tab| tab.views().map(|view| view.pane.number).chain(tab.behind()))
    }

    /// Writes down which panes have a tab, before any of them ends. Without the keeper it says nothing, since another
    /// app speaks for them.
    fn tell_tabs(&self) {
        if self.keeper.is_some() {
            // Also those of the last time that weren't opened, and those on their way back.
            let found = self.saved.windows.iter().flat_map(|window| &window.tabs).flat_map(SavedTab::panes);
            let coming =
                self.coming_back().into_iter().flat_map(|closed| &closed.window.tabs).flat_map(SavedTab::panes);
            let through = self.tabs().flat_map(|tab| tab.through.iter().copied());
            self.list.tell_tabs(&self.had().chain(found).chain(coming).collect(), &through.collect());
        }
    }

    fn save_all(&mut self) {
        self.stale = true;
        self.save();
    }

    /// Looks for the other machines as soon as the network may be back. A dead connection says nothing, and looking
    /// only now and then would find it late.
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

    fn watch_list(&self) {
        let proxy = self.proxy.clone();
        let folder = self.list.here().folder().to_owned();
        let mut changes = Changes::of(&folder);
        let watch = move || {
            loop {
                if changes.as_ref().is_ok_and(|changes| changes.wait().is_ok()) {
                    thread::sleep(TOGETHER);
                } else {
                    // The system may have no room for a watch now. Meanwhile this looks every now and then.
                    thread::sleep(PAUSE);
                    changes = Changes::of(&folder);
                }
                if proxy.send_event(AppEvent::Listed).is_err() {
                    break;
                }
            }
        };
        if let Err(error) = thread::Builder::new().name("list".into()).spawn(watch) {
            eprintln!("what others do to the windows won't show by itself: {error}");
        }
    }

    /// Lets other processes ask this app to show something. If that fails, they open windows of their own.
    fn open_door(&self) {
        let proxy = self.proxy.clone();
        // It fails when the app is leaving, and then nobody gets an answer.
        let tell = move |ask, caller| drop(proxy.send_event(AppEvent::Asked(ask, caller)));
        if let Err(error) = door::open(&door(self.list.here()), tell) {
            eprintln!("sofya -e will open a window: {error}");
        }
    }

    /// An app that has to give way to a new build leaves without an answer, and the caller goes on as if there were no
    /// app.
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
                self.list
                    .begin(request, Named::Automatically)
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
            Ask::Status { pane, shows } => self.show_status(pane, shows),
        };
        caller.answer(&done); // the caller prints the error
        self.settle(events, Ok(()));
    }

    /// Brings back what was closed last, in its place. A pane that sleeps by now comes back too. One that ended because
    /// nobody had named it begins again in its folder.
    fn undo_close(&mut self, events: &ActiveEventLoop) -> Outcome<()> {
        self.leftovers.hurry(); // or one of them could be ending right now
        let asked = self.asked();
        while let Some(closed) = self.take_closed() {
            if self.has_to_wait(&closed, asked) || self.reopen(events, closed, asked)? {
                return Ok(());
            }
        }
        // Or a window of the last time that wasn't opened again. The list has the machines of the tabs that are open,
        // and this one may have a tab of another.
        let Some(window) = self.saved.windows.pop() else { return Ok(()) };
        self.stale = true; // it's gone from what is written down, though nothing of it may be left to open
        self.list.list_too(&window.tabs.iter().flat_map(SavedTab::panes).filter_map(machine_of).collect());
        self.open(events, window, &self.list.read()?.windows())
    }

    /// What was closed last. If its machine didn't answer a moment ago, an earlier one goes first, or that one would
    /// keep everything before it from coming back.
    fn take_closed(&mut self) -> Option<Closed> {
        self.missed.retain(|(_, since)| since.elapsed() < REST);
        let closed = &mut self.saved.closed;
        let is_missed = |one: &Closed| self.missed.iter().any(|(missed, _)| missed == one);
        let last = closed.iter().rposition(|one| !is_missed(one)).or_else(|| closed.len().checked_sub(1))?;
        Some(closed.remove(last))
    }

    /// Brings these tabs back. False if nothing is left of them. After an error they can be tried again.
    fn reopen(&mut self, events: &ActiveEventLoop, closed: Closed, asked: Asked) -> Outcome<bool> {
        let back = self.bring_back(events, closed.clone(), asked);
        if back.is_err() {
            self.keep_missed(closed);
        }
        back
    }

    fn keep_missed(&mut self, closed: Closed) {
        self.missed.push((closed.clone(), Instant::now()));
        self.keep_closed(closed);
    }

    fn bring_back(&mut self, events: &ActiveEventLoop, mut closed: Closed, asked: Asked) -> Outcome<bool> {
        let expected: Vec<_> = closed.window.tabs.iter().filter_map(|tab| machine_of(tab.pane)).collect();
        for machine in &expected {
            self.list.expect(*machine, true);
        }
        if self.has_to_wait_for_its_end(&closed, asked) {
            return Ok(true);
        }
        if let Some(split) = closed.split.take() {
            let whole = Closed { split: Some(split.clone()), ..closed.clone() };
            if self.join_again(events, whole, split.clone(), asked)? {
                return Ok(true);
            }
            // Nothing that it showed with is left, so it's a tab of its own.
            closed
                .window
                .tabs
                .iter_mut()
                .for_each(|tab| tab.folder = tab.folder.take().or_else(|| split.folder.clone()));
        }
        let mut listed = self.list.read()?;
        let taken = self.sessions();
        // It may have another name by now, or another pane in front.
        for index in 0..closed.window.tabs.len() {
            let tab = &mut closed.window.tabs[index];
            let ended = tab.pane;
            let pane = match (tab.find(&listed.windows()), tab.folder.clone()) {
                (Some(pane), _) => Some(pane.clone()),
                (None, Some(folder)) if machine_of(ended).is_some() => {
                    return self.begin_there_again(closed, ended, &folder, asked).map(|()| true);
                }
                (None, Some(folder)) => {
                    let pane = self.begin_again(ended, &folder)?;
                    if let Some(former) = &tab.former {
                        self.regrow(pane.number, ended, former);
                        listed = self.list.read()?;
                    }
                    Some(pane)
                }
                (None, None) => None,
            };
            *tab = pane.as_ref().map_or_default(|pane| SavedTab {
                before: tab.before.take(),
                shell: tab.shell,
                ..pane.into()
            });
            let new = pane.filter(|_| !listed.has(tab.pane));
            listed.panes.extend(new);
        }
        let Closed { window, left, .. } = closed;
        let windows = listed.windows();
        let tabs = window.tabs.iter().filter(|tab| !taken.contains(&tab.session));
        let tabs: Vec<_> = tabs.filter_map(|tab| Tab::new(tab, &windows)).collect();
        // The list was read, so nothing is expected any more: a tab that comes back keeps its machine listed by
        // itself. One that stayed expected with no tab to come was listed and followed until the app quit, from when
        // the last tab of it closed.
        for machine in expected {
            self.let_go(Some(machine));
        }
        if tabs.is_empty() {
            return Ok(false);
        }
        let is_aside = self.arrival_since(asked) == Arrival::Aside;
        if let Some(open) = self.windows.iter_mut().find(|open| open.born == window.born) {
            // Tabs of a window that is still open were closed one at a time.
            for tab in tabs {
                let place = open.after(&left);
                if is_aside { open.add_aside(tab, place) } else { open.add(tab, place) }
            }
        } else if let Some(used) = self.used_index().filter(|_| is_aside) {
            // A window of their own would open over the one where the user types.
            let used = &mut self.windows[used];
            for (place, tab) in (used.next()..).zip(tabs) {
                used.add_aside(tab, place);
            }
        } else {
            self.open(events, window, &windows)?;
        }
        Ok(true)
    }

    /// Begins a session for one that ended, and has everything that was closed refer to the new one.
    fn begin_again(&mut self, ended: u32, folder: &str) -> Outcome<Pane> {
        let folder = (!folder.is_empty()).then(|| folder.into());
        let pane = self.list.begin(SpawnRequest { folder, ..SpawnRequest::default() }, Named::Automatically)?;
        self.replace_closed(ended, pane.number);
        Ok(pane)
    }

    fn replace_closed(&mut self, ended: u32, pane: u32) {
        for closed in &mut self.saved.closed {
            if let Some(split) = &mut closed.split {
                split.spot = split.spot.renumbered(|one| if one == ended { pane } else { one });
            }
            closed.left.iter_mut().filter(|left| **left == ended).for_each(|left| *left = pane);
        }
    }

    fn keep_closed(&mut self, closed: Closed) {
        self.saved.closed.push(closed);
        self.stale = true;
    }

    /// Opens what there is, or starts the newer build and leaves that to it.
    fn wake(&mut self, events: &ActiveEventLoop) {
        if self.build.is_old() {
            self.save_all();
            self.keeper = None; // the new app needs it, and may start before this one is gone
            match give_way(&self.build, self.list.here()) {
                Ok(()) => return events.exit(),
                Err(error) => report(&*error),
            }
            self.open_door();
        } else {
            self.save_all();
        }
        let opened = self.remember().and_then(|()| self.open_all(events));
        self.settle(events, opened);
    }

    /// Applies the settings as they are now, with no need to quit.
    fn reload(&mut self) {
        let before = settings::now().size;
        settings::load();
        let size = Some(settings::now().size).filter(|size| size.total_cmp(&before).is_ne());
        self.windows.iter_mut().for_each(|window| window.dress(size));
    }

    fn obey(&mut self, events: &ActiveEventLoop, shortcut: &Shortcut) {
        if *shortcut == Shortcut::Settings {
            return settings::show();
        }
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

    /// With no window left, opens one of the last time or a new shell. Not while a tab waits for its machine, or both
    /// would come. It runs before `settle`, which needs a window to show an error in.
    fn open_if_nothing_comes(&mut self, events: &ActiveEventLoop) {
        if self.stays && self.windows.is_empty() && self.waiting.is_empty() {
            self.wake(events);
        }
    }

    fn drop_empty(&mut self) {
        let before = self.windows.len();
        self.windows.iter_mut().filter(|window| window.is_empty()).for_each(TerminalWindow::let_go_of_ended);
        self.windows.retain(|window| !window.is_empty());
        self.stale |= self.windows.len() != before;
    }

    /// Removes windows with no tabs. When none is left the app rests, or ends if something went wrong. While there are
    /// others, it shows the error there.
    fn settle(&mut self, events: &ActiveEventLoop, result: Outcome<()>) {
        if let Some(last) = self.windows.last() {
            self.options.font_size = Some(last.font_size());
            self.last = Some(last.saved());
        }
        self.drop_empty();
        // Saved now: on a busy machine many events may come before `about_to_wait`. One could close a tab that wasn't
        // saved yet, and its shell would never be let go.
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
    /// winit makes windows only once the app runs.
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.windows.is_empty() {
            system::begin(events);
            reserve::keep();
            if !system::ask_first(before_quitting) {
                eprintln!("quitting will leave the shells running");
            }
            let proxy = self.proxy.clone();
            if !system::when_opened_again(move || drop(proxy.send_event(AppEvent::Opened))) {
                self.stays = false; // or nothing could open a window again
            }
            let proxy = self.proxy.clone();
            system::watch_keys(move |letter, shift| {
                without_window(letter, shift).is_some_and(|key| proxy.send_event(AppEvent::Pressed(key)).is_ok())
            });
            #[cfg(target_os = "macos")]
            self.show_menus();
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
                let from = self.tabs().flat_map(Tab::views).find(|view| view.hears(link));
                let from = from.map(|view| view.pane.number);
                let went = from.map_or(Ok(()), |from| self.come(events, from, Word::Token(token), ssh.as_deref()));
                self.settle(events, went);
            }
            AppEvent::Link(link, news) => {
                let over = matches!(news, News::Over(_));
                let view = self.tabs().flat_map(Tab::views).find(|view| view.hears(link));
                let pane = view.map(|view| view.pane.number);
                let mut news = self.calls.take(pane, news, Instant::now());
                for window in &mut self.windows {
                    let Some(said) = news.take() else { break };
                    news = window.hear(link, said);
                }
                // If no window took it, its tab was closed already, and there's nothing to update.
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
            // If there's a window, macOS brings it to the front by itself.
            AppEvent::Opened if self.windows.is_empty() => self.wake(events),
            AppEvent::Opened => {}
            AppEvent::Pressed(shortcut) => self.obey(events, &shortcut),
            #[cfg(target_os = "macos")]
            AppEvent::Chosen(choice, in_window) => self.choose(events, choice, in_window),
            AppEvent::Leaves(yes) => self.leave_if(events, yes),
            AppEvent::Looked(room) => self.show_notice(room),
            AppEvent::Asked(ask, caller) => self.hear(events, ask, caller),
            // macOS brings the app to the front, but not the right window.
            AppEvent::Called(pane) => {
                self.calls.use_it();
                self.windows.iter_mut().for_each(TerminalWindow::leave_panel);
                let used = self.windows.iter().find(|window| Some(window.id()) == self.used);
                let from = used.or_else(|| self.windows.last()).map(|window| window.view().pane.number);
                // The pane may have ended meanwhile, and that's no error.
                let _ = pane.parse().map(|pane| self.show(events, pane, from.map(|from| self.tab_for(pane, from))));
                self.settle(events, Ok(()));
            }
            AppEvent::Clicked(id, does) => self.click_bar(events, id, does),
            AppEvent::Dropped(id, pieces, at) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                    window.go_to_drop(at);
                    window.take_dropped(pieces);
                }
            }
            AppEvent::Fetched(id, place, what, found) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                    window.take_fetched(place, what, found);
                }
            }
            AppEvent::Sent(id, how) => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.waits_for(id)) {
                    window.take_sent(id, how);
                }
            }
            AppEvent::Look { pane, path, line } => self.look(events, pane, path, line),
            AppEvent::Unopened(pane, why) => self.complain(pane, &why),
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
            AppEvent::Agreed(id, ending) => self.end_agreed(events, id, &ending),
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
            self.windows.iter_mut().for_each(TerminalWindow::open_under_carried);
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
        // Whatever began a shell has made its window by now, or failed to.
        self.list.let_go_of_starts();
        self.finish_recent(events);
        let now = Instant::now();
        if self.walk.as_ref().is_some_and(|walk| walk.is_over(now)) {
            self.end_walk();
        }
        self.look_after_agents();
        let shown = self.shown();
        self.windows.iter_mut().for_each(|window| window.note_tabs(&shown)); // a tab of one is a tab for all
        self.save();
        #[cfg(target_os = "macos")]
        self.name_menus();
        let windows = self.windows.iter().filter_map(TerminalWindow::next_wake);
        let next: Option<Instant> = windows
            .chain(self.again)
            .chain(self.list.visits_due())
            .chain(self.calls.due())
            .chain(self.board.due())
            .chain(self.walk.as_ref().and_then(|walk| walk.due(now)))
            .chain(self.landing.and_then(|landing| landing.due(now)))
            .min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        #[cfg(target_os = "linux")]
        system::catch_up();
    }

    /// On Command Q, at a shutdown, and with the last window if the app doesn't stay.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.windows.iter_mut().for_each(TerminalWindow::let_go_of_ended);
        self.save_all();
        self.list.save_far();
        // A closed tab may have left a shell that was still starting. Whoever quits was asked about it as about the
        // others, and may open the app again at once, so it ends now. With the last window nobody was asked, and nobody
        // sees the wait.
        if is_quitting() {
            self.leftovers.hurry();
        } else {
            self.leftovers.wait();
        }
        end_leftovers(self.list.here(), &self.leftovers.panes());
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if event == WindowEvent::CloseRequested && system::desktop_ends() {
            return events.exit(); // nobody closed the window, so it's there the next time
        }
        if event != WindowEvent::Focused(false) {
            self.finish_recent(events); // first, since the next key is for the window where they go
        }
        if self.windows.iter().any(|window| window.id() == id && window.recalls(&event)) {
            self.note_hands();
            self.end_walk(); // first, since what they only passed isn't what they used last
        }
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        if matches!(event, WindowEvent::Focused(true)) {
            self.used = Some(id);
        }
        if is_act(&event) {
            self.calls.use_it();
        }
        if self.rising == Some(id) && window.raise() {
            self.rising = None;
        }
        let ends_walk = is_act(&event) && !window.walks(&event);
        let wish = window.handle(event);
        let stays = wish.is_none() && !window.goes_back();
        if ends_walk {
            self.note_hands(); // or what they went through would count as seen
            self.end_walk();
            self.landing.take_if(|_| stays); // whoever does something there has seen it
        }
        self.grant(events, id, wish);
    }
}

impl App {
    /// How a window is that opens while there's none: as the last one, or the last that was closed, and as the first of
    /// somebody if there was never any.
    fn remembered(&self) -> SavedWindow {
        let closed = || self.saved.closed.last().map(|closed| closed.window.clone());
        self.last.clone().or_else(closed).unwrap_or_else(SavedWindow::first)
    }

    /// A click on a button in the title bar of this window, which does there what this key does. It's the window's
    /// own, whichever is in front.
    fn click_bar(&mut self, events: &ActiveEventLoop, id: WindowId, does: Shortcut) {
        self.calls.use_it();
        self.note_hands();
        self.end_walk();
        let window = self.windows.iter_mut().find(|window| window.id() == id);
        let wish = window.and_then(|window| window.click_bar(does));
        self.grant(events, id, wish);
    }

    /// Does what this window asks for.
    fn grant(&mut self, events: &ActiveEventLoop, id: WindowId, wish: Option<Wish>) {
        self.note_hands();
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        match wish {
            Some(Wish::Close) if window.tab().group().is_split() => self.close_split(events, id),
            Some(Wish::Close | Wish::CloseTab) => self.close_tab(events, id),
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
            Some(wish @ (Wish::Sleep | Wish::End | Wish::EndWindow)) if Self::elsewhere(window).is_some() => {
                if wish == Wish::EndWindow && window.tab().group().is_split() {
                    return self.end_all_shown(events, id);
                }
                let pane = window.view().pane.number;
                let ended = self.end_there(pane, if wish == Wish::Sleep { Fate::Sleep } else { Fate::End });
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
            Some(Wish::Walk(way)) => {
                let went = self.walk(events, id, way);
                self.settle(events, went);
            }
            Some(Wish::Mark(pane, name)) => self.mark(id, pane, name.as_deref()),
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
            Some(Wish::Finish(ending)) => self.end_chosen(events, id, ending),
            Some(Wish::Begin { folder, new_tab }) => {
                let begun = self.begin_in(events, id, folder, new_tab);
                self.settle(events, begun);
            }
            Some(Wish::BeginAs(name)) => {
                let begun = self.begin_as(events, id, name);
                self.settle(events, begun);
            }
            Some(Wish::EndWindow) if window.tab().group().is_split() => self.end_all_shown(events, id),
            Some(Wish::End | Wish::EndWindow) => self.end_shown(events, id),
            Some(Wish::OpenTab) => {
                let opened = if let Some(pane) = Self::elsewhere(window) {
                    self.begin_there(pane, false, Then::Show(Spot { from: Some(pane), new_tab: true }))
                } else {
                    let begun = self.list.begin(window.spawn_request(), Named::Automatically);
                    begun.and_then(|pane| self.show(events, pane.number, None))
                };
                self.settle(events, opened);
            }
            Some(Wish::Open) => {
                let opened = self.open_beside(events, Some(id));
                self.settle(events, opened);
            }
            Some(Wish::Split(side)) => self.split(events, id, side),
            Some(Wish::BreakOff) => self.break_off(events, id),
            Some(Wish::CarryTo(pane, spot)) => self.carry_to(events, pane, spot),
            Some(Wish::CarryOut(pane, after)) => self.carry_out(events, id, pane, after),
            Some(Wish::Settings) => settings::show(),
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

/// Starts the build that replaced this one, which then has to leave.
fn give_way(build: &Build, list: &List) -> Outcome<()> {
    // Without this the new app would find the door, and ask this one, which is waiting for it to start.
    let _ = fs::remove_file(door(list)); // it may be gone, or another app's
    build.open_new()
}

/// Whether the middle of this place is on some screen.
fn is_visible(events: &ActiveEventLoop, area: &Area) -> bool {
    events.available_monitors().any(|monitor| area.has_middle_in(monitor.position(), monitor.size()))
}
