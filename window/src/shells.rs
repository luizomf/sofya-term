//! All the shells that the app shows: those of the list of this machine, and those of the other machines that have a tab.
//! What the app does to one it does here, by its number, and this knows which machine is to do it.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sofya_cli::{Hop, Order};
use sofya_panes::{List, Pane, Start, check_session, free_session, name_after};
use sofya_wire::{Status, VERSIONS};

use crate::{
    Outcome,
    calls::{self, Heard},
    far::{self, Bare, Courier, Does, Far, Known, Load, Page, Pipe, Told, Verdict, machine_of},
    link::{Link, News, Shared},
    missing::Prompt,
    sessions::folder_in_sight,
    visits::Visits,
};

#[derive(Clone)]
pub struct Shells {
    here: List,
    /// None for who only shows what's here.
    far: Option<Far>,
    /// How each shell of this machine that somebody follows is, as its server said last.
    said: Arc<Mutex<HashMap<u32, Status>>>,
    visits: Arc<Mutex<Visits>>,
    /// When somebody last went to a window in this app, of any machine, in milliseconds since 1970.
    visited: Arc<AtomicU64>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl From<List> for Shells {
    fn from(here: List) -> Self {
        Self { here, far: None, said: Arc::default(), visits: Arc::default(), visited: Arc::default() }
    }
}

impl Shells {
    /// Without the other machines nobody would know which tabs were of them, and the app would write down that there are none.
    ///
    /// # Errors
    /// When what's known of them can't be read, or the list.
    pub fn new(here: List, tell: impl Fn(Told) + Send + Sync + 'static) -> io::Result<Self> {
        let far = Far::new(&here, tell)?;
        let visited = here.read()?.into_iter().map(|pane| pane.visited);
        let visited = visited.chain([far.last_visit()]).max().unwrap_or(0);
        Ok(Self { far: Some(far), visited: Arc::new(visited.into()), ..here.into() })
    }

