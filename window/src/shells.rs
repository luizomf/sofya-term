//! All the shells that the app shows: those in the list of this machine, and those of other machines that have a tab.
//! The app calls this with the number of a pane, and it goes to the right machine.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sofya_cli::{Hop, Order};
use sofya_panes::{List, Pane, Splits, Spot, Start, Windows, check_session, free_session, name_after, without_damaged};
use sofya_wire::{Status, VERSIONS};

use crate::{
    Outcome,
    calls::{self, Heard},
    far::{self, Bare, Courier, Does, Far, Known, Load, Page, Pipe, Told, Verdict, machine_of},
    link::{Link, News, Shared},
    missing::Prompt,
    sessions::{self, Named, SpawnRequest, folder_in_sight},
    visits::Visits,
};

/// The shells of the list, and which of them show together, as they were at one moment.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    pub panes: Vec<Pane>,
    pub splits: Splits,
}

impl Listed {
    pub fn windows(&self) -> Windows<'_> {
        Windows::of(&self.panes, &self.splits)
    }

    pub fn pane(&self, number: u32) -> Option<&Pane> {
        self.panes.iter().find(|pane| pane.number == number)
    }

    pub fn has(&self, number: u32) -> bool {
        self.pane(number).is_some()
    }

    /// Whether nothing wakes when somebody goes to the window of this pane: it shows all its shells, and wakes those
    /// that sleep. One that the list doesn't have is asked alone.
    pub fn is_all_awake(&self, pane: u32, is_awake: impl Fn(u32) -> bool) -> bool {
        let windows = self.windows();
        let Some(window) = windows.of_pane(pane) else { return is_awake(pane) };
        window.panes().all(|shell| is_awake(shell.number))
    }
}

/// Each of them alone.
impl From<Vec<Pane>> for Listed {
    fn from(panes: Vec<Pane>) -> Self {
        Self { panes, splits: Splits::default() }
    }
}

/// See `Shells::split_off`.
pub struct SplitOff {
    pane: u32,
    all: Arc<Mutex<HashSet<u32>>>,
}

impl Drop for SplitOff {
    fn drop(&mut self) {
        lock(&self.all).remove(&self.pane);
    }
}

#[derive(Clone)]
pub struct Shells {
    here: List,
    /// None for a program that only shows what is on this machine.
    far: Option<Far>,
    /// The last status of each shell of this machine that is followed.
    said: Arc<Mutex<HashMap<u32, Status>>>,
    /// The connections to servers that were just started here, each until its pane has a link, which takes it. Without
    /// one a server gives up on a window that takes too long to open.
    starts: Arc<Mutex<HashMap<u32, UnixStream>>>,
    visits: Arc<Mutex<Visits>>,
    /// The panes of this machine that are being closed out of a split window. They end, or go on as a window of their
    /// own, and show nowhere until that's known.
    split_off: Arc<Mutex<HashSet<u32>>>,
    /// The orders to other machines that change where something is. The window already shows it there, and nobody waits
    /// for the answer.
    moves: Arc<Mutex<HashSet<u64>>>,
    /// When somebody last went to a pane in this app, on any machine, in milliseconds since 1970.
    visited: Arc<AtomicU64>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl From<List> for Shells {
    fn from(here: List) -> Self {
        Self {
            here,
            far: None,
            said: Arc::default(),
            starts: Arc::default(),
            visits: Arc::default(),
            split_off: Arc::default(),
            moves: Arc::default(),
            visited: Arc::default(),
        }
    }
}

impl Shells {
    /// Fails if the other machines can't be read: the app would show none of their tabs, and then save that there are
    /// none.
    ///
    /// # Errors
    /// When the list, or what is known of the other machines, can't be read.
    pub fn new(here: List, tell: impl Fn(Told) + Send + Sync + 'static) -> io::Result<Self> {
        let far = Far::new(&here, tell)?;
        let visited = here.read()?.into_iter().map(|pane| pane.visited);
        let visited = visited.chain([far.last_visit()]).max().unwrap_or(0);
        Ok(Self { far: Some(far), visited: Arc::new(visited.into()), ..here.into() })
    }

