//! A pane as the app sees it: its entry in the list, and the link to its server while it's awake.

use std::{
    cell::Cell,
    env,
    error::Error,
    io, mem,
    path::{Path, PathBuf},
    sync::{
        MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use sofya_panes::{Pane, agents::Agent, is_spent, readable};
use sofya_wire::{Frame, OUTPUTS, Request, Size, Status};

use crate::{
    Outcome,
    far::machine_of,
    limiter::Limiter,
    link::{Link, News, Shared, look},
    missing::{Missing, missing, refusals},
    quit::host,
    search::Search,
    sending::Way,
    shells::Shells,
    signs::State,
    still::Target,
    tab::one_line,
    typed::Typed,
};

/// Shown until the program sets a title.
pub const NAME: &str = "Sofya";
/// Programs with windows of their own, or that lead to a machine where one may run. `sofya` isn't here since it takes
/// no keys: a command of it is over before a server could tell, and Control B is then for the tab that it changed.
const WITH_THEIR_OWN: [&str; 6] = ["tmux", "ssh", "mosh", "mosh-client", "screen", "zellij"];
/// Those of them that lead to another machine.
const LEADING: [&str; 3] = ["ssh", "mosh", "mosh-client"];

struct There {
    host: String,
    /// Whether there's a link to it or not.
    awake: bool,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct View {
    pub pane: Pane,
    /// The number of its link, which is never used again, since news of an older link may still be on their way.
    pub id: u64,
    /// None while it sleeps.
    link: Option<Link>,
    frame: Shared,
    /// Where the first frame of a new link goes, while the last one of the old link still shows.
    next: Option<Shared>,
    /// The size that it's attached with, while it shows.
    grid: Option<Size>,
    status: Option<Status>,
    /// The server didn't say in time how its shell is.
    is_mute: bool,
    /// Since when its server owes a frame, or a connection. None on another machine, where that takes its time.
    owed: Option<Instant>,
    /// The same for another machine, while the way there seems open. This doesn't tell whether the pane sleeps.
    awaited: Option<Instant>,
    /// Its server seems to be there, but can't be reached.
    is_unreached: bool,
    /// What this program or the machine has run out of, such as files or memory, if that's why. That may pass in a
    /// moment.
    short: Option<String>,
    /// Its server has just started, with no command. Until it says what runs, that's taken for a shell.
    begins: bool,
    /// Whether a program has the alternate screen. None while that isn't known, or if the server is too old to tell.
    pub alternate: Option<bool>,
    /// An agent has it itself, and not a tmux where it runs. False while that isn't known.
    pub direct: bool,
    /// When its shell ended while it showed, and the process of that shell.
    left: Option<(Instant, Option<u32>)>,
    /// Another app or host shows it.
    taken: bool,
    /// The connection to its machine was lost, and the shell may go on there. Has what ssh said, if anything.
    cut: Option<String>,
    /// How often that happened in a row, with nothing new to show in between.
    cuts: u32,
    /// The server has answered over this link since `ask` last asked.
    pub hears: bool,
    /// Since when the server owes the selection, and the output of the last command, to somebody who wants to copy it.
    pub owes_selected: Option<Instant>,
    /// How many answers about links are on their way, and which of them, from 1, comes right after the selection.
    finds: Cell<usize>,
    after_selected: usize,
    pub owes_output: Option<Instant>,
    pasted: Cell<Option<Instant>>,
    /// None if it's on this machine.
    there: Option<There>,
    /// The host of the ssh in front, if it's known.
    goes_to: Option<String>,
    /// Why there's no link, unless it's only because the pane sleeps.
    trouble: Option<String>,
    /// The title from the program, and the part of it that can be shown.
    said: String,
    title: String,
    /// What to say while something that was asked for in it is on its way.
    pub awaits: Option<String>,
    /// The bell rang, or something was printed, since somebody was there.
    pub rang: bool,
    pub printed: bool,
    pub limiter: Limiter,
    /// While the search bar is open.
    pub search: Option<Search>,
    typed: Typed,
    /// How many lines in view said that there's no `sofya` when its user typed that, until the shell answers.
    refusals: Option<usize>,
}

/// The process in front, as its server says. None on another machine.
fn front_of(status: Option<&Status>, pane: u32) -> Option<u32> {
    sofya_kernel::foreground(status.filter(|_| machine_of(pane).is_none())?.shell?)
}

/// How long to wait for a server to say how its shell is. Nothing is drawn meanwhile, but it takes a few milliseconds.
const MOMENT: Duration = Duration::from_millis(100);
/// How long a server may owe something before its user is told. A program may hold a frame back for a second.
pub const SILENCE: Duration = Duration::from_millis(1500);
/// How long to wait for a new shell after one has ended, as after a respawn. A shell that comes later was woken by
/// somebody.
const BACK: Duration = Duration::from_secs(5);
/// No link is there, so the answer says so.
const NO_LINK: Request = Request::Find([u16::MAX; 2]);
/// How many times in a row a connection may end before anything came through. After that its user has to ask for the
/// next try.
const CUTS: u32 = 3;

impl View {
    pub fn new(pane: Pane) -> Self {
        Self {
            pane,
            id: 0,
            link: None,
            frame: Shared::default(),
            next: None,
            grid: None,
            status: None,
            is_mute: false,
            owed: None,
            awaited: None,
            is_unreached: false,
            short: None,
            begins: false,
            alternate: None,
            direct: false,
            left: None,
            taken: false,
            cut: None,
            cuts: 0,
            hears: false,
            owes_selected: None,
            finds: Cell::new(0),
            after_selected: 0,
            owes_output: None,
            pasted: Cell::new(None),
            there: None,
            goes_to: None,
            trouble: None,
            said: String::new(),
            title: String::new(),
            awaits: None,
            rang: false,
            printed: false,
            limiter: Limiter::default(),
            search: None,
            typed: Typed::default(),
            refusals: None,
        }
    }

    /// Notes what its user types here, before the program gets it.
    pub fn note_typed(&mut self, request: &Request) {
        let (status, pane) = (self.status.as_ref(), self.pane.number);
        if self.typed.note(request, Instant::now(), || front_of(status, pane)) {
            self.refusals = Some(refusals(&look(&self.frame)));
        }
    }

    /// Whether they have just typed `sofya` and Enter here: see `typed.rs`.
    pub fn was_asked(&self) -> bool {
        self.typed.named(Instant::now(), self.front())
    }

    /// Whether they are in the middle of a line, or of anything else that they type.
    pub const fn is_typed_in(&self) -> bool {
        self.typed.goes_on()
    }

    pub fn is_awake(&self) -> bool {
        self.link.is_some() || self.is_unreached || self.there.as_ref().is_some_and(|there| there.awake)
    }

    pub fn is_reached(&self) -> bool {
        self.is_awake() && !self.is_unreached
    }

    pub const fn hears(&self, link: u64) -> bool {
        self.link.is_some() && self.id == link
    }

    /// The name of its machine. None if it's this one.
    pub fn host(&self) -> Option<&str> {
        self.there.as_ref().map(|there| there.host.as_str())
    }

    pub fn frame(&self) -> MutexGuard<'_, Frame> {
        look(&self.frame)
    }

    /// Whether the frame already shows what this leads to.
    pub fn send(&self, request: &Request) -> bool {
        self.link.as_ref().is_some_and(|link| {
            self.finds.update(|finds| finds + usize::from(matches!(request, Request::Find(_) | Request::FindAny(_))));
            self.pasted
                .update(|pasted| if matches!(request, Request::Paste(_)) { Some(Instant::now()) } else { pasted });
            link.send(request)
        })
    }

    /// Whether they typed `sofya` in an ssh, and the shell there has just said that it doesn't know it. True once for
    /// each time. Only for an ssh of this machine, since only that tells where it goes.
    pub fn misses_sofya(&mut self) -> Option<Missing> {
        let before = self.refusals?;
        if self.there.is_some() || self.program() != Some("ssh") || self.alternate == Some(true) {
            return None;
        }
        let missing = missing(&look(&self.frame), before, self.typed.is_alone())?;
        self.refusals = None;
        self.was_asked().then_some(missing)
    }

    pub fn paste_anyway(&mut self, text: String) {
        let request = Request::PasteAnyway(text);
        self.note_typed(&request);
        self.send(&request);
    }

    /// Whether something was pasted here at that moment or later.
    pub fn was_pasted_since(&self, then: Instant) -> bool {
        self.pasted.get().is_some_and(|pasted| pasted >= then)
    }

    /// Connects to its server, if it's awake and has no link, without showing it. On another machine only a pane that
    /// somebody goes to has a link, and the machine tells how the others are.
    pub fn find(&mut self, list: &Shells, tell: impl Fn(u64, News) + Send + 'static) -> Outcome<()> {
        if machine_of(self.pane.number).is_some() {
            return self.follow(list, tell);
        }
        self.open(list, false, tell).inspect_err(|error| self.note_unreached(list.is_awake(self.pane.number), &**error))
    }

    fn open(&mut self, list: &Shells, goes: bool, tell: impl Fn(u64, News) + Send + 'static) -> Outcome<()> {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        if self.link.is_some() {
            return Ok(());
        }
        let (id, frame) = (COUNT.fetch_add(1, Ordering::Relaxed), Shared::default());
        let link = list.link(self.pane.number, goes, &frame, move |news| tell(id, news))?;
        let Some(link) = link else {
            (self.owed, self.is_unreached, self.short) = (None, false, None); // it sleeps
            return Ok(());
        };
        // The old frame is of another shell, or has pictures of another link.
        if self.cut.take().is_some() {
            self.next = Some(frame);
        } else {
            (self.frame, self.next) = (frame, None);
        }
        (self.link, self.id, self.trouble, self.taken, self.alternate) = (Some(link), id, None, false, None);
        (self.hears, self.is_mute, self.is_unreached, self.short, self.direct) = (false, false, false, None, false);
        (self.owes_selected, self.owes_output, self.after_selected) = (None, None, 0);
        self.finds.set(0);
        self.begins = self.pane.command.is_empty() && list.is_new(self.pane.number);
        Ok(())
    }

    /// Takes what its machine says of it, and connects again as soon as there's a way.
    fn follow(&mut self, list: &Shells, tell: impl Fn(u64, News) + Send + 'static) -> Outcome<()> {
        let known = list.known(self.pane.number).unwrap_or_default();
        self.there = Some(There { host: known.host, awake: known.awake });
        self.goes_to = known.goes_to;
        if let Some(status) = known.status.filter(|_| self.link.is_none()) {
            self.note(status);
        }
        // If it never answered, nothing tells that its connection is gone: a machine that hangs closes nothing.
        if known.trouble.is_some() && self.is_unanswered() {
            self.lose_way(String::new());
        }
        match (known.trouble, &mut self.cut) {
            (_, None) => {}
            (Some(said), Some(cut)) => (*cut, self.cuts) = (said, 0),
            (None, Some(_)) if !known.awake => self.end(None), // it fell asleep meanwhile
            (None, Some(cut)) if self.cuts > CUTS => {
                let why = mem::take(cut);
                self.end(Some(format!("the way there ends as soon as it begins: {why}")));
            }
            (None, Some(_)) if known.is_doubted => {} // its machine says it once it's there
            (None, Some(_)) => {
                // Nobody shows it, so it needs no link.
                let Some(grid) = self.grid else {
                    self.cut = None;
                    return Ok(());
                };
                self.open(list, true, tell)?;
                self.attach(grid);
            }
        }
        Ok(())
    }

    /// The same as `find` for somebody who goes there: also starts a server if there's none. If that fails, its user
    /// can read why.
    pub fn wake(&mut self, list: &Shells, tell: impl Fn(u64, News) + Send + 'static) {
        let started = if self.link.is_some() { Ok(()) } else { list.start(&self.pane) };
        (self.trouble, self.cuts) = (None, 0);
        let Err(error) = started.and_then(|()| self.open(list, true, tell)) else { return };
        if machine_of(self.pane.number).is_some() {
            let known = list.known(self.pane.number);
            self.cut = Some(known.and_then(|known| known.trouble).unwrap_or_default());
            list.hurry(self.pane.number);
        } else {
            self.note_unreached(list.is_awake(self.pane.number), &*error);
            self.trouble = (!self.is_late()).then(|| one_line(&error.to_string()));
        }
    }

    /// Notes that its server can't be reached. If the server is there and accepts nobody, or this program has run out
    /// of something, that may pass in a moment.
    fn note_unreached(&mut self, is_there: bool, error: &(dyn Error + 'static)) {
        let error = error.downcast_ref::<io::Error>();
        self.is_unreached = is_there;
        self.short = error.filter(|error| is_spent(error)).map(ToString::to_string);
        let is_late = self.short.is_some() || error.is_some_and(|error| error.kind() == io::ErrorKind::WouldBlock);
        self.owed = (is_late && self.is_unreached).then(|| self.owed.unwrap_or_else(Instant::now));
    }

    /// What the system has run out of, if that's why its server can't be reached.
    pub fn shortage(&self) -> Option<&str> {
        self.short.as_deref()
    }

    /// Whether its server is there and can't be reached, or couldn't until now.
    pub const fn is_late(&self) -> bool {
        self.grid.is_none() && self.owed.is_some()
    }

    /// Whether it waits for its server to say something.
    pub const fn is_owed(&self) -> bool {
        self.owed.is_some()
    }

    /// Whether it waits for another machine to show it.
    pub const fn is_awaited(&self) -> bool {
        self.awaited.is_some()
    }

    /// The same, for longer than a machine in good health takes.
    fn is_unanswered(&self) -> bool {
        self.awaited.is_some_and(|since| since.elapsed() >= SILENCE)
    }

    /// The connection to its machine was lost. What it showed stays, and what is typed goes nowhere.
    pub fn lose_way(&mut self, said: String) {
        self.awaited = None;
        (self.link, self.next, self.cut) = (None, None, Some(said));
        self.cuts += 1;
    }

    /// The first frame of a new link takes the place of the old one.
    pub fn renew(&mut self) {
        (self.cuts, self.owed, self.awaited) = (0, None, None);
        if let Some(next) = self.next.take() {
            self.frame = next;
        }
    }

    /// Finds out how the shell is, if that isn't known yet, before what was typed meanwhile is handled: Control B may
    /// be for a tmux there. Asks its server once, if need be.
    pub fn learn(&mut self, list: &Shells) {
        if self.link.is_none() || self.status.is_some() {
            return;
        }
        let pane = self.pane.number;
        let ask = || (!self.is_mute).then(|| list.status_within(pane, MOMENT)).flatten();
        let status = list.status(pane).or_else(ask);
        self.is_mute = status.is_none();
        if let Some(status) = status {
            self.note(status);
        }
    }

    /// Shows it with this size, or again with other colors.
    pub fn attach(&mut self, grid: Size) {
        let Some(link) = &self.link else {
            // Without a connection, this happens as soon as there's one.
            self.grid = self.cut.as_ref().map(|_| grid);
            return;
        };
        link.attach(grid);
        (self.grid, self.taken, self.printed, self.left) = (Some(grid), false, false, None);
        let now = Instant::now();
        (self.owed, self.awaited) = if self.there.is_none() { (Some(now), None) } else { (None, Some(now)) };
        if let Some(search) = &self.search {
            link.send(&Request::Search(search.text().into())); // the server forgot it
        }
    }

    pub fn detach(&mut self) {
        (self.owed, self.awaited, self.left) = (None, None, None);
        if self.grid.take().is_some() {
            self.send(&Request::Detach);
        }
    }

    /// Tells the program its size, if it shows and has another one.
    pub fn fit(&mut self, grid: Size) {
        if self.grid.is_some_and(|before| before != grid) {
            self.grid = Some(grid);
            self.send(&Request::Resize(grid));
        }
    }

    /// Another window has it now.
    pub const fn lose(&mut self) {
        (self.grid, self.taken, self.owed, self.awaited) = (None, true, None, None);
    }

    /// The same, as its server says. What that said before may be older.
    pub const fn be_taken(&mut self) {
        self.lose();
        if let Some(status) = &mut self.status {
            status.shown = true;
        }
    }

    /// Whether it was to show here, and its server never said that it has a shell.
    pub fn never_began(&self) -> bool {
        let is_waiting = self.grid.is_some() && (self.owed.is_some() || self.awaited.is_some());
        is_waiting && self.status.as_ref().is_none_or(|status| status.shell.is_none())
    }

    /// Its server left, and nobody here asked for that. Another may start in a moment, as after `sofya respawn-window`.
    pub fn end_for_now(&mut self, trouble: Option<String>) {
        let shell = self.status.as_ref().and_then(|status| status.shell);
        let left = self.grid.map(|_| (Instant::now(), shell));
        self.end(trouble);
        self.left = left;
    }

    /// Its server is gone. Shows that it sleeps, or what the trouble is.
    pub fn end(&mut self, trouble: Option<String>) {
        (self.link, self.next, self.cut) = (None, None, None);
        if let Some(there) = &mut self.there {
            there.awake = false;
        }
        (self.grid, self.status, self.owed, self.awaited) = (None, None, None, None);
        (self.is_unreached, self.short) = (false, None);
        (self.taken, self.trouble) = (false, trouble);
        (self.printed, self.search) = (false, None);
        self.frame = Shared::default();
    }

    /// Its shell has just ended, so it's too soon to say that it sleeps. An Enter already wakes it.
    pub fn may_be_back(&self) -> bool {
        self.link.is_none() && self.left.is_some_and(|(left, _)| left.elapsed() < SILENCE)
    }

    /// Whether it already has another shell, which should show in its place.
    pub fn is_back(&self) -> bool {
        let Some((_, before)) = self.left.filter(|(left, _)| left.elapsed() < BACK) else { return false };
        if self.there.is_none() {
            return self.link.is_some();
        }
        // The last status from its machine may be of the shell before.
        let status = self.status.as_ref().filter(|status| self.is_awake() && !status.shown);
        status.and_then(|status| status.shell).zip(before).is_some_and(|(shell, before)| shell != before)
    }

    /// What to say over it when there's no shell to type in, and what Enter does then.
    pub fn notice(&self) -> Option<String> {
        self.trouble_here(true)
    }

    /// The same beside the pane that has the keyboard. If another window took them, it's said only there.
    pub fn notice_beside(&self) -> Option<String> {
        self.trouble_here(false)
    }

    fn trouble_here(&self, in_front: bool) -> Option<String> {
        if let Some(said) = &self.cut {
            let why = if said.is_empty() { "" } else { " · " };
            return Some(format!("reconnecting to {}{why}{}", self.host().unwrap_or("its machine"), one_line(said)));
        }
        if self.grid.is_some() {
            return None;
        }
        if let Some(short) = &self.short {
            return Some(format!("can't be shown yet, and shows here as soon as it can: {short}"));
        }
        if self.is_owed() {
            return Some("not answering, and shows here as soon as it does".into());
        }
        let hint = |what: &str, enter: &str| if in_front { format!("{what}{enter}") } else { what.into() };
        let unreached = || self.is_unreached.then(|| hint("it runs, and can't be shown", ": Enter tries again"));
        let is_asleep = self.link.is_none() && !self.may_be_back();
        let asleep = || is_asleep.then(|| hint("asleep", ", Enter wakes it"));
        // It may have another shell since it was taken, as after a respawn.
        let is_elsewhere = self.taken || self.link.is_some();
        if self.trouble.is_none() && is_elsewhere && !in_front {
            return None;
        }
        let taken = || is_elsewhere.then(|| "open in another window, Enter brings it back".into());
        self.trouble.clone().or_else(taken).or_else(unreached).or_else(asleep)
    }

    /// What to say when its server owes a frame for too long. What is typed still goes there.
    pub fn silence(&self) -> Option<String> {
        if let Some(host) = self.host().filter(|_| self.is_unanswered()) {
            return Some(format!("waiting for {host}"));
        }
        let is_long = self.grid.is_some() && self.owed.is_some_and(|since| since.elapsed() >= SILENCE);
        is_long.then(|| "not answering, and gets what you type once it does".into())
    }

    /// What it shows is from before another window took it, or its connection was lost.
    pub const fn is_past(&self) -> bool {
        self.taken || self.cut.is_some()
    }

    /// Another window has it, such as `sofya attach` in some terminal, so what is typed in its shell isn't typed here.
    pub fn is_elsewhere(&self) -> bool {
        self.taken || self.grid.is_none() && self.status.as_ref().is_some_and(|status| status.shown)
    }

    /// Whether another window had it and no window shows it now.
    pub fn is_given_back(&self) -> bool {
        self.taken && self.status.as_ref().is_some_and(|status| !status.shown)
    }

    /// Whether it runs and shows nowhere, though it has a place here: somebody else woke it after this asked to show it,
    /// or the other window that had it left.
    pub fn is_left_out(&self) -> bool {
        let is_troubled = self.cut.is_some() || self.trouble.is_some() || self.is_unreached || self.is_owed();
        self.grid.is_none() && self.is_awake() && (!self.is_elsewhere() || self.is_given_back()) && !is_troubled
    }

    pub fn note(&mut self, status: Status) {
        if self.grid.is_none() {
            (self.printed, self.rang) = (status.printed, self.rang || status.rang);
        }
        self.set_title(&status.title);
        self.status = Some(status);
        if self.program() == Some("ssh")
            && let Some(front) = self.front()
        {
            let arguments = sofya_kernel::arguments(front).unwrap_or_default();
            self.goes_to = host(&arguments).map(Into::into); // another machine tells this itself
        }
    }

    /// Whether the last frame has another title than the one before.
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

    pub fn own_title(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }

    pub fn program(&self) -> Option<&str> {
        self.status.as_ref()?.programs.first().map(String::as_str)
    }

    /// The host of the ssh in front, or of the one that starts when it wakes.
    pub fn goes_to(&self) -> Option<&str> {
        match self.program() {
            Some("ssh") => self.goes_to.as_deref(),
            Some(_) => None,
            None => host(self.pane.runs()),
        }
    }

    /// The agent in front, alone or with what it started.
    pub fn agent(&self) -> Option<&'static Agent> {
        self.status.as_ref()?.programs.iter().find_map(|program| Agent::in_file(program))
    }

    /// Whether the program in front is on another machine, and would look for a picture in the clipboard of that one.
    pub fn seeks_pictures_there(&self) -> bool {
        let Some((agent, beside)) = self.agent().and_then(|agent| Some((agent, agent.pictures?))) else { return false };
        let is_beside = |program: &String| {
            (agent.is)(program) || beside.contains(&program.as_str()) || program.starts_with("python")
        };
        let programs = self.status.as_ref().map_or_default(|status| status.programs.as_slice());
        self.there.is_some() && programs.iter().all(is_beside)
    }

    /// Whether its server can tell the output of a command from a whole ssh session. On another machine, the connection
    /// to it knows.
    pub fn knows_outputs(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.version >= OUTPUTS)
    }

    /// Asks its server for an answer, since a lost connection may not be noticed. Until the answer comes, `way` is
    /// shut.
    pub fn ask(&mut self) {
        self.hears = false;
        self.send(&NO_LINK);
    }

    /// Asks for the selection. If there's none, only the answer to the request right after it comes.
    pub fn ask_selected(&mut self) {
        self.owes_selected = Some(Instant::now());
        self.send(&Request::Copy);
        self.send(&NO_LINK);
        self.after_selected = self.finds.get();
    }

    /// Takes an answer about a link. False if it's the one that `ask_selected` asked for, which has nothing to do with
    /// the mouse.
    pub fn hears_of_link(&mut self) -> bool {
        self.finds.update(|finds| finds.saturating_sub(1));
        let is_ours = self.after_selected == 1;
        self.after_selected = self.after_selected.saturating_sub(1);
        if is_ours {
            self.owes_selected = None;
        }
        !is_ours
    }

    /// Whether what is typed gets to the program there.
    pub fn way(&self) -> Way {
        match self.link {
            Some(_) if self.hears => Way::Open,
            _ if self.is_awake() => Way::Shut,
            _ => Way::Gone,
        }
    }

    pub fn front(&self) -> Option<u32> {
        // The process number of another machine means nothing here.
        front_of(self.status.as_ref(), self.pane.number)
    }

    pub fn may_have_its_own_windows(&self) -> bool {
        self.fronts(|_| true)
    }

    /// Whether a program with no windows of its own has the whole screen, such as an editor. Nothing here tells what
    /// its user is doing there: an Enter may only begin another line.
    pub fn is_whole(&self) -> bool {
        self.alternate == Some(true) && !self.may_have_its_own_windows()
    }

    /// Whether Control B is for the program there. An ssh may only lead to a shell. If it has the alternate screen,
    /// there's a tmux or an editor on the other side, and nothing here tells which, unless it's an agent that says how it's
    /// doing. The client of mosh always has that screen.
    pub fn takes_control_b(&self) -> bool {
        let is_whole = || !self.direct && self.alternate.unwrap_or_else(|| self.there.is_none());
        self.fronts(|program| program != "ssh" || is_whole())
    }

    /// Whether a program of `WITH_THEIR_OWN` that `is_so` is in front. Until the server says what runs, it may be,
    /// unless the server has just started. Another machine takes longer to say, so there it's taken for a shell until
    /// then.
    fn fronts(&self, is_so: impl Fn(&str) -> bool) -> bool {
        let own = |program: &String| WITH_THEIR_OWN.contains(&program.as_str()) && is_so(program);
        let is_there = |status: &Status| status.programs.iter().any(own);
        self.link.is_some() && self.status.as_ref().map_or_else(|| self.there.is_none() && !self.begins, is_there)
    }

    pub fn folder(&self) -> Option<PathBuf> {
        let now = self.status.as_ref().and_then(|status| status.folder.clone()).map(PathBuf::from);
        now.or_else(|| self.pane.folder.clone())
    }

    /// What happened since somebody was there. How its agent is, the app has to say.
    pub fn state(&self) -> Option<State> {
        let rang = self.rang.then_some(State::Rang);
        rang.or_else(|| (self.printed && self.is_awake()).then_some(State::Printed))
    }

    /// How it looks in the row of its session.
    pub fn target(&self) -> Target {
        Target {
            id: self.pane.number.into(),
            text: self.label(),
            known: String::new(),
            state: self.state(),
            asleep: !self.is_awake() && !self.is_owed(),
            inside: vec![],
        }
    }

    pub fn label(&self) -> String {
        if self.pane.name.is_empty() { self.what_runs() } else { self.pane.name.clone() }
    }

    /// The program in front, or the one that starts when it wakes. For an ssh it has the host, since that's where its
    /// user is.
    pub fn what_runs(&self) -> String {
        if let Some(host) = self.goes_to() {
            return format!("ssh {host}");
        }
        self.program().map_or_else(|| self.pane.wakes_with(), readable)
    }

    /// The program in front that leads to another machine, as much as Sofya knows of it: `ssh cave` with the host that an
    /// `ssh` was started with, or only its name, also for a mosh and for one that something else started.
    pub fn way_out(&self) -> Option<String> {
        if self.goes_to().is_some() {
            return Some(self.what_runs());
        }
        let programs = &self.status.as_ref()?.programs;
        programs.iter().find(|program| LEADING.contains(&program.as_str())).cloned()
    }

    /// What to call it when neither it nor its session has a name. For an ssh the folder isn't used, since its user
    /// isn't there.
    pub fn place(&self) -> String {
        format!("{}{}", self.spot(), self.host().map_or_default(|host| format!(" · {host}")))
    }

    /// The same without its machine.
    pub fn spot(&self) -> String {
        let folder =
            self.folder().filter(|_| self.goes_to().is_none()).map(|folder| format!(" · {}", last_name(&folder)));
        format!("{}{}", self.label(), folder.unwrap_or_default())
    }

    #[cfg(test)]
    pub fn be_on(&mut self, host: &str) {
        self.there = Some(There { host: host.into(), awake: true });
    }

    #[cfg(test)]
    pub fn go_to(&mut self, host: &str) {
        self.goes_to = Some(host.into());
    }

    #[cfg(test)]
    pub fn link_to(&mut self, stream: std::os::unix::net::UnixStream, tell: impl Fn(News) + Send + 'static) {
        self.link = Some(Link::open(stream, 1, &self.frame, tell).unwrap());
    }
}

