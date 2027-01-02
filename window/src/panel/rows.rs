//! What the panel lists, and the pane that the cursor is on. Nothing here draws, or knows of servers.
//!
//! On top are the windows that are awake, one in each row. Below them is what sleeps, a line for each session, with its
//! windows side by side. A search gives each window that it finds a row.
//!
//! A window is one entry. If it has several shells, each has a line of its own below that, where the cursor goes too.
//!
//! Both parts are sorted by machine, with this one first, then by session and number, so that a pane is always where it
//! was. If there are more machines than one, each has a heading.
//!
//! Beside the terminal the panel only lists what is awake, and one line says how many sleep. A click opens that line,
//! and it stays open until its user closes it.
//!
//! While its user has the keyboard or the mouse in the panel, no pane moves, whatever happens to it. Otherwise a click
//! could go to another one that has just taken its place. So one that they end stays there, crossed out, until they
//! leave the panel. The cursor skips it, and they can have it back.
//!
//! A search also lists the panes that are awake first, however well the others match. But Enter goes to the best match
//! of all.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    iter,
    path::{Path, PathBuf},
};

use sofya_panes::agents::Agent;

use super::find::{Match, Order, find, find_with_folder, has_all_of};
use crate::calls::Sign;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Entry {
    /// A window is known by its first pane.
    pub pane: u32,
    /// That of its window in the session, from 1. It's 0 in a session with no name, and isn't shown.
    pub number: usize,
    /// What a command calls it, as `home:1`. On another machine that's without the machine.
    pub address: String,
    pub name: String,
    /// Empty if it would say nothing new.
    pub title: String,
    /// The title is the host of an ssh. Only then does a search look at it.
    pub host: bool,
    /// The last part of its folder, and all of it. Empty if it isn't known.
    pub folder: String,
    pub path: String,
    pub agent: Option<&'static Agent>,
    /// The name says more than the picture does.
    pub tells: bool,
    pub awake: bool,
    /// Its machine can't be reached now, and this is how it was.
    pub away: bool,
    pub rang: bool,
    pub printed: bool,
    /// What an agent there does for its user.
    pub sign: Option<Sign>,
    /// What the agent says of that, and since when, in milliseconds since 1970: see `calls::Told`.
    pub words: String,
    pub since: Option<u64>,
    /// Whether it counts as not seen: see `Told::unseen`.
    pub unseen: Option<bool>,
    /// The user is in it.
    pub here: bool,
    /// When somebody last went to it, as in the list.
    pub visited: u64,
    /// Its user ended it here, and may still have it back.
    pub ended: bool,
    /// Its shells, if it has several. Each is an entry like this one, with the number of the window.
    pub splits: Vec<Self>,
}

/// The one of these shells whose sign their window shows, or the last one used if none has any.
fn speaker(splits: &[Entry]) -> Option<&Entry> {
    splits.iter().max_by_key(|one| (one.shown_sign().and_then(|sign| sign.state(one.awake)), one.visited))
}

impl Entry {
    /// Sorts by last use: the pane where the user is, then the one before, and so on. Those that sleep come last, so
    /// that nobody wakes one by accident.
    const fn use_order(&self) -> (bool, bool, bool, Reverse<u64>) {
        (!self.here, self.visited == 0, !self.awake, Reverse(self.visited))
    }

    /// Makes one of the shells of a window. Of those, it has the sign that its tab shows too, and the last use.
    pub fn with(self, splits: Vec<Self>) -> Self {
        let any = |has: fn(&Self) -> bool| splits.iter().any(has);
        let first = speaker(&splits);
        let (sign, unseen) = first.map_or_default(|one| (one.shown_sign(), one.unseen));
        Self {
            awake: any(|one| one.awake),
            away: any(|one| one.away),
            rang: any(|one| one.rang),
            printed: any(|one| one.printed),
            here: any(|one| one.here),
            sign,
            unseen,
            visited: splits.iter().map(|one| one.visited).max().unwrap_or(0),
            agent: None,
            words: String::new(),
            since: None,
            title: String::new(),
            host: false,
            splits,
            ..self
        }
    }

    /// The pane that a mark is for. The row of a window with several shells says how one of them is.
    pub fn marked_pane(&self) -> u32 {
        speaker(&self.splits).map_or(self.pane, |one| one.pane)
    }

    /// Its sign, if that shows while it's awake or asleep, as it is.
    fn shown_sign(&self) -> Option<Sign> {
        self.sign.filter(|sign| sign.state(self.awake).is_some())
    }

    pub const fn is_split(&self) -> bool {
        !self.splits.is_empty()
    }

    /// Each of its shells, or this one if it's the only one.
    fn shells(&self) -> impl Iterator<Item = &Self> {
        let alone = (!self.is_split()).then_some(self);
        self.splits.iter().chain(alone)
    }

    fn has(&self, pane: u32) -> bool {
        self.shells().any(|shell| shell.pane == pane)
    }

    /// What it takes to go there. Waking a pane is the most.
    const fn effort(&self) -> u8 {
        match (self.here, self.awake) {
            (false, true) => 0,
            (true, _) => 1,
            (false, false) => 2,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// Unique among all sessions.
    pub key: String,
    /// Its name as it's shown. On another machine it ends with the name of that one.
    pub name: String,
    pub host: Option<String>,
    pub entries: Vec<Entry>,
}

impl Session {
    /// Sorts sessions. Those with no name come last, by their key: what they show is what runs there, which changes
    /// with each command.
    fn place(&self) -> impl Ord + use<> {
        let is_plain = self.entries.iter().all(|entry| entry.number == 0);
        let name = if is_plain { &self.key } else { &self.name };
        let host = self.host.as_ref().map(|host| (host.to_lowercase(), host.clone()));
        (host, is_plain, name.to_lowercase(), name.clone())
    }

    fn has(&self, pane: u32) -> bool {
        self.entries.iter().any(|entry| entry.has(pane))
    }

    fn shells(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().flat_map(Entry::shells)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A window, by its first pane, with all its shells.
    Window(u32),
    /// One of the shells of a window that has several.
    Split(u32),
    /// The whole session of this pane. Only the cursor is ever on it, and the pane is where it came from.
    Session(u32),
    /// A folder where a session could begin.
    Folder(PathBuf),
    /// The line that says how many panes sleep.
    Fold,
    /// A new session with the name that wasn't found. The cursor is never on it, since Enter after a typo would begin
    /// one.
    New,
    /// Has back what was ended last.
    Undo,
    /// The icon at the end of the search of a panel beside the terminal, which hides it. The cursor is never on it.
    Pin,
}

impl Item {
    /// The one that has a place in the list: for a session, the pane that it was chosen from.
    pub fn anchor(&self) -> Self {
        if let Self::Session(pane) = self { Self::Window(*pane) } else { self.clone() }
    }
}

/// What was ended at once: a shell, a window or a whole session.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ended {
    name: String,
    is_session: bool,
    panes: Vec<u32>,
    /// How many there were at first.
    count: usize,
    /// How many windows those were.
    windows: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub windows: usize,
    pub sessions: usize,
    pub is_open: bool,
    /// The user is in one of the panes that sleep.
    pub has_here: bool,
}

/// The letters that a search found, in each part of a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lit {
    pub number: Vec<usize>,
    pub name: Vec<usize>,
    /// Only if the title is a host.
    pub title: Vec<usize>,
    /// In the folder of a pane, if some of it was found nowhere else.
    pub folder: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub item: Item,
    /// For a folder only the name is set.
    pub entry: Entry,
    pub lit: Lit,
}

/// What is shown together: a window in a row of its own, and the lines of its shells if it has several, the windows of a
/// session side by side, or a folder.
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub host: Option<String>,
    pub lit: Vec<usize>,
    /// It's among the panes that sleep.
    pub is_below: bool,
    pub is_line: bool,
    /// Its window has two lines, the second for what goes on there, or one for each of its shells.
    pub is_card: bool,
    /// Its machine is in a heading above it, and so not in the row.
    pub is_headed: bool,
    /// All panes of its session were ended here.
    pub is_over: bool,
    pub rows: Vec<Row>,
}

impl Entry {
    /// The number of the pane, if it has one.
    pub fn digits(&self) -> String {
        if self.number == 0 { String::new() } else { self.number.to_string() }
    }
}

impl Group {
    /// The name of its session, and ` · machine` if that isn't in a heading.
    pub fn parts(&self) -> (&str, String) {
        let host = self.host.as_ref().map_or_default(|host| format!(" · {host}"));
        let name = self.name.strip_suffix(&host).unwrap_or(&self.name);
        (name, if self.is_headed { String::new() } else { host })
    }