    /// The time to note for a visit now, in milliseconds since 1970. It's always later than all before, even if the
    /// clock went back.
    fn now(&self) -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_millis());
        let now = u64::try_from(now).unwrap_or(u64::MAX);
        let before = self.visited.try_update(Relaxed, Relaxed, |last| Some(now.max(last.saturating_add(1))));
        now.max(before.unwrap_or(0).saturating_add(1))
    }

    pub const fn here(&self) -> &List {
        &self.here
    }

    fn far(&self) -> Outcome<&Far> {
        self.far.as_ref().ok_or_else(|| "no other machine can be shown".into())
    }

    /// Sends this to the machine of the pane. None if it's this machine.
    fn order(&self, pane: u32, order: impl FnOnce(u32) -> Order) -> Option<io::Result<()>> {
        machine_of(pane)?;
        let sent = self.far().and_then(|far| far.order(pane, order(far::number(pane))));
        Some(sent.map(drop).map_err(|error| io::Error::other(error.to_string())))
    }

    /// The same, for what the user moves. See `was_a_move`.
    fn move_there(&self, pane: u32, order: impl FnOnce(u32) -> Order) -> Option<io::Result<()>> {
        machine_of(pane)?;
        let sent = self.ask(pane, order).map_err(|error| io::Error::other(error.to_string()));
        Some(sent.map(|id| {
            lock(&self.moves).insert(id);
        }))
    }

    /// Whether this answer is to something that the user moved. It's so only once.
    pub fn was_a_move(&self, id: u64) -> bool {
        lock(&self.moves).remove(&id)
    }

    /// The same, for a caller that waits for the answer. That is a `Told::Answered` with this number.
    pub fn ask(&self, pane: u32, order: impl FnOnce(u32) -> Order) -> Outcome<u64> {
        self.far()?.order(pane, order(far::number(pane)))
    }

    pub fn closing(&self, pane: u32) -> Option<u64> {
        self.far.as_ref()?.closing(pane)
    }

    pub fn went(&self, way: &[Hop]) -> bool {
        self.far.as_ref().is_some_and(|far| far.went(way))
    }

    pub fn visit_machine(&self, way: Vec<Hop>) -> Outcome<u64> {
        Ok(self.far()?.visit(way))
    }

    pub fn look_at(&self, way: Vec<Hop>, prompt: Option<Prompt>) -> Outcome<u64> {
        Ok(self.far()?.look_at(way, prompt))
    }

    pub fn bring(&self, bare: Bare) -> Outcome<u64> {
        Ok(self.far()?.bring(bare))
    }

    /// Tells each machine, this one too, which of its panes have a tab, so that nobody ends them, and which are
    /// `covered`.
    pub fn tell_tabs(&self, windows: &HashSet<u32>, covered: &HashSet<u32>) {
        let here: BTreeSet<_> = windows.iter().copied().filter(|pane| machine_of(*pane).is_none()).collect();
        if let Err(error) = self.here.machine().and_then(|machine| self.here.note_tabs(&machine, &here)) {
            eprintln!("which windows have a tab is not written down: {error}");
        }
        self.far.iter().for_each(|far| far.tell_tabs(windows, covered));
    }

    /// Lists the panes of no machines but these, without following them yet.
    pub fn list_only(&self, machines: &HashSet<u32>) {
        self.far.iter().for_each(|far| far.list_only(machines));
    }

    /// Lists the panes of these machines too, for whoever reads what was written down of tabs that may be theirs.
    pub fn list_too(&self, machines: &HashSet<u32>) {
        self.far.iter().for_each(|far| far.list_too(machines));
    }

    /// Follows only these machines.
    pub fn keep(&self, machines: &HashSet<u32>) {
        self.far.iter().for_each(|far| far.keep(machines));
    }

    pub fn expect(&self, machine: u32, is_expected: bool) {
        self.far.iter().for_each(|far| far.expect(machine, is_expected));
    }

    /// How to get to the machine of this pane. None if it's this one.
    pub fn way(&self, pane: u32) -> Option<Vec<Hop>> {
        self.far.as_ref()?.way(pane)
    }

    pub fn last_of(&self, machine: u32, free: impl Fn(&Pane) -> bool) -> Option<u32> {
        self.far.as_ref()?.last(machine, free)
    }

    pub fn cover(&self, pane: u32, is_covered: bool) -> io::Result<()> {
        let sent = self.order(pane, |pane| Order::Cover(pane, is_covered));
        sent.unwrap_or_else(|| sofya_cli::cover(&self.here, pane, is_covered))
    }

    /// What its machine said of this pane. None if it's on this one.
    pub fn known(&self, pane: u32) -> Option<Known> {
        self.far.as_ref()?.known(pane)
    }

    pub fn details(&self) -> Vec<(u32, Option<Does>)> {
        self.far.as_ref().map_or_default(Far::details)
    }

    pub fn take_words(&self) -> Vec<(u32, String)> {
        self.far.as_ref().map_or_default(Far::take_words)
    }

    pub fn read(&self) -> io::Result<Listed> {
        let Listed { panes, splits } = self.read_all()?;
        Ok(Listed { panes: without_damaged(panes), splits })
    }

    /// The panes of this machine, with visits that aren't in the list yet.
    pub fn read_here(&self) -> io::Result<Vec<Pane>> {
        let visits = lock(&self.visits).clone(); // first, or they may be written to the list in between
        let mut panes = self.here.read()?;
        visits.tell(&mut panes);
        let split_off = lock(&self.split_off);
        panes.retain(|pane| !split_off.contains(&pane.number));
        drop(split_off);
        Ok(panes)
    }

    /// The same, with those that can't be read.
    pub fn read_all(&self) -> io::Result<Listed> {
        let visits = lock(&self.visits).clone(); // first, as in `read_here`
        let (mut panes, mut splits) = self.here.read_windows()?;
        visits.tell(&mut panes);
        let split_off = lock(&self.split_off);
        panes.retain(|pane| !split_off.contains(&pane.number));
        drop(split_off);
        panes.extend(self.far.iter().flat_map(Far::panes));
        self.far.iter().for_each(|far| far.take_splits(&mut splits));
        Ok(Listed { panes, splits })
    }

    pub fn without_waiting(&self) -> Self {
        Self { here: self.here.without_waiting(), ..self.clone() }
    }

    /// A pane of this machine counts as awake while that isn't known: see `List::is_awake`.
    pub fn is_awake(&self, pane: u32) -> bool {
        match machine_of(pane) {
            None => self.here.is_awake(pane),
            Some(_) => self.known(pane).is_some_and(|known| known.awake),
        }
    }

    /// Whether somebody who wakes nothing may go to a pane. `shown` is what a tab says of it, if one has it.
    ///
    /// A tab knows first that its window woke. That it sleeps it knows only when its link closes, and a command puts a
    /// window to sleep behind it: then the list, which asks the server, is the first to know. So on this machine both
    /// have to say that it's awake. Of another machine the list has only what that one said last, which comes after
    /// its tab knows.
    pub fn is_awake_for_a_visit(&self, pane: u32, shown: Option<bool>) -> bool {
        both_say_awake(shown, machine_of(pane).is_none(), || self.is_awake(pane))
    }

    /// Whether a pane that wasn't in the list has ended: see `List::is_gone`. For another machine, only what it said
    /// last is known.
    pub fn is_gone(&self, pane: u32) -> bool {
        machine_of(pane).is_some() || lock(&self.split_off).contains(&pane) || self.here.is_gone(pane)
    }

    /// Hides a pane of this machine that is being closed out of a split window, until the result is dropped.
    pub fn split_off(&self, pane: u32) -> SplitOff {
        lock(&self.split_off).insert(pane);
        SplitOff { pane, all: Arc::clone(&self.split_off) }
    }

    /// Closes a pane of a split window on another machine.
    pub fn close_split_there(&self, pane: u32) -> Outcome<()> {
        self.far()?.close_split(pane).map(drop)
    }

    /// See `List::close_window`. Another machine does it by itself.
    pub fn close_window_there(&self, pane: u32, asleep_too: bool) -> Outcome<()> {
        self.ask(pane, |pane| Order::CloseWindow(pane, asleep_too)).map(drop)
    }

    pub fn is_there(&self, pane: u32) -> bool {
        self.far.as_ref().is_some_and(|far| far.is_there(pane))
    }

    /// Whether the panel lists this pane, which is taken for granted of one on this machine.
    pub fn lists(&self, pane: u32) -> bool {
        machine_of(pane).is_none() || self.far.as_ref().is_some_and(|far| far.lists(pane))
    }

    /// Notes that somebody is in this pane now, as soon as the list is free, and returns the time. Not if its machine
    /// can't be reached. Another machine is told too, for its other users, but this app only trusts its own notes: see
    /// `Far::note_visit`.
    pub fn visit(&self, pane: u32) -> Option<u64> {
        if self.known(pane).is_some_and(|known| known.trouble.is_some()) {
            return None;
        }
        let at = self.now();
        match self.order(pane, Order::Visit) {
            Some(Ok(())) => self.far.iter().for_each(|far| far.note_visit(pane, at)),
            Some(Err(error)) => {
                eprintln!("that somebody was in %{pane} is not written down: {error}");
                return None;
            }
            None => {
                lock(&self.visits).add(pane, UNIX_EPOCH + Duration::from_millis(at));
                self.write_visits();
            }
        }
        Some(at)
    }

    /// Saves what is known of the other machines, as the app quits.
    pub fn save_far(&self) {
        self.far.iter().for_each(Far::save_now);
    }

    /// Writes waiting visits to the list, if it's time.
    pub fn write_visits(&self) {
        let written = lock(&self.visits).write(&self.here);
        if let Err(error) = written {
            eprintln!("where somebody was is not written down: {error}");
        }
    }

    /// When to do that.
    pub fn visits_due(&self) -> Option<Instant> {
        lock(&self.visits).due()
    }

    pub fn name_window(&self, pane: u32, name: &str) -> io::Result<bool> {
        if let Some(sent) = self.order(pane, |pane| Order::NameWindow(pane, name.into())) {
            let listed = self.read()?;
            let windows = listed.windows();
            for pane in windows.of_pane(pane).iter().flat_map(|window| window.panes()) {
                self.far.iter().for_each(|far| far.note(pane.number, |pane| pane.name = name.into()));
            }
            return sent.map(|()| true);
        }
        self.here.name_window(pane, name)
    }

    /// Names the session of this pane, or removes its name if this is empty. Returns what is wrong with the name.
    pub fn name_session(&self, pane: &Pane, name: &str) -> io::Result<Option<&'static str>> {
        let old = &pane.session;
        let new = far::session_like(pane.number, name);
        if machine_of(pane.number).is_none() && new != *old {
            self.here.free_name(name)?;
        }
        let Listed { panes, .. } = self.read()?;
        let taken = new != *old && panes.iter().any(|pane| pane.session == new && !pane.is_unnamed());
        if let Some(sent) = self.order(pane.number, |pane| Order::NameSession(pane, name.into())) {
            if taken || !name.is_empty() && check_session(name).is_err() {
                return Ok(Some(if taken { "taken" } else { "not a name" }));
            }
            return sent.map(|()| None);
        }
        if name.is_empty() {
            let others: Vec<_> = panes.into_iter().filter(|pane| pane.session != *old).collect();
            let automatic = free_session(&name_after(pane.folder.as_deref()), &others);
            return Ok(self.here.unname_session(old, &automatic)?.err().map(|_| "taken"));
        }
        let taken = new != *old && panes.iter().any(|pane| pane.session == new);
        Ok(self.here.rename_session(old, name)?.err().map(|_| if taken { "taken" } else { "not a name" }))
    }

    pub fn swap(&self, one: u32, other: u32) -> io::Result<()> {
        let sent = self.move_there(one, |one| Order::Swap(one, far::number(other)));
        sent.unwrap_or_else(|| self.here.swap(one, other).map(drop))
    }

    pub fn move_after(&self, pane: u32, left: &[u32]) -> io::Result<()> {
        let sent =
            self.move_there(pane, |pane| Order::MoveAfter(pane, left.iter().copied().map(far::number).collect()));
        sent.unwrap_or_else(|| self.here.move_after(pane, left).map(drop))
    }

    /// See `List::join`.
    pub fn join(&self, pane: u32, spot: Spot) -> io::Result<()> {
        let sent = self.move_there(pane, |pane| Order::Join(pane, spot.renumbered(far::number)));
        sent.unwrap_or_else(|| {
            self.here.set_splits_aside()?;
            self.here.join(pane, spot)?.map_err(io::Error::other)
        })
    }

    /// See `List::exchange`.
    pub fn exchange(&self, one: u32, other: u32) -> io::Result<()> {
        let sent = self.move_there(one, |one| Order::Exchange(one, far::number(other)));
        sent.unwrap_or_else(|| self.here.exchange(one, other)?.map_err(io::Error::other))
    }

    /// See `List::share`.
    pub fn share(&self, [one, other]: [u32; 2], share: f64) -> io::Result<()> {
        let sent = self.move_there(one, |one| Order::Share(one, far::number(other), share));
        sent.unwrap_or_else(|| self.here.share(one, other, share)?.map_err(io::Error::other))
    }

    /// See `sessions::folder_in_sight`. None if it's on another machine.
    pub fn folder_in_sight(&self, pane: &Pane) -> Option<PathBuf> {
        machine_of(pane.number).is_none().then(|| folder_in_sight(&self.here, pane)).flatten()
    }

    /// The folder of its shell. None if it's on another machine, where the path is of no use here.
    pub fn folder_of(&self, pane: &Pane) -> Option<PathBuf> {
        machine_of(pane.number).is_none().then(|| self.here.folder_of(pane)).flatten()
    }

    /// Follows the agent in this pane, which has to be on this machine: see `calls::follow`.
    pub fn follow(&self, pane: u32, tell: impl Fn(Option<Heard>) + Send + 'static) -> io::Result<bool> {
        let said = Arc::clone(&self.said);
        let keep = move |status| match status {
            Some(status) => drop(lock(&said).insert(pane, status)),
            None => drop(lock(&said).remove(&pane)),
        };
        calls::follow(&self.here, pane, keep, tell)
    }

    /// The last status of a shell, if there was one. This asks no server.
    pub fn status(&self, pane: u32) -> Option<Status> {
        if machine_of(pane).is_some() { self.known(pane)?.status } else { lock(&self.said).get(&pane).cloned() }
    }

    /// Asks a server of this machine for the status, and waits this long.
    pub fn status_within(&self, pane: u32, patience: Duration) -> Option<Status> {
        machine_of(pane).is_none().then(|| self.here.status_within(pane, patience).ok()).flatten().flatten()
    }

    /// Whether it's awake and no window shows it, such as `sofya attach` in some terminal, where somebody may be
    /// typing. The server is asked only if it last said that it's shown, since a tab of this app may have just left it.
    /// Another machine can't be asked, and what it said last may be about that tab, so its panes count as free.
    pub fn is_free(&self, pane: u32) -> bool {
        const MOMENT: Duration = Duration::from_millis(200);
        let is_shown = |status: Option<Status>| status.is_some_and(|status| status.shown);
        let is_elsewhere = || is_shown(self.status(pane)) && is_shown(self.status_within(pane, MOMENT));
        self.is_awake(pane) && !is_elsewhere()
    }

    /// See `List::is_new`. Not known for another machine.
    pub fn is_new(&self, pane: u32) -> bool {
        machine_of(pane).is_none() && self.here.is_new(pane)
    }

    /// Starts a server for this pane. On another machine the connection does that. Fails at once if there's a server
    /// that accepts nobody.
    pub fn start(&self, pane: &Pane) -> Outcome<()> {
        if machine_of(pane.number).is_none() && self.here.knock(pane.number)?.is_none() {
            let server = self.here.start(pane, Start { command: pane.runs(), ..Start::default() })?;
            self.keep_start(pane.number, server);
        }
        Ok(())
    }

    /// See `sessions::begin`. Its server waits until its window comes, or `let_go_of_starts`.
    pub fn begin(&self, request: SpawnRequest, named: Named) -> Outcome<Pane> {
        let (pane, server) = sessions::begin(&self.here, request, named)?;
        self.keep_start(pane.number, server);
        Ok(pane)
    }

    pub(crate) fn keep_start(&self, pane: u32, server: UnixStream) {
        lock(&self.starts).insert(pane, server);
    }

    /// Lets go of the servers that got no window, as when it failed to open. They would wait for ever.
    pub fn let_go_of_starts(&self) {
        lock(&self.starts).clear();
    }

    /// See `List::complaint`. Empty for another machine, which keeps it there.
    pub fn complaint(&self, pane: u32) -> String {
        if machine_of(pane).is_some() { String::new() } else { self.here.complaint(pane) }
    }

    /// Connects to the shell of this pane. None if it sleeps, or if it's on another machine and nobody `goes` there,
    /// since what is known of it comes without that.
    pub fn link(
        &self,
        pane: u32,
        goes: bool,
        frame: &Shared,
        tell: impl Fn(News) + Send + 'static,
    ) -> Outcome<Option<Link>> {
        if machine_of(pane).is_some() {
            return if goes { self.link_far(pane, frame, tell).map(Some) } else { Ok(None) };
        }
        let started = lock(&self.starts).remove(&pane);
        let Some(stream) = started.map_or_else(|| self.here.knock(pane), |stream| Ok(Some(stream)))? else {
            return Ok(None);
        };
        let Some(version) = self.here.version(pane)? else {
            let end = self.here.how_to_end(pane)?;
            let end = end.map_or_default(|end| format!(". To end it, and what runs in it: {end}"));
            return Err(format!("it's from another version of Sofya{end}").into());
        };
        Link::open(stream, version, frame, tell).map(Some)
    }

    fn link_far(&self, pane: u32, frame: &Shared, tell: impl Fn(News) + Send + 'static) -> Outcome<Link> {
        let Pipe { stream, verdict } = self.far()?.open(pane)?;
        let tell = move |news| {
            let is_over = matches!(news, News::Over(_));
            // Waits here for the ssh, even of a closed tab, which may take long. Nobody waits for this thread.
            let news = match is_over.then(|| verdict.recv()) {
                Some(Ok(Verdict::Cut(said))) => News::Cut(said),
                Some(Ok(Verdict::Refused(why))) => News::Over(Err(why)),
                _ => news,
            };
            tell(news);
        };
        Link::open(stream, *VERSIONS.end(), frame, tell)
    }

    pub fn send_files(
        &self,
        pane: u32,
        loads: Vec<Load>,
        tell: impl FnOnce(Result<Vec<String>, String>) + Send + 'static,
    ) -> Outcome<Courier> {
        self.far()?.send(pane, loads, tell)
    }

    pub fn open_page(&self, pane: u32, wanted: Page, tell: impl FnOnce(String) + Send + 'static) -> Outcome<()> {
        self.far()?.open_page(pane, wanted, tell)
    }

    pub fn hurry(&self, pane: u32) {
        self.far.iter().for_each(|far| far.hurry(pane));
    }

    pub fn look_again(&self) {
        self.far.iter().for_each(Far::look_again);
    }

    /// See `List::close_plain`. Another machine does all of it by itself.
    pub fn close_plain(&self, pane: u32) -> io::Result<bool> {
        self.order(pane, Order::Close).map_or_else(|| self.here.close_plain(pane), |sent| sent.map(|()| true))
    }

    /// See `List::end_plain`. Another machine does it by itself.
    pub fn end_plain(&self, pane: u32) -> io::Result<bool> {
        self.order(pane, Order::LetGo).map_or_else(|| self.here.end_plain(pane), |sent| sent.map(|()| true))
    }
}