fn last_name(folder: &Path) -> String {
    if env::home_dir().is_some_and(|home| home == folder) {
        return "~".into();
    }
    readable(&folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy()) // the root has no name
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::net::{UnixListener, UnixStream},
        sync::mpsc,
    };

    use sofya_panes::{List, listen};
    use sofya_wire::{Inbox, Reply, Screen, VERSIONS, pack};

    use super::*;

    const GRID: Size = Size { cols: 80, rows: 24, cell: [10, 20] };

    /// A view that is awake, the server's end of its link, and the news that it gets.
    fn open() -> (View, UnixStream, mpsc::Receiver<News>) {
        let mut view = View::new(Pane { folder: Some("/me/notes".into()), ..Pane::default() });
        let (stream, server) = sofya_kernel::pair().unwrap();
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
        assert_eq!((view.label(), view.place()), ("ssh somewhere".into(), "ssh somewhere".into()), "or what will");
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
        assert_eq!((view.place(), view.what_runs()), (view.what_runs(), Pane::default().wakes_with()), "a shell");
    }

    #[test]
    fn a_program_gives_its_title_in_a_frame_or_out_of_sight() {
        let (mut view, mut server, told) = open();
        assert_eq!((view.own_title(), view.knows_outputs()), (None, false), "a server of the first version");
        for (title, shown) in [("vim\n", Some("vim")), ("", None)] {
            let mut bytes = vec![];
            pack(&Reply::Screen(Box::new(Screen { title: title.into(), ..Screen::default() })), &mut bytes).unwrap();
            io::Write::write_all(&mut server, &bytes).unwrap();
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
            (&["sh", "ssh"], whole), // a script that runs an ssh
            (&["sshd"], never),
            (&["sofya", "sofya-server"], never), // the `sofya` that was typed to come here
            (&[], never),
        ] {
            let programs = programs.iter().copied().map(String::from).collect();
            view.note(Status { programs, ..Status::default() });
            // None is what an older server says.
            for (alternate, own) in [None, Some(false), Some(true)].into_iter().zip(own) {
                view.alternate = alternate;
                assert_eq!(view.takes_control_b(), own, "{:?}, {alternate:?}", view.status);
            }
            // An agent at the other end of an ssh.
            view.direct = true;
            assert_eq!(view.takes_control_b(), own == always, "{:?}", view.status);
            view.direct = false;
        }
        view.end(None);
        assert!(!view.takes_control_b(), "it sleeps, and there's no other way out of it");

        let (mut view, _server, _told) = open();
        view.begins = true;
        assert!(!view.takes_control_b(), "it's a shell, though its server is slow to say so");
        view.note(Status { programs: vec!["tmux".into()], ..Status::default() });
        assert!(view.takes_control_b(), "its user began one");

        let (mut view, _server, _told) = open();
        view.there = Some(There { host: "studio".into(), awake: true });
        assert!(!view.takes_control_b(), "it has just begun there, and two in a row are two windows");
        view.note(Status { programs: vec!["ssh".into()], ..Status::default() });
        assert!(!view.takes_control_b(), "its machine has yet to say what that ssh shows");
        view.alternate = Some(true);
        assert!(view.takes_control_b());
    }

    #[test]
    fn control_v_is_for_a_picture_only_in_what_takes_one_on_another_machine() {
        let (mut view, _server, _told) = open();
        let status = |program: &str| Status { programs: vec!["sh".into(), program.into()], ..Status::default() };
        view.note(status("claude"));
        assert!(!view.seeks_pictures_there(), "here it finds it by itself");
        view.there = Some(There { host: "studio".into(), awake: true });
        for (program, takes) in
            [("claude", true), ("2.1.358", true), ("vim", false), ("python3.14", false), ("7", false)]
        {
            view.note(status(program));
            assert_eq!(view.seeks_pictures_there(), takes, "{program}");
        }
        for (other, takes) in
            [("caffeinate", true), ("python3.14", true), ("nvim", false), ("nano", false), ("ed", false)]
        {
            view.note(Status { programs: vec!["claude".into(), other.into()], ..Status::default() });
            assert_eq!(view.seeks_pictures_there(), takes, "{other}, which it opened");
        }
        view.status = None;
        assert!(!view.seeks_pictures_there(), "nobody knows");
    }

    /// A server that listens and never answers, and a list with its pane.
    fn hang(name: &str) -> (Shells, UnixListener) {
        let list = List::at(&env::temp_dir().join(format!("sofya-{name}-{}", std::process::id()))).unwrap();
        let place = list.place(1);
        let listener = listen(&place.socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(place.lock, format!("1 {} {}", VERSIONS.start(), VERSIONS.end())).unwrap();
        (list.into(), listener)
    }

    #[test]
    fn a_server_that_does_not_answer_is_asked_once_how_its_shell_is() {
        let (list, listener) = hang("mute");
        let mut view = View::new(Pane { number: 1, ..Pane::default() });
        view.wake(&list, |_, _| ());
        #[expect(clippy::disallowed_methods, reason = "it never waits, and nobody holds what it returns")]
        let knocks = || std::iter::from_fn(|| listener.accept().ok()).count();
        assert!(view.is_awake() && knocks() > 0);
        for asked in [1, 0, 0] {
            view.attach(GRID);
            view.learn(&list);
            assert_eq!(knocks(), asked);
            view.detach();
        }
        fs::remove_dir_all(list.here().state()).unwrap();
    }

    #[test]
    fn whoever_waits_for_a_server_that_hangs_knows_it_and_goes_on_typing() {
        let (mut view, mut server, told) = open();
        view.attach(GRID);
        assert_eq!((view.notice(), view.silence()), (None, None), "it may only be slow");
        view.owed = Instant::now().checked_sub(SILENCE);
        assert_eq!(view.notice(), None, "what's typed gets there");
        assert!(view.silence().unwrap().starts_with("not answering"));
        let mut bytes = vec![];
        pack(&Reply::Screen(Box::default()), &mut bytes).unwrap();
        io::Write::write_all(&mut server, &bytes).unwrap();
        assert_eq!(told.recv().unwrap(), News::NewFrame);
        view.renew();
        assert_eq!(view.silence(), None);

        view.attach(GRID);
        view.owed = Instant::now().checked_sub(SILENCE);
        view.detach();
        assert!(!view.is_owed(), "nobody waits for it");
    }

    #[test]
    fn a_window_of_a_machine_that_hangs_says_so_though_it_never_showed_anything() {
        let (mut view, _server, _told) = open();
        view.there = Some(There { host: "studio".into(), awake: true });
        let long_ago = Instant::now().checked_sub(SILENCE);
        view.attach(GRID);
        assert!(view.is_awaited() && !view.is_owed());
        assert_eq!((view.notice(), view.silence()), (None, None), "it may only be far");
        view.awaited = long_ago;
        assert_eq!((view.notice(), view.silence()), (None, Some("waiting for studio".into())));
        assert!(!view.target().asleep);
        view.renew();
        assert_eq!(view.silence(), None);

        for leaves in
            [View::detach, View::lose, |view: &mut View| view.end(None), |view: &mut View| view.lose_way(String::new())]
        {
            view.link = open().0.link;
            (view.taken, view.cut) = (false, None);
            view.attach(GRID);
            view.awaited = long_ago;
            leaves(&mut view);
            assert_eq!(view.silence(), None, "{:?} says it all", view.notice());
        }
        assert_eq!(view.notice().unwrap(), "reconnecting to studio");
    }

    #[test]
    fn what_another_window_shows_is_not_typed_here() {
        let (mut view, _server, _told) = open();
        let status = |shown| Status { shown, ..Status::default() };
        view.attach(GRID);
        view.note(status(true));
        assert!(!view.is_elsewhere(), "it's this one that shows it");
        view.lose();
        assert!(view.is_elsewhere());
        view.attach(GRID);
        view.detach();
        view.note(status(false));
        assert!(!view.is_elsewhere(), "nobody does, and the tab is where it goes");
        view.note(status(true));
        assert!(view.is_elsewhere(), "somebody took it while the tab was behind another");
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
        view.end(None);
        view.note_unreached(true, &io::Error::from(io::ErrorKind::WouldBlock));
        assert!(view.is_late() && !view.target().asleep);
        assert!(view.notice().unwrap().starts_with("not answering"));
        view.note_unreached(true, &io::Error::other("it's from another version"));
        assert!(!view.is_late() && view.notice().unwrap().starts_with("it runs"));
        view.note_unreached(true, &io::Error::from_raw_os_error(24));
        assert!(view.is_late() && view.shortage().is_some() && !view.target().asleep);
        assert!(view.notice().unwrap().starts_with("can't be shown yet"));
        view.end(None);
        assert!(view.shortage().is_none() && view.notice().unwrap().starts_with("asleep"));
    }

    #[test]
    fn a_shell_never_began_if_its_server_left_before_it_said_so() {
        let (mut view, _server, _told) = open();
        assert!(!view.never_began(), "nobody asked to see it");
        view.attach(GRID);
        assert!(view.never_began());
        view.note(Status::default());
        assert!(view.never_began(), "its server only waited");
        view.note(Status { shell: Some(1), ..Status::default() });
        assert!(!view.never_began(), "it's over, or sleeps");
        let (mut view, _server, _told) = open();
        view.attach(GRID);
        view.renew();
        assert!(!view.never_began(), "it showed something");
    }

    /// The server would leave meanwhile if nobody was connected.
    #[test]
    fn whoever_starts_a_server_stays_until_its_window_comes() {
        const PATIENCE: Duration = Duration::from_secs(10);
        let (list, listener) = hang("start");
        list.keep_start(1, list.here().knock(1).unwrap().unwrap());
        #[expect(clippy::disallowed_methods, reason = "it never waits, and nobody holds what it returns")]
        let (mut start, _) = listener.accept().unwrap();
        start.set_nonblocking(false).unwrap();
        // Now, since macOS refuses it once the other end is closed.
        start.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut view = View::new(Pane { number: 1, ..Pane::default() });
        view.find(&list, |_, _| ()).unwrap();
        let mut inbox = Inbox::default();
        assert!(inbox.fill(&mut start).is_ok_and(|is_there| is_there), "its window has that very connection");
        #[expect(clippy::disallowed_methods, reason = "it never waits, and nobody holds what it returns")]
        let others = listener.accept();
        assert!(others.is_err());

        list.keep_start(1, list.here().knock(1).unwrap().unwrap());
        #[expect(clippy::disallowed_methods, reason = "it never waits, and nobody holds what it returns")]
        let (mut start, _) = listener.accept().unwrap();
        start.set_nonblocking(false).unwrap();
        start.set_read_timeout(Some(PATIENCE)).unwrap();
        list.let_go_of_starts();
        assert!(Inbox::default().fill(&mut start).is_ok_and(|is_there| !is_there), "no window came");
        fs::remove_dir_all(list.here().state()).unwrap();
    }

    #[test]
    fn what_was_selected_is_owed_until_the_answer_after_it() {
        let (mut view, _server, _told) = open();
        view.send(&Request::FindAny([1, 1])); // the mouse is over something
        view.ask_selected();
        view.send(&Request::FindAny([2, 1]));
        assert!(view.hears_of_link() && view.owes_selected.is_some(), "that was asked before");
        assert!(!view.hears_of_link() && view.owes_selected.is_none(), "nothing was selected");
        assert!(view.hears_of_link());
    }

    #[test]
    fn a_shell_that_took_the_place_of_another_shows_where_that_one_did() {
        let (mut view, _server, _told) = open();
        let status = |shell| Status { shell: Some(shell), ..Status::default() };
        view.note(status(1));
        view.end_for_now(None);
        assert_eq!(view.left, None, "nobody saw it");
        let (stream, _other) = sofya_kernel::pair().unwrap();
        view.link_to(stream, |_| ());
        assert!(!view.is_back() && view.notice().unwrap().starts_with("open in another window"), "as before");
        let (mut view, _server, _told) = open();
        view.note(status(1));
        view.attach(GRID);
        view.end_for_now(None);
        assert_eq!((view.notice(), view.may_be_back(), view.is_back()), (None, true, false), "in a moment, maybe");
        let left = view.left;
        view.left = left.and_then(|(left, shell)| Some((left.checked_sub(SILENCE)?, shell)));
        assert!(view.notice().unwrap().starts_with("asleep"));
        let (stream, _other) = sofya_kernel::pair().unwrap();
        view.link_to(stream, |_| ());
        assert!(view.is_back());
        assert!(view.notice().unwrap().starts_with("open in another window"), "until it shows here");
        view.left = left.and_then(|(left, shell)| Some((left.checked_sub(BACK)?, shell)));
        assert!(!view.is_back(), "somebody woke it, maybe to show it elsewhere");
        view.left = left;
        view.detach();
        assert!(!view.is_back(), "its user went elsewhere");

        view.link = None;
        view.left = left;
        view.there = Some(There { host: "studio".into(), awake: true });
        view.note(status(1));
        assert!(!view.is_back(), "that's from before it ended");
        view.note(Status { shown: true, ..status(2) });
        assert!(!view.is_back(), "another window was faster");
        view.note(status(2));
        assert!(view.is_back());
    }
}