    /// The letters that a search found in each of the two.
    pub fn lit_parts(&self) -> (Vec<usize>, Vec<usize>) {
        let long = self.parts().0.chars().count();
        let (session, host): (Vec<_>, Vec<_>) = self.lit.iter().partition(|at| **at < long);
        (session, host.into_iter().map(|at| at - long).collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Rows down, or up if negative.
    Down(isize),
    /// Panes to the right, or to the left if negative, in a session that has them side by side.
    Right(isize),
    /// To the next pane in reading order, or the one before. Goes round at the ends.
    Next,
    Previous,
    First,
    Last,
}

/// What a folder has instead of the name of a pane.
const NEW: &str = "new session";

#[derive(Debug, Default)]
pub struct Rows {
    /// In the order of the lines below.
    sessions: Vec<Session>,
    /// The windows on top, in order. All others are below.
    top: Vec<u32>,
    folders: Vec<PathBuf>,
    query: String,
    groups: Vec<Group>,
    /// The best match of a search.
    first: Option<Item>,
    cursor: Option<Item>,
    beside: bool,
    /// The panes that sleep are listed beside the terminal too.
    unfolded: bool,
    /// What was ended here, the last one at the end.
    ended: Vec<Ended>,
    /// Those of them that were seen asleep since. If one is awake after that, somebody woke it.
    slept: HashSet<u32>,
    /// The cursor went to another row because its own left the list, and no key has come since.
    strayed: bool,
}

impl Rows {
    pub fn new(unfolded: bool) -> Self {
        Self { unfolded, ..Self::default() }
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    #[cfg(test)]
    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    pub const fn cursor(&self) -> Option<&Item> {
        self.cursor.as_ref()
    }

    pub fn chosen(&self) -> Option<(&Group, &Row)> {
        let cursor = self.cursor.as_ref()?.anchor();
        self.groups.iter().find_map(|group| Some((group, group.rows.iter().find(|row| row.item == cursor)?)))
    }

    /// Whether the cursor is on this one, or on its session.
    pub fn is_chosen(&self, item: &Item) -> bool {
        match (&self.cursor, item) {
            (Some(Item::Session(from)), Item::Window(pane) | Item::Split(pane)) => {
                !self.is_over_item(item) && self.session_of(*from).is_some_and(|session| session.has(*pane))
            }
            (cursor, item) => cursor.as_ref() == Some(item),
        }
    }

    /// Where Enter goes: for a session or a window, to the shell where its user was last.
    pub fn target(&self) -> Option<Item> {
        let shells: Vec<_> = match self.cursor {
            Some(Item::Session(pane)) => self.session_of(pane)?.shells().collect(),
            Some(Item::Window(pane)) => self.window_of(pane)?.shells().collect(),
            _ => return self.cursor.clone(),
        };
        let shells = shells.into_iter().filter(|shell| !self.is_ended(shell.pane));
        shells.min_by_key(|shell| shell.use_order()).map(|shell| Item::Window(shell.pane))
    }

    fn window_of(&self, pane: u32) -> Option<&Entry> {
        self.sessions.iter().flat_map(|session| &session.entries).find(|entry| entry.has(pane))
    }

    fn session_of(&self, pane: u32) -> Option<&Session> {
        self.sessions.iter().find(|session| session.has(pane))
    }

    /// The name of the session of this pane, and its panes that weren't ended here.
    pub fn whole(&self, pane: u32) -> Option<(&str, Vec<u32>)> {
        let session = self.session_of(pane)?;
        let panes = session.shells().map(|shell| shell.pane).filter(|pane| !self.is_ended(*pane)).collect();
        Some((&session.name, panes))
    }

    /// The window of this pane, by its first one.
    pub fn window(&self, pane: u32) -> Option<u32> {
        self.window_of(pane).map(|window| window.pane)
    }

    /// The shells of the window of this pane that weren't ended here.
    pub fn shells(&self, pane: u32) -> Vec<u32> {
        let shells = self.window_of(pane).into_iter().flat_map(Entry::shells);
        shells.map(|shell| shell.pane).filter(|pane| !self.is_ended(*pane)).collect()
    }

    /// How many windows have any of these.
    pub fn count_windows_with(&self, panes: &[u32]) -> usize {
        let entries = self.sessions.iter().flat_map(|session| &session.entries);
        entries.filter(|entry| panes.iter().any(|pane| entry.has(*pane))).count()
    }

    /// How many windows are left in the session of this pane.
    pub fn count_windows(&self, pane: u32) -> usize {
        self.session_of(pane).map_or(0, |one| one.entries.iter().filter(|entry| !self.is_over_entry(entry)).count())
    }

    /// Whether other windows are left in the session of this one.
    pub fn has_others(&self, pane: u32) -> bool {
        self.count_windows(pane) > 1
    }

    pub fn is_ended(&self, pane: u32) -> bool {
        self.ended.iter().any(|ended| ended.panes.contains(&pane))
    }

    /// Whether all its shells were ended here.
    fn is_over_entry(&self, entry: &Entry) -> bool {
        entry.shells().all(|shell| self.is_ended(shell.pane))
    }

    /// Whether this was ended here: a shell, or a window with all it had.
    pub fn is_over_item(&self, item: &Item) -> bool {
        match item {
            Item::Window(pane) => self.window_of(*pane).is_some_and(|entry| self.is_over_entry(entry)),
            Item::Split(pane) => self.is_ended(*pane),
            _ => false,
        }
    }

    /// Crosses these out. If the cursor was on one of them, it goes on to the next.
    pub fn end(&mut self, name: String, is_session: bool, mut panes: Vec<u32>) {
        panes.retain(|pane| !self.is_ended(*pane) && self.session_of(*pane).is_some());
        if panes.is_empty() {
            return;
        }
        let all: Vec<_> = self.lines().concat().into_iter().cloned().collect();
        let shells = self.sessions.iter().flat_map(Session::shells);
        self.slept.extend(shells.filter(|shell| panes.contains(&shell.pane) && !shell.awake).map(|shell| shell.pane));
        let windows = self.count_windows_with(&panes);
        self.ended.push(Ended { name, is_session, count: panes.len(), windows, panes });
        self.arrange();
        let is_left = |item: &&Item| !self.is_over_item(item);
        let cursor = self.cursor.as_ref().map(Item::anchor);
        if let Some(at) = all.iter().position(|item| Some(item) == cursor.as_ref()) {
            let is_window = |item: &&Item| is_left(item) && matches!(item, Item::Window(_) | Item::Split(_));
            let (before, after) = all.split_at(at);
            let next = after.iter().find(is_window).or_else(|| before.iter().rev().find(is_window));
            let is_over = !is_left(&&all[at]);
            let next = next.or_else(|| all.iter().find(is_left)).cloned();
            if is_over || matches!(self.cursor, Some(Item::Session(_))) {
                self.cursor = next;
            }
        }
    }

    /// Has back what was ended last, and puts the cursor there. False if there's nothing.
    pub fn undo(&mut self) -> bool {
        let Some(Ended { is_session, panes, .. }) = self.ended.pop() else { return false };
        self.slept.retain(|pane| !panes.contains(pane));
        self.arrange();
        let shows = |item: &Item| self.entries().any(|row| row.item == *item);
        let back = |pane: u32| {
            let window = self.window_of(pane)?;
            let is_whole = window.shells().all(|shell| panes.contains(&shell.pane));
            Some(if is_whole { Item::Window(window.pane) } else { Item::Split(pane) })
        };
        if let Some(item) = panes.iter().filter_map(|pane| back(*pane)).find(shows) {
            self.cursor = Some(match item {
                Item::Window(pane) if is_session => Item::Session(pane),
                item => item,
            });
        }
        true
    }

    /// What to say of all that was ended. None if nothing was.
    pub fn farewell(&self) -> Option<String> {
        let several = |count: usize| format!("{count} window{}", if count == 1 { "" } else { "s" });
        match self.ended.as_slice() {
            [] => None,
            [Ended { name, is_session, panes, count, windows }] if panes.len() == *count => {
                let count = match count {
                    _ if *is_session => format!(", {}", several(*windows)),
                    1 => String::new(),
                    all => format!(", {all} shells"),
                };
                Some(format!("Ended {name}{count}"))
            }
            all => {
                let panes: HashSet<_> = all.iter().flat_map(|one| &one.panes).collect();
                let entries = self.sessions.iter().flat_map(|session| &session.entries);
                let touched = entries.filter(|entry| panes.iter().any(|pane| entry.has(**pane)));
                let touched: Vec<_> = touched.collect();
                let are_whole = touched.iter().all(|entry| self.is_over_entry(entry));
                Some(if are_whole {
                    format!("Ended {}", several(touched.len()))
                } else {
                    format!("Ended {} shell{}", panes.len(), if panes.len() == 1 { "" } else { "s" })
                })
            }
        }
    }

    /// Forgets what was ended, and returns the panes. From now on nobody can have them back.
    pub fn take_ended(&mut self) -> Vec<u32> {
        self.slept.clear();
        let panes: Vec<_> = std::mem::take(&mut self.ended).into_iter().flat_map(|ended| ended.panes).collect();
        self.arrange();
        panes
    }

    /// Drops those that are gone by now, and those that somebody woke since: they belong to whoever is in there.
    fn follow_ended(&mut self) {
        let entries: Vec<_> = self.sessions.iter().flat_map(Session::shells).collect();
        let Self { ended, slept, .. } = self;
        for one in ended.iter_mut() {
            one.panes.retain(|pane| {
                entries.iter().any(|entry| entry.pane == *pane && !(entry.awake && slept.contains(pane)))
            });
        }
        ended.retain(|one| !one.panes.is_empty());
        let is_ended = |pane: u32| ended.iter().any(|one| one.panes.contains(&pane));
        *slept = entries.iter().filter(|entry| !entry.awake && is_ended(entry.pane)).map(|entry| entry.pane).collect();
    }

    /// How many windows and folders it lists.
    pub fn count(&self) -> usize {
        self.entries().filter(|row| !matches!(row.item, Item::Split(_))).count()
    }

    /// Puts all in order. The cursor goes to the pane where the user was before this one, so opening the panel and
    /// Enter goes back and forth.
    pub fn sort(&mut self) {
        self.query.clear();
        self.order();
        self.cursor = self.before_this();
        self.strayed = false;
    }

    /// By machine, session and number. On each machine, the panes that are awake and need their user come first.
    /// Neither the last use nor what a program prints matters.
    pub fn order(&mut self) {
        self.sessions.sort_by_cached_key(Session::place);
        self.top.clear();
        for machine in self.sessions.chunk_by(|one, next| one.host == next.host) {
            let awake = machine.iter().flat_map(|session| &session.entries).filter(|entry| entry.awake);
            let (needs, others): (Vec<_>, Vec<_>) = awake.partition(|entry| entry.sign == Some(Sign::Needs));
            self.top.extend(needs.into_iter().chain(others).map(|entry| entry.pane));
        }
        self.arrange();
    }

    /// The windows that are awake, by their last use, each by the shell where one goes to it: see `stop`.
    pub fn by_use(&self) -> Vec<u32> {
        let entries = self.sessions.iter().flat_map(|session| &session.entries);
        let stops = entries.filter_map(|entry| Some((entry, self.stop(entry).filter(|stop| stop.awake)?)));
        let mut awake: Vec<_> = stops.collect();
        awake.sort_by_key(|(entry, _)| entry.use_order());
        awake.into_iter().map(|(_, stop)| stop.pane).collect()
    }

    /// Only the windows of these panes, in this order, as they look beside the terminal, with the cursor on that of
    /// `lit`. The machine is in the row, since a heading goes over several.
    pub fn only(&self, panes: &[u32], lit: u32) -> Self {
        let mut top = vec![];
        for window in panes.iter().filter_map(|pane| self.window(*pane)) {
            if !top.contains(&window) {
                top.push(window);
            }
        }
        let mut only = Self { sessions: self.sessions.clone(), top, beside: true, ..Self::default() };
        only.arrange();
        only.groups.iter_mut().for_each(|group| group.is_headed = false);
        only.light(lit);
        only
    }

    /// Puts the cursor on the window of this pane, wherever it's listed.
    pub fn light(&mut self, pane: u32) {
        self.cursor = Some(Item::Window(self.window(pane).unwrap_or(pane)));
    }

    /// A search has no headings, since it's sorted by how well each one matches.
    fn has_headings(&self) -> bool {
        !self.is_searching() && self.sessions.windows(2).any(|two| two[0].host != two[1].host)
    }

    /// Takes the sessions as they are now, and leaves each pane in its place. A new one that is awake goes after the
    /// others of its machine on top, and a new session below goes first. Beside the terminal a pane that wakes also
    /// goes to the top, or it would be behind the line of those that sleep, though its user may be in it.
    pub fn follow(&mut self, now: Vec<Session>) {
        let entries = self.sessions.iter().flat_map(|session| &session.entries).filter(|entry| entry.is_split());
        let before = entries.map(|entry| (entry.pane, entry.shells().map(|shell| shell.pane).collect())).collect();
        let known: HashSet<_> =
            self.sessions.iter().flat_map(|session| &session.entries).map(|entry| entry.pane).collect();
        let mut now: Vec<_> = now.into_iter().map(Some).collect();
        let mut take = |is_it: &dyn Fn(&Session) -> bool| {
            now.iter_mut().find(|session| session.as_ref().is_some_and(is_it)).and_then(Option::take)
        };
        let mut kept: Vec<_> = self.sessions.iter().map(|before| take(&|one| one.key == before.key)).collect();
        // It may have another name now.
        for (before, after) in self.sessions.iter().zip(&mut kept) {
            if after.is_none() {
                *after = take(&|one| before.entries.iter().any(|entry| one.has(entry.pane)));
            }
        }
        self.sessions = kept.into_iter().flatten().collect();
        for new in now.into_iter().flatten().rev() {
            let first = self.sessions.iter().position(|session| session.host == new.host);
            self.sessions.insert(first.unwrap_or(self.sessions.len()), new);
        }
        self.name_again(&before);
        self.raise(|rows, pane| rows.beside || !known.contains(&pane));
        self.follow_ended();
        self.rearrange();
    }

    /// A window goes by its first pane, which may be another one now: the first may have ended, or is a window of its own.
    /// `before` has the shells of each that had several.
    fn name_again(&mut self, before: &HashMap<u32, Vec<u32>>) {
        let window = |pane: &u32| {
            let others = before.get(pane).into_iter().flatten();
            iter::once(pane).chain(others).find_map(|pane| self.window(*pane))
        };
        let top: Vec<_> = self.top.iter().filter_map(window).collect();
        let cursor = match &self.cursor {
            Some(Item::Window(pane)) => window(pane).map(Item::Window),
            Some(Item::Session(pane)) => window(pane).map(Item::Session),
            Some(Item::Split(pane)) => {
                self.window_of(*pane).filter(|window| !window.is_split()).map(|window| Item::Window(window.pane))
            }
            _ => None,
        };
        self.cursor = cursor.or_else(|| self.cursor.take());
        self.top.clear();
        for pane in top {
            if !self.top.contains(&pane) {
                self.top.push(pane);
            }
        }
    }

    /// Moves these panes to the top, if they're awake, after the others of their machine.
    fn raise(&mut self, is_one: impl Fn(&Self, u32) -> bool) {
        let entries = self.sessions.iter().flat_map(|session| &session.entries).filter(|entry| entry.awake);
        let is_more = |pane: &u32| !self.top.contains(pane) && is_one(self, *pane);
        let more: Vec<_> = entries.map(|entry| entry.pane).filter(is_more).collect();
        for pane in more {
            let host = |pane: u32| self.sessions.iter().find(|one| one.has(pane)).map(|one| &one.host);
            let last = self.top.iter().rposition(|one| host(*one) == host(pane));
            self.top.insert(last.map_or(self.top.len(), |last| last + 1), pane);
        }
    }

    /// Tells whether the panel is beside the terminal. A pane that woke before that stayed in its place, and would now
    /// be behind the line of those that sleep.
    pub fn set_beside(&mut self, beside: bool) {
        if beside == self.beside {
            return;
        }
        self.beside = beside;
        if beside {
            self.raise(|_, _| true);
        }
        self.arrange();
        if self.chosen().is_none() && self.cursor.is_some() {
            self.cursor = if self.is_searching() { self.best() } else { self.before_this() };
        }
    }

    pub const fn is_beside(&self) -> bool {
        self.beside
    }

    /// Since when each of those that show is as it is.
    pub fn times(&self) -> impl Iterator<Item = u64> {
        self.entries().filter_map(|row| row.entry.since)
    }

    /// The windows on top, in order, each by the shell where one goes to it, without those that were ended here, and
    /// the one of them where the user is.
    pub fn top(&self) -> (Vec<u32>, Option<u32>) {
        let stops = self.on_top().filter_map(|(_, entry)| Some((self.stop(entry)?.pane, entry.here)));
        let stops: Vec<_> = stops.collect();
        let here = stops.iter().find(|(_, here)| *here).map(|(stop, _)| *stop);
        (stops.into_iter().map(|(stop, _)| stop).collect(), here)
    }

    /// The shell by which somebody goes to this window who only means the window: the one where its user is or was
    /// last, of those that weren't ended here. But one that sleeps comes before all: going to a window wakes every
    /// shell that it shows, so whoever leaves out what sleeps leaves out the whole window.
    fn stop<'a>(&self, entry: &'a Entry) -> Option<&'a Entry> {
        let shells = entry.shells().filter(|shell| !self.is_ended(shell.pane));
        shells.min_by_key(|shell| (shell.awake, shell.use_order()))
    }

    /// The same for the window of this pane.
    pub fn stop_of(&self, pane: u32) -> Option<u32> {
        self.window_of(pane).and_then(|window| self.stop(window)).map(|stop| stop.pane)
    }

    /// The shell where the user is.
    pub fn here(&self) -> Option<&Entry> {
        self.sessions.iter().flat_map(Session::shells).find(|entry| entry.here)
    }

    /// The line of the panes that sleep, unless they're listed. It stays when the last of them was ended here, since
    /// the list would move.
    pub fn fold(&self) -> Option<Fold> {
        let count = |session| self.below(session).filter(|entry| !self.is_over_entry(entry)).count();
        let below: Vec<_> = self.sessions.iter().map(count).filter(|n| *n > 0).collect();
        let is_there = self.sessions.iter().any(|session| self.below(session).next().is_some());
        let here = self.sessions.iter().flat_map(|session| &session.entries).find(|entry| entry.here);
        let has_here = here.is_some_and(|here| !self.top.contains(&here.pane));
        let fold = Fold { windows: below.iter().sum(), sessions: below.len(), is_open: self.unfolded, has_here };
        (self.beside && !self.is_searching() && is_there).then_some(fold)
    }

    /// Lists the panes that sleep, or no longer, and returns which. The cursor goes along.
    pub fn toggle_fold(&mut self) -> bool {
        self.unfolded = !self.unfolded;
        self.arrange();
        let first = self.groups.iter().position(|group| group.is_line);
        self.cursor = first.and_then(|group| self.last_used_in(group)).or(Some(Item::Fold));
        self.unfolded
    }

    pub const fn is_lost(&self) -> bool {
        self.is_searching() && self.groups.is_empty()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_folders(&mut self, folders: Vec<PathBuf>) {
        if folders != self.folders {
            self.folders = folders;
            self.rearrange();
        }
    }

    /// Shows what this finds, with the cursor on the best. If it's empty, shows everything, as when the panel opened.
    pub fn look_for(&mut self, query: &str) {
        if query.trim() == self.query {
            return; // the cursor stays where its user moved it
        }
        query.trim().clone_into(&mut self.query);
        self.arrange();
        self.cursor = if self.is_searching() { self.best() } else { self.before_this() };
        self.strayed = false;
    }

    pub const fn is_searching(&self) -> bool {
        !self.query.is_empty()
    }

    pub fn point_to(&mut self, item: Item) {
        self.cursor = Some(item);
        self.strayed = false;
    }

    /// Searches again. The cursor stays where it was, or near.
    fn rearrange(&mut self) {
        let cursor = self.cursor.as_ref().map(Item::anchor);
        let place = self.lines().iter().position(|line| cursor.as_ref().is_some_and(|one| line.contains(&one)));
        self.arrange();
        let is_on_fold = self.cursor == Some(Item::Fold) && self.fold().is_some();
        let is_ended = cursor.as_ref().is_some_and(|cursor| self.is_over_item(cursor));
        if is_ended || self.chosen().is_none() && !is_on_fold {
            let lines = self.lines();
            let near = place.and_then(|place| lines.get(place.min(lines.len().saturating_sub(1))));
            self.cursor = near.and_then(|line| self.last_used(line)).or_else(|| self.best());
            self.strayed |= cursor.is_some() && self.cursor.as_ref().map(Item::anchor) != cursor;
        }
    }

    /// Whether the cursor moved by itself since its user last put it somewhere, with a key, a click or a search. They
    /// may not have seen that yet, so a key that does something to the row is for the one that left.
    pub const fn take_strayed(&mut self) -> bool {
        std::mem::replace(&mut self.strayed, false)
    }

    fn arrange(&mut self) {
        self.groups = if self.is_searching() { self.found() } else { self.listed() };
        let first = self.entries().find(|row| !row.entry.ended).map(|row| row.item.clone());
        self.first = first;
        if self.is_searching() {
            // A stable sort, so equal matches stay in place. Folders come after all panes.
            self.groups.sort_by_key(|group| (matches!(group.rows[0].item, Item::Folder(_)), group.is_below));
        }
    }

    fn on_top(&self) -> impl Iterator<Item = (&Session, &Entry)> {
        self.top.iter().filter_map(|pane| {
            self.sessions
                .iter()
                .find_map(|session| Some((session, session.entries.iter().find(|entry| entry.pane == *pane)?)))
        })
    }

    fn below<'a>(&'a self, session: &'a Session) -> impl Iterator<Item = &'a Entry> {
        session.entries.iter().filter(|entry| !self.top.contains(&entry.pane))
    }

    /// The entry with whether it was ended here.
    fn marked(&self, entry: &Entry) -> Entry {
        Entry { ended: self.is_over_entry(entry), ..entry.clone() }
    }

    /// The lines of its shells, if it has several.
    fn lines_of<'a>(&'a self, entry: &'a Entry) -> impl Iterator<Item = Row> + 'a {
        let line =
            |split: &Entry| Row { item: Item::Split(split.pane), entry: self.marked(split), lit: Lit::default() };
        entry.splits.iter().map(line)
    }

    fn is_over(&self, session: &Session) -> bool {
        session.entries.iter().all(|entry| self.is_over_entry(entry))
    }

    /// What to show without a search.
    fn listed(&self) -> Vec<Group> {
        let is_headed = self.has_headings();
        let group = |session: &Session, is_line: bool, entries: Vec<&Entry>| {
            let row =
                |entry: &&Entry| Row { item: Item::Window(entry.pane), entry: self.marked(entry), lit: Lit::default() };
            let lines = entries.iter().filter(|_| !is_line).flat_map(|entry| self.lines_of(entry));
            let rows = entries.iter().map(row).chain(lines).collect();
            let is_over = self.is_over(session);
            let (name, host) = (session.name.clone(), session.host.clone());
            let is_card = self.beside && !is_line;
            Group { name, host, lit: vec![], is_below: is_line, is_line, is_card, is_headed, is_over, rows }
        };
        let top = self.on_top().map(|(session, entry)| group(session, false, vec![entry]));
        let shown = if self.beside && !self.unfolded { &[] } else { self.sessions.as_slice() };
        let lines = shown.iter().filter_map(|session| {
            let entries: Vec<_> = self.below(session).collect();
            (!entries.is_empty()).then(|| group(session, true, entries))
        });
        top.chain(lines).collect()
    }

    fn found(&self) -> Vec<Group> {
        let below = self.sessions.iter().flat_map(|session| self.below(session).map(move |entry| (session, entry)));
        let mut top: Vec<_> = self.on_top().collect();
        top.sort_by_key(|(_, entry)| (!entry.here, Reverse(entry.visited)));
        let windows = top.into_iter().chain(below);
        let mut found: Vec<_> = windows.filter_map(|(session, entry)| self.find_window(session, entry)).collect();
        found.extend(self.folders.iter().filter_map(|folder| self.find_folder(folder)));
        // A stable sort, so equal matches stay in place. How far apart the letters are isn't looked at, since the last
        // use says more. A folder comes after every pane, however well it matches, so that Enter never begins a session
        // by surprise.
        found.sort_by_cached_key(|((rank, [all, _]), group)| {
            let Row { item, entry, .. } = &group.rows[0];
            (matches!(item, Item::Folder(_)), *rank, *all, !has_all_of(&self.query, &entry.name))
        });
        found.into_iter().map(|(_, group)| group).collect()
    }

    /// A window that matches shows with all its shells. Else it shows with those that do.
    fn find_window(&self, session: &Session, entry: &Entry) -> Option<(Order, Group)> {
        let whole = self.find_entry(session, entry);
        if !entry.is_split() {
            return whole;
        }
        let mut found: Vec<_> = entry.splits.iter().filter_map(|split| self.find_entry(session, split)).collect();
        for (_, group) in &mut found {
            for row in &mut group.rows {
                row.item = Item::Split(row.entry.pane);
            }
        }
        let order = whole.iter().chain(&found).map(|(order, _)| *order).min()?;
        if let Some((_, mut group)) = whole {
            group.rows.extend(self.lines_of(entry));
            return Some((order, group));
        }
        let mut group = found.first()?.1.clone();
        group.is_below = !self.top.contains(&entry.pane);
        group.is_card = self.beside && !group.is_below;
        let window = Row { item: Item::Window(entry.pane), entry: self.marked(entry), lit: Lit::default() };
        group.rows = iter::once(window).chain(found.into_iter().flat_map(|(_, group)| group.rows)).collect();
        Some((order, group))
    }

    fn find_entry(&self, session: &Session, entry: &Entry) -> Option<(Order, Group)> {
        let long = session.name.chars().count();
        let Entry { name, title, host, folder, .. } = entry;
        let number = entry.digits();
        let host = if *host { title.as_str() } else { "" };
        // Each name in a line of its own, the machine's too. The line break is as long as the dot that it replaces, so
        // places stay right.
        let text = format!("{}:{number}\n{name}\n{host}", session.name.replace(" · ", "\n·\n"));
        let (Match { order, hits }, in_folder) = find(&self.query, &text, long)
            .map(|found| (found, vec![]))
            .or_else(|| find_with_folder(&self.query, &text, long, folder))?;
        let part = |from: usize, to: usize| {
            hits.iter().filter(|hit| (from..to).contains(*hit)).map(|hit| hit - from).collect::<Vec<_>>()
        };
        let at_name = long + 2 + number.len();
        let at_title = at_name + name.chars().count() + 1;
        let lit = Lit {
            number: part(long + 1, at_name - 1),
            name: part(at_name, at_title - 1),
            title: part(at_title, usize::MAX),
            folder: in_folder,
        };
        let row = Row { item: Item::Window(entry.pane), entry: self.marked(entry), lit };
        let (name, host) = (session.name.clone(), session.host.clone());
        let (lit, is_below) = (part(0, long), !self.top.contains(&entry.pane));
        let is_card = self.beside && !is_below;
        let (is_over, rows) = (self.is_over(session), vec![row]);
        Some((order, Group { name, host, lit, is_below, is_line: false, is_card, is_headed: false, is_over, rows }))
    }

    fn find_folder(&self, folder: &Path) -> Option<(Order, Group)> {
        let name = folder.file_name()?.to_string_lossy().into_owned();
        let Match { order, hits: lit } = find(&self.query, &name, name.chars().count())?;
        let entry = Entry { name: NEW.into(), ..Entry::default() };
        let row = Row { item: Item::Folder(folder.into()), entry, lit: Lit::default() };
        let [is_below, is_line, is_card, is_headed, is_over] = [false; 5];
        Some((order, Group { name, host: None, lit, is_below, is_line, is_card, is_headed, is_over, rows: vec![row] }))
    }

    /// Where Enter goes. First the session with the best match, then its pane with the best match, then one whose whole
    /// name was typed. If only the name of the session matched, they're equal: then the last used pane that is awake
    /// and isn't the current one, or else the current one. So Enter only wakes a pane if there's no other.
    fn best(&self) -> Option<Item> {
        let first = self.first.as_ref()?;
        let Item::Window(pane) = *first else { return Some(first.clone()) };
        let session = self.sessions.iter().find(|session| session.has(pane))?;
        let rows = self.entries().filter(|row| !row.entry.ended);
        let rows = rows.filter(|row| matches!(row.item, Item::Window(pane) | Item::Split(pane) if session.has(pane)));
        // One of several shells only if it matches better than its window.
        let best =
            rows.filter_map(|row| Some((row, self.find_entry(session, &row.entry)?.0))).min_by_key(|(row, order)| {
                let is_part = matches!(row.item, Item::Split(_));
                let entry = &row.entry;
                (*order, !has_all_of(&self.query, &entry.name), is_part, entry.effort(), entry.use_order())
            });
        best.map(|(row, _)| row.item.clone())
    }

    /// The lines that up and down go through: rows, the shells of a window below it, sessions with their panes side by side, and the line of those that
    /// sleep. What was ended is in none.
    fn lines(&self) -> Vec<Vec<&Item>> {
        let mut lines: Vec<Vec<_>> = vec![];
        for group in &self.groups {
            let mut items = group.rows.iter().filter(|row| !row.entry.ended).map(|row| &row.item);
            if group.is_line {
                lines.push(items.collect());
            } else {
                lines.extend(items.by_ref().map(|item| vec![item]));
            }
        }
        if self.fold().is_some() {
            lines.push(vec![&Item::Fold]);
        }
        lines.retain(|line| !line.is_empty());
        lines
    }

    fn entries(&self) -> impl Iterator<Item = &Row> {
        self.groups.iter().flat_map(|group| &group.rows)
    }

    /// The one of these that was used last, or the first.
    fn last_used(&self, line: &[&Item]) -> Option<Item> {
        if *line == [&Item::Fold] {
            return Some(Item::Fold);
        }
        let rows = self.entries().filter(|row| line.contains(&&row.item));
        rows.min_by_key(|row| row.entry.use_order()).map(|row| row.item.clone())
    }

    /// The pane where the user was before the current one, which may sleep. Beside the terminal it's one of those on
    /// top, if there are any, since the list would scroll to one that sleeps and Enter would wake it.
    fn before_this(&self) -> Option<Item> {
        let only_top = self.beside && !self.top.is_empty();
        let groups = self.groups.iter().filter(|group| !(only_top && group.is_line));
        let rows = groups.flat_map(|group| &group.rows).filter(|row| !row.entry.ended);
        let rows = rows.filter(|row| !matches!(row.item, Item::Split(_)));
        let before = rows.min_by_key(|row| (row.entry.here, row.entry.use_order()));
        before.map(|row| row.item.clone())
    }

    /// The last used pane of this group, where a click on the group's name goes.
    pub fn last_used_in(&self, group: usize) -> Option<Item> {
        let rows = self.groups.get(group)?.rows.iter().filter(|row| !row.entry.ended);
        let items: Vec<_> = rows.map(|row| &row.item).collect();
        self.last_used(&items)
    }

    pub fn go(&mut self, step: Step) {
        let Some(cursor) = &self.cursor else { return };
        let is_on_session = matches!(cursor, Item::Session(_));
        let cursor = &cursor.anchor();
        let lines = self.lines();
        let Some(line) = lines.iter().position(|line| line.contains(&cursor)) else { return };
        let last = lines.len() - 1;
        let to = |line: usize| self.last_used(&lines[line]);
        let next = match step {
            Step::Down(rows) => {
                let next = line.saturating_add_signed(rows).min(last);
                if next == line { None } else { to(next) }
            }
            Step::Right(1..) if is_on_session => Some(cursor.clone()),
            // The window of a shell is to the left of it.
            Step::Right(..=-1) if matches!(cursor, Item::Split(_)) && !self.is_searching() => {
                let Item::Split(pane) = *cursor else { return };
                self.window_of(pane).map(|window| Item::Window(window.pane))
            }
            Step::Right(windows) => {
                let at = lines[line].iter().position(|item| *item == cursor).unwrap_or(0);
                // The name of the session is to the left of its first pane.
                if let (0, ..0, Item::Window(pane)) = (at, windows, cursor)
                    && !self.is_searching()
                    && self.has_others(*pane)
                {
                    self.cursor = Some(Item::Session(*pane));
                    return;
                }
                lines[line].get(at.saturating_add_signed(windows)).map(|item| (*item).clone())
            }
            Step::First => to(0),
            Step::Last => to(last),
            Step::Next | Step::Previous => {
                let all = lines.concat();
                let at = all.iter().position(|item| *item == cursor).unwrap_or(0);
                let next = if step == Step::Next { at + 1 } else { at + all.len() - 1 };
                Some(all[next % all.len()].clone())
            }
        };
        self.cursor = next.or_else(|| self.cursor.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a session from text such as `garden!9 code term*5`: its name and its panes, `!` for those that are awake,
    /// and the time of the last use. The panes are numbered from `first`.
    fn session(first: u32, name: &str, windows: &[(&str, bool, u64)]) -> Session {
        let entry = |(index, (name, awake, visited)): (u32, &(&str, bool, u64))| Entry {
            pane: first + index,
            number: index as usize + 1,
            name: (*name).into(),
            awake: *awake,
            visited: *visited,
            ..Entry::default()
        };
        let entries = (0..).zip(windows).map(entry).collect();
        Session { key: name.into(), name: name.into(), entries, ..Session::default() }
    }

    #[test]
    fn plain_ones_are_found_by_what_runs_there_and_by_their_folder_and_stay_in_their_place() {
        let plain = |pane, program: &str, folder: &str, visited| {
            let mut session = session(pane, &format!("docs-{pane}"), &[(folder, true, visited)]);
            session.name = program.into();
            session.entries[0].number = 0;
            session
        };
        let mut rows = Rows::default();
        rows.follow(vec![plain(1, "zsh", "~/docs", 9), plain(2, "zsh", "~/site", 8), plain(3, "vim", "~/docs", 7)]);
        rows.sort();
        for (query, pane) in [("site", 2), ("vim", 3), ("zsh docs", 1), ("docs vim", 3)] {
            rows.look_for(query);
            assert_eq!(rows.cursor(), Some(&Item::Window(pane)), "{query}");
        }
        rows.look_for("si");
        let lit = &rows.chosen().unwrap().1.lit;
        assert_eq!((&lit.name[..], &lit.number[..]), (&[2, 3][..], &[][..]));
        rows.look_for("");
        rows.follow(vec![plain(3, "vim", "~/docs", 7), plain(2, "make", "~/site", 8), plain(1, "zsh", "~/docs", 9)]);
        assert_eq!(order(&rows), ["zsh", "make", "vim"], "whatever runs there now");
    }

    fn sessions() -> Vec<Session> {
        let mut sessions = vec![
            session(10, "attic", &[("code", false, 3), ("term", false, 4)]),
            session(20, "Barn", &[("code", false, 0), ("term", false, 0), ("pi", false, 0)]),
            session(30, "garden", &[("code", true, 50), ("term", false, 60), ("notes", true, 90)]),
            session(40, "garden-shed", &[("code", true, 70)]),
        ];
        sessions[2].entries[2].here = true;
        sessions
    }

    fn rows() -> Rows {
        let mut rows = Rows::default();
        rows.follow(sessions());
        rows.sort();
        rows
    }

    fn at(rows: &Rows) -> String {
        rows.chosen().map_or_default(|(group, row)| match &row.item {
            Item::Folder(folder) => folder.display().to_string(),
            _ => format!("{}:{}", group.name, row.entry.number),
        })
    }

    fn after(rows: &mut Rows, steps: &[Step]) -> Vec<String> {
        let walk = |step: &Step| {
            rows.go(*step);
            at(rows)
        };
        steps.iter().map(walk).collect()
    }

    fn order(rows: &Rows) -> Vec<String> {
        let name = |group: &Group| format!("{}{}", group.name, if group.is_line { " -" } else { "" });
        rows.groups().iter().map(name).collect()
    }

    #[test]
    fn beside_the_terminal_there_is_what_is_awake_and_how_many_sleep() {
        let mut rows = rows();
        rows.set_beside(true);
        assert_eq!(order(&rows), ["garden", "garden", "garden-shed"]);
        assert!(rows.groups().iter().all(|group| group.is_card));
        assert_eq!(rows.fold(), Some(Fold { windows: 6, sessions: 3, is_open: false, has_here: false }));
        assert_eq!(at(&rows), "garden-shed:1", "where the user was before, of those that show");
        assert_eq!(after(&mut rows, &[Step::Last]), [""]);
        assert_eq!(rows.cursor(), Some(&Item::Fold), "it's the last of them");
        rows.follow(sessions());
        assert_eq!(rows.cursor(), Some(&Item::Fold), "and stays there whatever happens");
        rows.toggle_fold();
        assert_eq!(order(&rows), ["garden", "garden", "garden-shed", "attic -", "Barn -", "garden -"]);
        assert_eq!(at(&rows), "attic:2", "the first that slept, where somebody was last");
        assert_eq!(after(&mut rows, &[Step::Last, Step::Next]), ["", "garden:1"], "and round");
        rows.toggle_fold();
        assert_eq!((rows.groups().len(), rows.cursor()), (3, Some(&Item::Fold)));
        rows.look_for("attic");
        assert_eq!((rows.groups().len(), rows.fold()), (2, None), "a search goes through them all");
        assert!(rows.groups().iter().all(|group| !group.is_card), "with a line for what sleeps");
        rows.look_for("");
        rows.sort();
        assert_eq!(rows.groups().len(), 3);
        rows.toggle_fold();
        rows.look_for("attic");
        rows.look_for("");
        rows.sort();
        assert_eq!(rows.groups().len(), 6, "it stays as it was left");
        assert_eq!(at(&rows), "garden-shed:1");
    }

    #[test]
    fn who_needs_its_user_is_on_top_when_it_opens_and_moves_nothing_later() {
        let mut rows = rows();
        let mut asks = sessions();
        asks[3].entries[0].sign = Some(Sign::Needs);
        let panes = |rows: &Rows| rows.entries().take(3).map(|row| row.entry.pane).collect::<Vec<_>>();
        rows.follow(asks);
        assert_eq!(panes(&rows), [30, 32, 40], "somebody may be about to click");
        rows.sort();
        assert_eq!(panes(&rows), [40, 30, 32]);
        assert_eq!(at(&rows), "garden-shed:1", "Enter still goes back to where they were");
    }

    /// The list may know a pane of another machine before it knows that it's awake.
    #[test]
    fn one_that_wakes_comes_out_of_those_that_sleep_and_moves_no_other() {
        let mut rows = rows();
        rows.set_beside(true);
        let panes = |rows: &Rows| rows.entries().map(|row| row.entry.pane).collect::<Vec<_>>();
        let (before, asleep) = (panes(&rows), rows.fold().unwrap().windows);
        let mut now = sessions();
        let one = now.iter_mut().flat_map(|session| &mut session.entries).find(|entry| !entry.awake).unwrap();
        one.awake = true;
        let pane = one.pane;
        rows.follow(now);
        assert_eq!(panes(&rows), [before, vec![pane]].concat());
        assert_eq!(rows.fold().unwrap().windows, asleep - 1);
    }

    #[test]
    fn one_that_woke_before_the_panel_was_pinned_is_not_behind_those_that_sleep() {
        let mut rows = rows();
        let mut now = sessions();
        now[1].entries[1].awake = true;
        rows.follow(now);
        assert_eq!(order(&rows), ["garden", "garden", "garden-shed", "attic -", "Barn -", "garden -"]);
        rows.set_beside(true);
        assert_eq!(order(&rows), ["garden", "garden", "garden-shed", "Barn"]);
        assert_eq!(rows.fold().unwrap().windows, 5);
    }

    #[test]
    fn enter_goes_back_to_the_last_one_though_the_window_that_shows_sleeps() {
        for beside in [false, true] {
            let mut rows = rows();
            rows.set_beside(beside);
            let mut now = sessions();
            let here = now.iter_mut().flat_map(|session| &mut session.entries).find(|entry| entry.here).unwrap();
            here.awake = false;
            rows.follow(now);
            rows.sort();
            assert_eq!(at(&rows), "garden-shed:1", "{beside}");
        }
    }

    #[test]
    fn a_search_with_nothing_found_has_nowhere_to_go() {
        let mut rows = rows();
        for beside in [false, true] {
            rows.set_beside(beside);
            rows.look_for("zzz");
            assert!(rows.is_lost() && rows.cursor().is_none());
            rows.go(Step::Next);
            assert_eq!(rows.cursor(), None);
            rows.look_for("");
            assert!(!rows.is_lost() && rows.chosen().is_some());
        }
    }

    #[test]
    fn those_awake_are_on_top_and_what_sleeps_is_below() {
        let rows = rows();
        assert_eq!(order(&rows), ["garden", "garden", "garden-shed", "attic -", "Barn -", "garden -"]);
        let panes: Vec<_> = rows.entries().map(|row| row.entry.pane).collect();
        assert_eq!(panes, [30, 32, 40, 10, 11, 20, 21, 22, 31], "and no window twice");
    }

    #[test]
    fn it_opens_on_the_window_before_this_one() {
        assert_eq!(at(&rows()), "garden-shed:1");
        let mut alone = Rows::default();
        alone.follow(vec![session(1, "a", &[("code", true, 1)])]);
        alone.sort();
        assert_eq!(at(&alone), "a:1");
        alone.follow(vec![]);
        assert_eq!((at(&alone), alone.count()), (String::new(), 0));
        alone.go(Step::Next);
        alone.sort();
    }

    #[test]
    fn up_and_down_go_by_rows_and_sideways_only_where_windows_are_side_by_side() {
        let mut rows = rows();
        let walked =
            after(&mut rows, &[Step::Down(1), Step::Right(-1), Step::Right(-1), Step::Right(1), Step::Right(1)]);
        // The third is the session, to the left of its first window.
        assert_eq!(walked, ["attic:2", "attic:1", "attic:1", "attic:1", "attic:2"], "first where somebody was last");
        assert_eq!(
            after(&mut rows, &[Step::Down(1), Step::Down(1), Step::Down(1)]),
            ["Barn:1", "garden:2", "garden:2"]
        );
        assert_eq!(after(&mut rows, &[Step::First, Step::Right(1), Step::Down(-1)]), ["garden:1"; 3]);
        assert_eq!(
            after(&mut rows, &[Step::Down(2), Step::Down(99), Step::Down(-99)]),
            ["garden-shed:1", "garden:2", "garden:1"]
        );
    }

    /// All windows in their order, those that were ended with a cross.
    fn crossed(rows: &Rows) -> Vec<String> {
        rows.entries().map(|row| format!("{}{}", if row.entry.ended { "x" } else { "" }, row.entry.pane)).collect()
    }

    fn end(rows: &mut Rows, name: &str, panes: &[u32]) {
        rows.end(name.into(), panes.len() > 1, panes.to_vec());
    }

    #[test]
    fn what_was_ended_stays_in_its_place_crossed_out_until_it_comes_back() {
        let mut rows = rows();
        rows.point_to(Item::Window(10));
        end(&mut rows, "attic:1", &[10]);
        assert_eq!(crossed(&rows), ["30", "32", "40", "x10", "11", "20", "21", "22", "31"]);
        assert_eq!((at(&rows).as_str(), rows.farewell().as_deref()), ("attic:2", Some("Ended attic:1")));
        assert_eq!(
            after(&mut rows, &[Step::Previous, Step::Next, Step::Right(-1)]),
            ["garden-shed:1", "attic:2", "attic:2"]
        );
        end(&mut rows, "attic:2", &[11]);
        assert_eq!((at(&rows).as_str(), rows.farewell().as_deref()), ("Barn:1", Some("Ended 2 windows")));
        assert!(rows.groups().iter().filter(|group| group.is_over).map(|group| &group.name).eq(["attic"]));
        rows.follow(sessions());
        assert_eq!(crossed(&rows)[3..5], ["x10", "x11"], "the list has them still");
        assert!(rows.undo() && at(&rows) == "attic:2", "the last one first");
        assert!(rows.undo() && at(&rows) == "attic:1" && !rows.undo());
        assert_eq!(crossed(&rows), ["30", "32", "40", "10", "11", "20", "21", "22", "31"]);
        assert_eq!(rows.farewell(), None);
    }

    #[test]
    fn a_session_goes_whole_and_comes_back_in_one_step() {
        let mut rows = rows();
        rows.point_to(Item::Window(20));
        rows.go(Step::Right(-1));
        assert_eq!(rows.cursor(), Some(&Item::Session(20)));
        assert!(
            [20, 21, 22].iter().all(|pane| rows.is_chosen(&Item::Window(*pane))) && !rows.is_chosen(&Item::Window(10))
        );
        assert_eq!(rows.whole(20), Some(("Barn", vec![20, 21, 22])));
        assert!(matches!(rows.target(), Some(Item::Window(20..=22))), "Enter goes to one of them");
        end(&mut rows, "Barn", &[20, 21, 22]);
        assert_eq!(rows.farewell().as_deref(), Some("Ended Barn, 3 windows"));
        assert_eq!(at(&rows), "garden:2");
        end(&mut rows, "garden:2", &[31]);
        assert_eq!((at(&rows).as_str(), rows.farewell().as_deref()), ("attic:2", Some("Ended 4 windows")));
        assert!(rows.undo() && rows.undo());
        assert_eq!(rows.cursor(), Some(&Item::Session(20)));
        assert_eq!(after(&mut rows, &[Step::Right(1), Step::Right(1)]), ["Barn:1", "Barn:2"], "and back into it");
    }

    /// Whoever wakes it has it, and the panel must not take it off the list under them.
    #[test]
    fn one_that_somebody_woke_or_ended_for_good_is_crossed_out_no_more() {
        let mut rows = rows();
        end(&mut rows, "garden-shed", &[40, 10, 11]);
        rows.follow(sessions());
        assert_eq!(crossed(&rows)[2..5], ["x40", "x10", "x11"], "40 is still on its way to sleep");
        let mut now = sessions();
        let entry = |now: &mut Vec<Session>, pane: u32, awake: bool| {
            now.iter_mut().flat_map(|session| &mut session.entries).find(|entry| entry.pane == pane).unwrap().awake =
                awake;
        };
        entry(&mut now, 40, false);
        entry(&mut now, 10, true);
        rows.follow(now.clone());
        assert!(rows.is_ended(40) && !rows.is_ended(10) && rows.is_ended(11));
        entry(&mut now, 40, true);
        now.retain(|session| session.name != "attic");
        rows.follow(now);
        assert_eq!((rows.farewell(), rows.take_ended()), (None, vec![]), "one woke, and the others are gone");
    }

    #[test]
    fn those_ended_are_not_counted_among_those_that_sleep() {
        let mut rows = rows();
        rows.set_beside(true);
        end(&mut rows, "attic:1", &[10]);
        assert_eq!(rows.fold().map(|fold| (fold.windows, fold.sessions)), Some((5, 3)));
        end(&mut rows, "all", &[11, 20, 21, 22, 31]);
        assert_eq!(rows.fold().map(|fold| fold.windows), Some(0), "but the line stays, or the list would move");
        assert_eq!(rows.take_ended(), [10, 11, 20, 21, 22, 31]);
    }

    #[test]
    fn tab_goes_to_the_next_window_as_the_list_reads() {
        let mut rows = rows();
        assert_eq!(at(&rows), "garden-shed:1");
        let walked = after(&mut rows, &[Step::Next; 9]);
        let wanted =
            ["attic:1", "attic:2", "Barn:1", "Barn:2", "Barn:3", "garden:2", "garden:1", "garden:3", "garden-shed:1"];
        assert_eq!(walked, wanted, "down those on top, along the lines, and round");
        let back = after(&mut rows, &[Step::Previous; 9]);
        let wanted =
            ["garden:3", "garden:1", "garden:2", "Barn:3", "Barn:2", "Barn:1", "attic:2", "attic:1", "garden-shed:1"];
        assert_eq!(back, wanted, "into a line from below, on its last window");
        rows.set_folders(vec!["/x/code".into()]);
        rows.look_for("code");
        assert_eq!(at(&rows), "garden-shed:1");
        let walked = after(&mut rows, &[Step::Next; 5]);
        assert_eq!(walked, ["garden:1", "attic:1", "Barn:1", "/x/code", "garden-shed:1"], "a folder where it shows");
        assert_eq!(after(&mut rows, &[Step::Previous; 2]), ["/x/code", "Barn:1"]);
    }

    #[test]
    fn an_ssh_window_is_found_by_its_host_and_no_other_by_its_title() {
        let mut all = sessions();
        for (entry, host) in all[0].entries.iter_mut().zip([true, false]) {
            (entry.title, entry.host) = ("anvil".into(), host);
        }
        let mut rows = Rows::default();
        rows.follow(all);
        rows.sort();
        rows.look_for("anv");
        assert_eq!((at(&rows).as_str(), rows.count()), ("attic:1", 1));
        assert_eq!(rows.chosen().unwrap().1.lit.title, [0, 1, 2]);
    }

    #[test]
    fn a_window_is_found_by_its_folder_after_those_found_by_their_names() {
        let mut all = sessions();
        all[0].entries[0].folder = "docs".into(); // attic:1, asleep
        all[2].entries[0].folder = "docs".into(); // garden:1, awake
        all[1].entries[2].name = "docs".into(); // Barn:3
        let mut rows = Rows::default();
        rows.follow(all);
        rows.sort();
        rows.look_for("docs");
        let found: Vec<_> = rows.entries().map(|row| (row.entry.pane, row.lit.folder.len())).collect();
        assert_eq!(found, [(30, 4), (22, 0), (10, 4)], "of those that sleep");
        assert_eq!(at(&rows), "Barn:3", "and Enter goes to the best of all");
        rows.look_for("attic docs");
        assert_eq!((at(&rows).as_str(), rows.count()), ("attic:1", 1), "a word in a name, another in the folder");
        assert_eq!(rows.chosen().unwrap().0.lit, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_search_gives_each_window_a_row_and_goes_to_the_best() {
        let mut rows = rows();
        for (query, wanted, count) in [
            ("shed", "garden-shed:1", 1),
            ("gar", "garden:1", 4), // the last used one that isn't the current one
            ("garden2", "garden:2", 1),
            ("bterm", "", 0),
            ("pi", "Barn:3", 1),
            ("attic", "attic:2", 2),
            ("code", "garden-shed:1", 4),
            ("term barn", "Barn:2", 1),
            ("nowhere", "", 0),
        ] {
            rows.look_for(query);
            assert_eq!((at(&rows).as_str(), rows.count()), (wanted, count), "{query}");
            assert!(rows.groups().iter().all(|group| !group.is_line));
        }
        rows.look_for("");
        assert_eq!((order(&rows).len(), rows.count(), at(&rows).as_str()), (6, 9, "garden-shed:1"));
    }

    #[test]
    fn a_search_has_those_awake_first_and_in_each_part_what_matches_best() {
        for beside in [false, true] {
            let mut rows = rows();
            rows.set_beside(beside);
            rows.set_folders(vec!["/x/code".into()]);
            rows.look_for("code");
            let found: Vec<_> = rows.groups().iter().map(|group| (group.name.as_str(), group.is_below)).collect();
            let below = [("attic", true), ("Barn", true)];
            assert_eq!(found, [&[("garden-shed", false), ("garden", false)], &below[..], &[("code", false)]].concat());
        }
    }

    #[test]
    fn the_name_of_a_session_wakes_a_window_only_if_nothing_else_is_there() {
        let best = |windows: &[(&str, bool, u64)], here: Option<usize>, query| {
            let mut yard = session(1, "yard", windows);
            if let Some(here) = here {
                yard.entries[here].here = true;
            }
            let mut rows = Rows::default();
            rows.follow(vec![yard]);
            rows.sort();
            rows.look_for(query);
            at(&rows)
        };
        let windows = [("zsh", true, 9), ("vim", false, 8), ("ssh", true, 3), ("top", true, 5)];
        assert_eq!(best(&windows, Some(0), "yard"), "yard:4", "the last one that is awake");
        assert_eq!(best(&windows, Some(3), "ya"), "yard:1");
        assert_eq!(best(&windows[..2], Some(0), "yard"), "yard:1", "here, and Enter only closes the panel");
        assert_eq!(best(&windows[..2], Some(0), "yard vim"), "yard:2", "it was asked for");
        assert_eq!(best(&windows[1..3], None, "yard"), "yard:2");
        assert_eq!(best(&[("zsh", false, 2), ("vim", false, 7)], None, "yard"), "yard:2", "all of it sleeps");
    }

    #[test]
    fn a_window_whose_whole_name_was_typed_comes_before_one_that_only_begins_with_it() {
        let mut rows = Rows::default();
        rows.follow(vec![session(
            1,
            "docs",
            &[("site-docs", false, 1), ("site-docs2", true, 9), ("Site-Docs", false, 5)],
        )]);
        rows.sort();
        for (query, wanted) in
            [("site docs", 3), ("docs site", 3), ("site-docs", 3), ("site docs2", 2), ("site doc", 2)]
        {
            rows.look_for(query);
            assert_eq!(rows.cursor(), Some(&Item::Window(wanted)), "{query}: the last used of those that match alike");
        }
        // In another session too.
        rows.follow(vec![
            session(1, "attic", &[("site-docs2", true, 9)]),
            session(2, "garden", &[("site-docs", false, 0)]),
        ]);
        rows.sort();
        for (query, wanted) in [("site docs", 2), ("site doc", 1)] {
            rows.look_for(query);
            assert_eq!(rows.cursor(), Some(&Item::Window(wanted)), "{query}");
            assert_eq!(order(&rows), ["attic", "garden"], "and the one that is awake is over it all the same");
        }
    }

    #[test]
    fn those_that_are_picked_out_keep_their_order_and_each_row_says_which_machine() {
        let mut far = session(1, "notes · box12", &[("code", true, 8), ("term", true, 9)]);
        far.host = Some("box12".into());
        let mut rows = Rows::default();
        rows.follow(vec![far, session(5, "garden", &[("code", true, 7), ("term", false, 0)])]);
        rows.sort();
        rows.set_beside(true);
        assert!(rows.groups().iter().all(|group| group.is_headed && group.parts().1.is_empty()));
        assert_eq!(rows.by_use(), [2, 1, 5]);
        let only = rows.only(&[2, 5, 1], 5);
        let said: Vec<_> = only.groups().iter().map(|group| (group.rows[0].entry.pane, group.parts())).collect();
        assert_eq!(
            said,
            [(2, ("notes", " · box12".into())), (5, ("garden", String::new())), (1, ("notes", " · box12".into()))]
        );
        assert!(only.groups().iter().all(|group| group.is_card) && only.is_chosen(&Item::Window(5)));
    }

    #[test]
    fn a_number_is_that_of_a_window_and_not_one_in_the_name_of_its_machine() {
        let mut far = session(1, "notes · box12", &[("code", true, 8), ("term", true, 9)]);
        far.host = Some("box12".into());
        let mut rows = Rows::default();
        rows.follow(vec![far, session(5, "notes", &[("code", false, 0), ("term", false, 0)])]);
        rows.sort();
        for (query, found) in [("notes 1", [1, 2, 5]), ("notes 2", [2, 1, 6]), ("notes box 1", [1, 2, 0])] {
            rows.look_for(query);
            let panes: Vec<_> = rows.entries().map(|row| row.entry.pane).collect();
            assert_eq!(panes[..], found[..panes.len()], "{query}");
            assert_eq!(rows.cursor(), Some(&Item::Window(found[0])), "{query}: of two, the last used");
        }
    }

    #[test]
    fn scattered_letters_find_the_last_used_session_first() {
        let mut rows = Rows::default();
        rows.follow(vec![
            session(1, "a-tic", &[("x", false, 0)]),
            session(10, "attic", &[("time", true, 5), ("term", true, 4)]),
        ]);
        rows.sort();
        rows.look_for("atc");
        assert_eq!(order(&rows), ["attic", "attic", "a-tic"]);
        assert_eq!(at(&rows), "attic:1");
        rows.look_for("attic tm");
        assert_eq!(at(&rows), "attic:1", "it was used last");
        rows.look_for("attic trm");
        assert_eq!((at(&rows).as_str(), rows.count()), ("attic:2", 1));
        rows.look_for("aterm");
        assert_eq!(rows.count(), 0, "letters of two names are no word");
    }

    #[test]
    fn a_few_letters_put_the_obvious_one_on_top() {
        let far = |first, name: &str, windows: &[(&str, bool, u64)]| {
            let mut far = session(first, &format!("{name} · meadow"), windows);
            far.host = Some("meadow".into());
            far
        };
        let mut rows = Rows::default();
        rows.follow(vec![
            session(1, "dotfiles", &[("code", false, 0), ("term", false, 0)]),
            session(10, "docs", &[("garden-docs", true, 5)]),
            session(20, "hugo", &[("dev", false, 9), ("term", false, 9)]),
            far(30, "garden", &[("code", false, 9), ("term", false, 9)]),
            far(40, "dotfiles", &[("code", false, 0), ("term", true, 1)]),
        ]);
        rows.sort();
        let mut found = |query| {
            rows.look_for(query);
            (at(&rows), rows.count())
        };
        // `do` ends the name of the machine and `t` begins `term`, but no name has all three letters.
        assert_eq!(
            found("dot"),
            ("dotfiles · meadow:2".into(), 4),
            "of those that match as well, the one that is awake"
        );
        // Here `do` begins a word. In the sessions called `garden` it's only the end of the name of the machine.
        assert_eq!(found("garden do"), ("docs:1".into(), 3));
        assert_eq!(found("garden"), ("garden · meadow:1".into(), 3), "the name of a session comes first");
        assert_eq!(found("garden2"), ("garden · meadow:2".into(), 1), "the number, with the machine's name between");
        assert_eq!(found("meadow"), ("dotfiles · meadow:2".into(), 4));
    }

    #[test]
    fn the_letters_found_are_told_part_by_part() {
        let mut all = sessions();
        all[0].entries[1].title = "a hill".into();
        let mut rows = Rows::default();
        rows.follow(all);
        rows.look_for("hill");
        assert_eq!(rows.count(), 0, "a title is only to read");
        rows.look_for("att 2 te");
        let group = &rows.groups()[0];
        let Lit { number, name, .. } = &group.rows[0].lit;
        assert_eq!([&group.lit, number, name], [&vec![0, 1, 2], &vec![0], &vec![0, 1]]);
    }

    #[test]
    fn a_folder_shows_only_in_a_search_and_after_the_windows_that_match() {
        let mut rows = rows();
        rows.set_folders(vec!["/x/term".into(), "/x/gdn".into(), "/x/shed-2".into()]);
        assert_eq!(rows.count(), 9);
        rows.look_for("gdn");
        let last = order(&rows).pop().unwrap();
        assert_eq!((at(&rows).as_str(), rows.count(), last.as_str()), ("garden:1", 5, "gdn"), "however they match");
        rows.look_for("term");
        assert_eq!((at(&rows).as_str(), order(&rows).last().unwrap().as_str()), ("attic:2", "term"));
        rows.look_for("shed");
        assert_eq!(order(&rows), ["garden-shed", "shed-2"]);
        // Folders that are found later move nothing.
        rows.go(Step::Last);
        rows.set_folders(vec!["/x/ashed".into(), "/x/shed-2".into()]);
        assert_eq!((at(&rows).as_str(), rows.count()), ("/x/shed-2", 3));
    }

    #[test]
    fn rows_stay_where_they_are_whatever_happens_in_them() {
        let mut rows = rows();
        rows.go(Step::Last);
        let mut now = sessions();
        now[1].entries[1].awake = true;
        now[1].entries[1].visited = 100;
        now[2].entries.iter_mut().for_each(|entry| (entry.awake, entry.here) = (false, false));
        now[3].name = "shed".into();
        now.push(session(50, "new", &[("zsh", true, 101)]));
        rows.follow(now.clone());
        assert_eq!(order(&rows), ["garden", "garden", "shed", "new", "attic -", "Barn -", "garden -"]);
        assert_eq!(at(&rows), "garden:2", "and so does the cursor");
        rows.sort();
        assert_eq!(order(&rows), ["Barn", "new", "shed", "attic -", "Barn -", "garden -"]);
    }

    #[test]
    fn the_cursor_stays_near_a_window_that_ends() {
        let mut rows = rows();
        rows.go(Step::First);
        let mut now = sessions();
        now[2].entries.remove(0);
        rows.follow(now);
        assert_eq!(at(&rows), "garden:3");
        rows.follow(sessions().into_iter().take(2).collect());
        assert_eq!(at(&rows), "attic:2");
    }

    #[test]
    fn one_put_to_sleep_comes_after_those_that_are_awake() {
        let mut now = sessions();
        now[3].entries[0].awake = false;
        let mut rows = Rows::default();
        rows.follow(now);
        rows.sort();
        assert_eq!(at(&rows), "garden:1", "and to go back and forth doesn't wake it");
    }
}