/// See `Shells::is_awake_for_a_visit`. The list is asked only where its word counts: that may be a knock at a server.
fn both_say_awake(shown: Option<bool>, is_here: bool, listed: impl FnOnce() -> bool) -> bool {
    match shown {
        None => listed(),
        Some(awake) => awake && (!is_here || listed()),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use sofya_panes::List;

    use super::{Far, Shells, both_say_awake};

    #[test]
    fn a_pane_of_this_machine_is_awake_for_a_visit_only_if_its_tab_and_the_list_both_say_so() {
        let asked = Cell::new(0);
        let says = |shown, is_here, listed| {
            both_say_awake(shown, is_here, || {
                asked.set(asked.get() + 1);
                listed
            })
        };
        for is_here in [true, false] {
            assert!(says(None, is_here, true) && !says(None, is_here, false), "no tab has it, so the list says");
            assert!(!says(Some(false), is_here, true), "its tab heard that it sleeps");
        }
        assert_eq!(asked.take(), 4, "and then nobody has to ask the list, which may knock at a server");
        assert!(says(Some(true), true, true));
        assert!(!says(Some(true), true, false), "a command put it to sleep, and its tab hasn't heard");
        assert_eq!(asked.take(), 2);
        assert!(says(Some(true), false, false), "another machine says a moment later that it woke");
        assert_eq!(asked.take(), 0);
    }

    /// Which of the two a pane is of is asked of its number.
    #[test]
    fn the_list_of_this_machine_is_asked_and_the_last_word_of_another_is_not() {
        let state = std::env::temp_dir().join(format!("sofya-awake-{}", std::process::id()));
        let shells = Shells::from(List::at(&state).unwrap());
        let there = Far::pane(1, 1);
        // No server is anywhere, and nothing is known of another machine: both lists say that it sleeps.
        assert!(!shells.is_awake(1) && !shells.is_awake(there));
        assert!(!shells.is_awake_for_a_visit(1, Some(true)), "here the list counts");
        assert!(shells.is_awake_for_a_visit(there, Some(true)), "and there its tab says");
        assert!(!shells.is_awake_for_a_visit(there, None), "unless no tab has it");
        std::fs::remove_dir_all(&state).unwrap();
    }
}