    /// When somebody goes to a window now, in milliseconds since 1970: later than any time before, for the windows of every
    /// machine, though the clock went back.
    fn now(&self) -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_millis());
        let now = u64::try_from(now).unwrap_or(u64::MAX);
        let before = self.visited.try_update(Relaxed, Relaxed, |last| Some(now.max(last.saturating_add(1))));
        now.max(before.unwrap_or(0).saturating_add(1))
    }

    /// Those of this machine.
    pub const fn here(&self) -> &List {
        &self.here
    }

    fn far(&self) -> Outcome<&Far> {
        self.far.as_ref().ok_or_else(|| "no other machine can be shown".into())
    }

    /// Has the machine of this one do this, if it's another. None if it's this one.
    fn order(&self, pane: u32, order: impl FnOnce(u32) -> Order) -> Option<io::Result<()>> {
        machine_of(pane)?;
        let sent = self.far().and_then(|far| far.order(pane, order(far::number(pane))));
        Some(sent.map(drop).map_err(|error| io::Error::other(error.to_string())))
    }

    /// The same, for who waits for how it went: that comes with this number, in a `Told::Answered`.
    pub fn ask(&self, pane: u32, order: impl FnOnce(u32) -> Order) -> Outcome<u64> {
        self.far()?.order(pane, order(far::number(pane)))
    }

    /// See `Far::closing`.
    pub fn closing(&self, pane: u32) -> Option<u64> {
        self.far.as_ref()?.closing(pane)
    }

    /// Whether a tab was of a machine at the end of this way before.
    pub fn went(&self, way: &[Hop]) -> bool {
        self.far.as_ref().is_some_and(|far| far.went(way))
    }

    /// Goes to a machine: see `Far::visit`.
    pub fn visit_machine(&self, way: Vec<Hop>) -> Outcome<u64> {
        Ok(self.far()?.visit(way))
    }

    /// The same for one where the shell found no Sofya, at this prompt.
    pub fn look_at(&self, way: Vec<Hop>, prompt: Option<Prompt>) -> Outcome<u64> {
        Ok(self.far()?.look_at(way, prompt))
    }

    /// Puts Sofya on this machine, and then goes there, as `visit_machine`.
    pub fn bring(&self, bare: Bare) -> Outcome<u64> {
        Ok(self.far()?.bring(bare))
    }

    /// Has each machine, this one too, know which of its windows have a tab, so that nobody ends one, and which are `covered`.
    pub fn tell_tabs(&self, windows: &HashSet<u32>, covered: &HashSet<u32>) {
        let here: BTreeSet<_> = windows.iter().copied().filter(|pane| machine_of(*pane).is_none()).collect();
        if let Err(error) = self.here.machine().and_then(|machine| self.here.note_tabs(&machine, &here)) {
            eprintln!("which windows have a tab is not written down: {error}");
        }
        self.far.iter().for_each(|far| far.tell_tabs(windows, covered));
    }

    /// Only these of the other machines are used.
    pub fn keep(&self, machines: &HashSet<u32>) {
        self.far.iter().for_each(|far| far.keep(machines));
    }

    /// A tab of this machine is about to come, or won't.
    pub fn expect(&self, machine: u32, is_expected: bool) {
        self.far.iter().for_each(|far| far.expect(machine, is_expected));
    }

    /// How to get to the machine of this one, if it's another.
    pub fn way(&self, pane: u32) -> Option<Vec<Hop>> {
        self.far.as_ref()?.way(pane)
    }

    /// See `Far::last`.
    pub fn last_of(&self, machine: u32, free: impl Fn(&Pane) -> bool) -> Option<u32> {
        self.far.as_ref()?.last(machine, free)
    }

    /// See `List::cover`.
    pub fn cover(&self, pane: u32, is_covered: bool) -> io::Result<()> {
        let sent = self.order(pane, |pane| Order::Cover(pane, is_covered));
        sent.unwrap_or_else(|| sofya_cli::cover(&self.here, pane, is_covered))
    }

    /// Of the machine of this one, how it is there. None if it's here.
    pub fn known(&self, pane: u32) -> Option<Known> {
        self.far.as_ref()?.known(pane)
    }

    /// What the windows of the other machines do: see `Far::details`.
    pub fn details(&self) -> Vec<(u32, Option<Does>)> {
        self.far.as_ref().map_or_default(Far::details)
    }

    /// What programs there had to say: see `Far::take_words`.
    pub fn take_words(&self) -> Vec<(u32, String)> {
        self.far.as_ref().map_or_default(Far::take_words)
    }

    pub fn read(&self) -> io::Result<Vec<Pane>> {
        self.read_here().map(|panes| self.with_far(panes))
    }

    /// Those of this machine, and where somebody was in them though the list has yet to say so.
    pub fn read_here(&self) -> io::Result<Vec<Pane>> {
        let visits = lock(&self.visits).clone(); // before, or they may be written down between the two
        let mut panes = self.here.read()?;
        visits.tell(&mut panes);
        Ok(panes)
    }

    /// See `List::read_all`.
    pub fn read_all(&self) -> io::Result<Vec<Pane>> {
        let visits = lock(&self.visits).clone(); // as in `read_here`
        let mut panes = self.here.read_all()?;
        visits.tell(&mut panes);
        Ok(self.with_far(panes))
    }

    fn with_far(&self, mut panes: Vec<Pane>) -> Vec<Pane> {
        panes.extend(self.far.iter().flat_map(Far::panes));
        panes
    }

    pub fn without_waiting(&self) -> Self {
        Self { here: self.here.without_waiting(), ..self.clone() }
    }

    /// One of here counts as awake while nobody can tell: see `List::is_awake`.
    pub fn is_awake(&self, pane: u32) -> bool {
        match machine_of(pane) {
            None => self.here.is_awake(pane),
            Some(_) => self.known(pane).is_some_and(|known| known.awake),
        }
    }

    /// Whether one that isn't in what was read ended: see `List::is_gone`. What another machine said last is all that there is.
    pub fn is_gone(&self, pane: u32) -> bool {
        machine_of(pane).is_some() || self.here.is_gone(pane)
    }

    /// Whether the machine of this one still says that it has it.
    pub fn is_there(&self, pane: u32) -> bool {
        self.far.as_ref().is_some_and(|far| far.is_there(pane))
    }

    /// Notes that somebody is in this one now, as soon as nobody else changes the list. With no way to its machine nobody is.
    /// Another machine hears of it too, for who goes there from elsewhere, and when that was is kept here: see `Far::note_visit`.
    pub fn visit(&self, pane: u32) {
        if self.known(pane).is_some_and(|known| known.trouble.is_some()) {
            return;
        }
        match self.order(pane, Order::Visit) {
            Some(Ok(())) => self.far.iter().for_each(|far| far.note_visit(pane, self.now())),
            Some(Err(error)) => eprintln!("that somebody was in %{pane} is not written down: {error}"),
            None => {
                lock(&self.visits).add(pane, UNIX_EPOCH + Duration::from_millis(self.now()));
                self.write_visits();
            }
        }
    }

    /// Writes down what's known of the other machines and waits for it, as the app leaves.
    pub fn save_far(&self) {
        self.far.iter().for_each(Far::save_now);
    }

    /// Writes down where somebody was, if that waits and it's time.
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
            self.far.iter().for_each(|far| far.note(pane, |pane| pane.name = name.into()));
            return sent.map(|()| true);
        }
        self.here.edit(pane, |pane| pane.name = name.into())
    }

    /// Gives a name to the session of this window, or takes the one that it has if this one is empty. Returns what's wrong
    /// with it.
    pub fn name_session(&self, pane: &Pane, name: &str) -> io::Result<Option<&'static str>> {
        let old = &pane.session;
        let new = far::session_like(pane.number, name);
        if machine_of(pane.number).is_none() && new != *old {
            self.here.free_name(name)?;
        }
        let panes = self.read()?;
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
        let sent = self.order(one, |one| Order::Swap(one, far::number(other)));
        sent.unwrap_or_else(|| self.here.swap(one, other).map(drop))
    }

    pub fn move_after(&self, pane: u32, left: &[u32]) -> io::Result<()> {
        let sent = self.order(pane, |pane| Order::MoveAfter(pane, left.iter().copied().map(far::number).collect()));
        sent.unwrap_or_else(|| self.here.move_after(pane, left).map(drop))
    }

    /// See `sessions::folder_in_sight`. None if it's on another machine, as below.
    pub fn folder_in_sight(&self, pane: &Pane) -> Option<PathBuf> {
        machine_of(pane.number).is_none().then(|| folder_in_sight(&self.here, pane)).flatten()
    }

    /// Where the shell of this one is. None if it's on another machine, where the folder is no use here.
    pub fn folder_of(&self, pane: &Pane) -> Option<PathBuf> {
        machine_of(pane.number).is_none().then(|| self.here.folder_of(pane)).flatten()
    }

    /// Has a thread hear of this one, which is here: see `calls::follow`.
    pub fn follow(&self, pane: u32, tell: impl Fn(Option<Heard>) + Send + 'static) -> io::Result<bool> {
        let said = Arc::clone(&self.said);
        let keep = move |status| match status {
            Some(status) => drop(lock(&said).insert(pane, status)),
            None => drop(lock(&said).remove(&pane)),
        };
        calls::follow(&self.here, pane, keep, tell)
    }

    /// How a shell is, as it said last. None while nobody knows. This asks nobody.
    pub fn status(&self, pane: u32) -> Option<Status> {
        if machine_of(pane).is_some() { self.known(pane)?.status } else { lock(&self.said).get(&pane).cloned() }
    }

    /// How a shell here is, if it says so in time.
    pub fn status_within(&self, pane: u32, patience: Duration) -> Option<Status> {
        machine_of(pane).is_none().then(|| self.here.status_within(pane, patience).ok()).flatten().flatten()
    }

    /// Whether it's awake, and no window shows it, such as `sofya attach` in some terminal where somebody may be typing. It's asked
    /// only when it last said that one does, since a tab here may have just left it. One of another machine can't be asked, and what
    /// it said last may be of that tab, so it counts as free.
    pub fn is_free(&self, pane: u32) -> bool {
        const MOMENT: Duration = Duration::from_millis(200);
        let is_shown = |status: Option<Status>| status.is_some_and(|status| status.shown);
        let is_elsewhere = || is_shown(self.status(pane)) && is_shown(self.status_within(pane, MOMENT));
        self.is_awake(pane) && !is_elsewhere()
    }

    /// See `List::is_new`. Nobody knows that of one on another machine.
    pub fn is_new(&self, pane: u32) -> bool {
        machine_of(pane).is_none() && self.here.is_new(pane)
    }

    /// Has a server for this one. On another machine that's for the way to it. It fails at once if there's one that lets nobody
    /// in.
    pub fn start(&self, pane: &Pane) -> Outcome<()> {
        if machine_of(pane.number).is_none() && self.here.knock(pane.number)?.is_none() {
            self.here.start(pane, Start { command: pane.runs(), ..Start::default() })?;
        }
        Ok(())
    }

    /// A link to the shell of this one. None if it sleeps, or if it's on another machine and nobody `goes` there: what's
    /// known of it comes without one.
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
        let Some(stream) = self.here.knock(pane)? else { return Ok(None) };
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
            // Of a tab that closed too, whose ssh may take long: nobody waits for this thread.
            let news = match is_over.then(|| verdict.recv()) {
                Some(Ok(Verdict::Cut(said))) => News::Cut(said),
                Some(Ok(Verdict::Refused(why))) => News::Over(Err(why)),
                _ => news,
            };
            tell(news);
        };
        Link::open(stream, *VERSIONS.end(), frame, tell)
    }

    /// See `Far::send`.
    pub fn send_files(
        &self,
        pane: u32,
        loads: Vec<Load>,
        tell: impl FnOnce(Result<Vec<String>, String>) + Send + 'static,
    ) -> Outcome<Courier> {
        self.far()?.send(pane, loads, tell)
    }

    /// See `Far::open_page`.
    pub fn open_page(&self, pane: u32, wanted: Page, tell: impl FnOnce(String) + Send + 'static) -> Outcome<()> {
        self.far()?.open_page(pane, wanted, tell)
    }

    /// Wants to know at once if there's a way to the machine of this one.
    pub fn hurry(&self, pane: u32) {
        self.far.iter().for_each(|far| far.hurry(pane));
    }

    pub fn look_again(&self) {
        self.far.iter().for_each(Far::look_again);
    }

    /// See `List::close_plain`, whose answer this is too. Another machine does all of it by itself.
    pub fn close_plain(&self, pane: u32) -> io::Result<bool> {
        self.order(pane, Order::Close).map_or_else(|| self.here.close_plain(pane), |sent| sent.map(|()| true))
    }

    /// See `List::end_plain`. The same.
    pub fn end_plain(&self, pane: u32) -> io::Result<bool> {
        self.order(pane, Order::LetGo).map_or_else(|| self.here.end_plain(pane), |sent| sent.map(|()| true))
    }
}
