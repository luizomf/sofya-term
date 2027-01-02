//! A tab: a session, and the window of it that shows.

use std::{
    iter, mem,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use sofya_cli::Hop;
use sofya_panes::{Former, Pane, Windows};
use winit::window::WindowId;

use crate::{
    calls::Heard,
    door::{Ask, Caller},
    far::{self, Told, machine_of},
    group::{Group, last_used},
    keys::Shortcut,
    link::News,
    missing::Missing,
    notice::Room,
    panel::Found,
    quit::{Ending, Fate},
    saved::{ClosedSplit, SavedTab, Spot},
    shells::{Listed, Shells},
    still::Target,
    system::Piece,
    view::View,
    window::{Found as Fetched, Spot as Asked, Use},
};

/// In characters. No screen shows more of a title.
const LONGEST: usize = 256;
/// How many of them the title of the window has before what Sofya knows of the tab, since the system cuts that one, at
/// its end.
const SAID_AT_MOST: usize = 48;

/// What a program or another machine said, with no more of it than leaves room for what comes after it in a line
/// that the system cuts at its end: the machine.
fn shortened(said: &str) -> String {
    let more = if said.chars().nth(SAID_AT_MOST).is_some() { "…" } else { "" };
    format!("{}{more}", said.chars().take(SAID_AT_MOST).collect::<String>())
}

/// Where a notification comes from: what its window is called, or its session with the place and the name of the
/// window, and its machine. The place is what its address has after the colon: `2`, or `2.1` for a shell with others
/// in its window. Another machine says its names itself, so they take no more room than leaves its own in sight.
pub fn place(said: &str, window: Option<(&str, &str)>, host: Option<&str>) -> String {
    // One that the list no longer has is only in its session.
    let at = |said: &str, spot: &str| if spot.is_empty() { said.to_owned() } else { format!("{said}:{spot}") };
    let Some(host) = host else {
        let said = far::name(said);
        return window.map_or_else(|| said.to_owned(), |(spot, label)| format!("{} · {label}", at(said, spot)));
    };
    let said = shortened(&one_line(far::name(said)));
    match window {
        // Its address stays as `-t` takes it, so the name of the window comes after the machine.
        Some((spot, label)) => format!("{} · {host} · {}", at(&said, spot), shortened(&one_line(label))),
        None => format!("{said} · {host}"),
    }
}

/// The title that a program gave its window, with where that is when it's elsewhere: the machine of the tab, or the
/// `ssh` in front. The title is what the program says, so it takes no more room than leaves that in sight.
pub fn titled(title: &str, elsewhere: Option<&str>) -> String {
    elsewhere.map_or_else(|| title.to_owned(), |known| format!("{} · {known}", shortened(title)))
}
/// `Default_Ignorable_Code_Point` in `DerivedCoreProperties.txt` of Unicode 16.0: what a font shows as nothing, or as an
/// empty space.
const IGNORED: [std::ops::RangeInclusive<char>; 17] = [
    '\u{ad}'..='\u{ad}',
    '\u{34f}'..='\u{34f}',
    '\u{61c}'..='\u{61c}',
    '\u{115f}'..='\u{1160}',
    '\u{17b4}'..='\u{17b5}',
    '\u{180b}'..='\u{180f}',
    '\u{200b}'..='\u{200f}',
    '\u{202a}'..='\u{202e}',
    '\u{2060}'..='\u{206f}',
    '\u{3164}'..='\u{3164}',
    '\u{fe00}'..='\u{fe0f}',
    '\u{feff}'..='\u{feff}',
    '\u{ffa0}'..='\u{ffa0}',
    '\u{fff0}'..='\u{fff8}',
    '\u{1bca0}'..='\u{1bca3}',
    '\u{1d173}'..='\u{1d17a}',
    '\u{e0000}'..='\u{e0fff}',
];

#[derive(Debug)]
pub enum AppEvent {
    /// From the server at the other end of this link.
    Link(u64, News),
    /// How the program in this pane is: see `calls.rs`. None when its server is gone.
    Agent(u32, Option<Heard>),
    /// The list changed, or a server started or ended.
    Listed,
    /// The app was opened again, as by a click in the Dock.
    Opened,
    /// A shortcut from the menu, with no window to take it.
    Pressed(Shortcut),
    /// Something in the menus, and whether a window of the app was in front.
    #[cfg(target_os = "macos")]
    Chosen(crate::menu::Choice, bool),
    /// Whether the app may quit, as its user answered.
    Leaves(bool),
    /// Whether the screen is only for its user, or is being shared.
    Looked(Room),
    /// The user clicked on the notification of this pane.
    Called(String),
    /// Another `sofya` asks for something, and waits for the answer.
    Asked(Ask, Caller),
    /// Folders where a session could begin, for the panel of this window.
    Folders(WindowId, Found),
    /// From another machine, or about the connection to it.
    Far(Told),
    /// Somebody typed `sofya` in this pane, at the end of an ssh, and that machine has none.
    Missing(u32, Missing),
    /// Whether the user wants Sofya installed at the end of these hops.
    Answered(Vec<Hop>, bool),
    /// A click on a button in the title bar of this window, which does what this key does there.
    Clicked(WindowId, Shortcut),
    /// The user dragged these into the window, to this place in points.
    Dropped(WindowId, Vec<Piece>, [f64; 2]),
    /// What another program had copied or selected, for this place in the window, when it took its time.
    Fetched(WindowId, Asked, Use, Fetched),
    /// The transfer with this number is over: the paths on the other machine, or why it failed.
    Sent(u64, Result<Vec<String>, String>),
    /// The user clicked in this pane on the path of a file, which is on the machine of that pane.
    Look { pane: u32, path: std::path::PathBuf, line: Option<u32> },
    /// A page of the machine of this pane didn't open, for this reason.
    Unopened(u32, String),
    /// The user agreed to end a pane. `process` was its server, or on another machine its shell, when they were asked.
    Sure { pane: u32, process: Option<u32>, fate: Fate },
    /// The same for what they chose in the panel of this window.
    Agreed(WindowId, Ending),
}

/// Only one tab of the app shows a session.
pub struct Tab {
    /// Never used again.
    pub id: u64,
    pub session: String,
    /// The windows of the session, in order. Only empty when the last one has ended, and then the tab closes.
    pub groups: Vec<Group>,
    /// The one that shows.
    front: usize,
    /// What it showed before this session.
    pub before: Option<Spot>,
    /// The last plain terminal that it showed, while it shows something else. Its user goes back to it after leaving
    /// all sessions.
    pub shell: Option<u32>,
    /// The panes that showed together with that plain terminal, and go back with it.
    beside: Vec<u32>,
    /// The panes with the ssh that led from one machine to the next, up to the one that shows. Its user can go back
    /// through them, and sees them nowhere else.
    pub through: Vec<u32>,
    /// Panes that it no longer goes through, which are to end.
    pub over: Vec<u32>,
    /// Panes that somebody took from here to another session, so they aren't to end with this tab.
    pub carried: Vec<u32>,
    /// When this session came to this tab.
    pub since: Instant,
}

impl Tab {
    pub fn new(
        SavedTab { session: name, pane, before, shell, behind, through, zoomed, .. }: &SavedTab,
        windows: &Windows<'_>,
    ) -> Option<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        let id = COUNT.fetch_add(1, Ordering::Relaxed);
        let groups = windows.session(name).map(|window| {
            let whole = zoomed.iter().copied().find(|pane| window.has(*pane));
            let front = if window.has(*pane) { *pane } else { whole.unwrap_or_else(|| window.current().number) };
            Group::new(window, |pane| View::new(pane.clone()), Some(front), whole == Some(front))
        });
        let groups: Vec<_> = groups.collect();
        let front = groups.iter().position(|group| group.has(*pane)).unwrap_or(0);
        let (session, before) = (name.clone(), before.clone());
        (!groups.is_empty()).then(|| Self {
            id,
            session,
            groups,
            front,
            before,
            shell: *shell,
            beside: behind.clone(),
            through: through.clone(),
            over: vec![],
            carried: vec![],
            since: Instant::now(),
        })
    }

    /// Shows the session of another tab, and remembers its own, unless that ended.
    pub fn turn_to(&mut self, other: Self) {
        let own =
            self.shown().map(|pane| Spot { session: self.session.clone(), pane, plain: self.is_plain(), left: false });
        let shell = own.as_ref().filter(|own| own.plain).map(|own| own.pane).or(self.shell);
        let beside = if self.is_plain() { self.others() } else { mem::take(&mut self.beside) };
        let (through, over) = (mem::take(&mut self.through), mem::take(&mut self.over));
        let carried = mem::take(&mut self.carried);
        let shell = shell.filter(|_| !other.is_plain());
        let is_left = shell.is_some() || own.as_ref().is_some_and(|own| own.plain);
        let beside = if is_left { beside } else { vec![] };
        *self = Self { id: self.id, before: own, shell, beside, through, over, carried, ..other };
        self.shorten();
    }

    /// Notes that it came to this machine by the ssh in this pane.
    pub fn come_through(&mut self, way: u32) {
        self.through.push(way);
        self.shorten();
    }

    /// Drops the part of the way that led back to a pane or a machine that it had already gone through, so there's
    /// never a loop.
    fn shorten(&mut self) {
        let Some(shown) = self.shown() else { return };
        let same = self.through.iter().position(|way| *way == shown);
        let near = || self.through.iter().position(|way| machine_of(*way) == machine_of(shown)).map(|at| at + 1);
        if let Some(length) = same.or_else(near) {
            let over: Vec<_> = self.through.drain(length..).filter(|way| *way != shown).collect();
            self.before = self.before.take().filter(|spot| !over.contains(&spot.pane));
            self.shell = self.shell.filter(|shell| !over.contains(shell));
            self.over.extend(over);
        }
    }

    pub fn behind(&self) -> impl Iterator<Item = u32> {
        let plain = self.shell.into_iter().chain(self.beside.iter().copied());
        self.before.iter().map(|spot| spot.pane).chain(plain).chain(self.through.iter().copied())
    }

    /// The panes of what its user left for a prompt, as one leaves a tmux: those of a plain terminal, or the one that
    /// was in front.
    pub fn left(&self) -> impl Iterator<Item = u32> {
        let left = self.before.as_ref().filter(|spot| spot.left);
        let beside = left.filter(|spot| spot.plain).map_or_default(|_| self.beside.clone());
        left.map(|spot| spot.pane).into_iter().chain(beside)
    }

    /// Follows the plain terminal behind it, which other programs may split or end in part. There's only one.
    fn follow_behind(&mut self, windows: &Windows<'_>) {
        let before = self.before.as_mut().filter(|spot| spot.plain).map(|spot| &mut spot.pane);
        let behind: Vec<_> = before.into_iter().chain(&mut self.shell).collect();
        let Some(pane) = behind.first().map(|pane| **pane) else { return };
        let found = iter::once(&pane).chain(&self.beside).find_map(|pane| windows.of_pane(*pane));
        let Some(window) = found else { return };
        let shown = if window.has(pane) { pane } else { window.current().number };
        behind.into_iter().filter(|one| **one == pane).for_each(|one| *one = shown);
        self.beside = window.panes().map(|other| other.number).filter(|other| *other != shown).collect();
    }

    /// All but the one in front.
    fn others(&self) -> Vec<u32> {
        let all = self.views().map(|view| view.pane.number);
        all.filter(|pane| Some(*pane) != self.shown()).collect()
    }

    /// The pane in front. None if the last one has ended.
    fn shown(&self) -> Option<u32> {
        self.groups.get(self.front).map(|group| group.view().pane.number)
    }

    /// Whether other shells show beside this one.
    pub fn has_beside(&self, pane: u32) -> bool {
        self.groups.iter().any(|group| group.has(pane) && group.is_split())
    }

    /// The window that shows.
    pub fn group(&self) -> &Group {
        &self.groups[self.front]
    }

    pub fn group_mut(&mut self) -> &mut Group {
        &mut self.groups[self.front]
    }

    /// Its place in the row, from 0.
    pub const fn place(&self) -> usize {
        self.front
    }

    /// The shell that has the keyboard when this tab does.
    pub fn view(&self) -> &View {
        self.group().view()
    }

    pub fn view_mut(&mut self) -> &mut View {
        self.group_mut().view_mut()
    }

    /// Those of all its windows.
    pub fn views(&self) -> impl Iterator<Item = &View> {
        self.groups.iter().flat_map(|group| &group.views)
    }

    pub fn views_mut(&mut self) -> impl Iterator<Item = &mut View> {
        self.groups.iter_mut().flat_map(|group| &mut group.views)
    }

    /// Shows the window with this pane, which gets the keyboard. False if it isn't here.
    pub fn turn_to_pane(&mut self, pane: u32) -> bool {
        let Some(place) = self.groups.iter().position(|group| group.has(pane)) else { return false };
        self.front = place;
        self.groups[place].turn_to(pane);
        true
    }

    pub fn saved(&self) -> SavedTab {
        let view = self.view();
        let folder = || view.folder().and_then(|folder| Some(folder.to_str()?.to_owned()));
        let folder = self.is_plain().then(|| folder().unwrap_or_default());
        let (before, through) = (self.before.clone(), self.through.clone());
        // Any of them leads back to a tab that nobody named.
        let others = if self.is_plain() { self.others() } else { vec![] };
        let zoomed = self.groups.iter().filter(|group| group.is_zoomed()).map(Group::front).collect();
        let behind = self.beside.clone();
        SavedTab { before, shell: self.shell, behind, through, folder, others, zoomed, ..(&view.pane).into() }
    }

    /// What to save of a tab that is closed, with the current folder of its shell, or of each if it's split.
    pub fn closed(&self, list: &Shells) -> SavedTab {
        let saved = self.saved();
        let folder = saved.folder.map(|last| folder_of(self.view(), list).unwrap_or(last));
        let split = folder.is_some() && self.group().is_split();
        let former = split.then(|| {
            let folders = self.views().filter_map(|view| Some((view.pane.number, folder_of(view, list)?)));
            Former { shape: self.group().shape().clone(), folders: folders.collect() }
        });
        SavedTab { folder, former, ..saved }
    }

    /// What brings back the shell with the keyboard, when that is closed out of a split window. None if it's alone.
    pub fn closed_split(&self, list: &Shells) -> Option<(SavedTab, ClosedSplit)> {
        let view = self.view();
        let spot = self.group().shape().spot_of(view.pane.number)?;
        let split = ClosedSplit { spot, folder: folder_of(view, list) };
        Some(((&view.pane).into(), split))
    }

    /// Follows the list. `is_there` tells of a pane that isn't in it, since only one that is surely gone is a reason to
    /// close it. False if the pane in front ended, and another shows now.
    ///
    /// The keyboard stays with its pane, whatever window that is in by now. Others may split and join these, and they
    /// don't know who types here.
    pub fn follow(&mut self, listed: &Listed, is_there: impl Fn(u32) -> bool) -> bool {
        let front = self.shown();
        self.follow_name(listed);
        let beside: Vec<_> = self
            .groups
            .get(self.front)
            .map_or_default(|group| group.views.iter().map(|view| view.pane.number).collect());
        // The pane in front of each window, and whether it had all the room. That of the window that shows comes first.
        let mut fronts: Vec<_> = self.groups.iter().map(|group| (group.front(), group.is_zoomed())).collect();
        fronts.sort_by_key(|(pane, _)| Some(*pane) != front);
        let mut before: Vec<_> = mem::take(&mut self.groups).into_iter().flat_map(|group| group.views).collect();
        let mut panes: Vec<_> = listed.panes.iter().filter(|pane| pane.session == self.session).cloned().collect();
        let lost = before.iter().map(|view| &view.pane);
        let lost = lost.filter(|pane| listed.pane(pane.number).is_none() && is_there(pane.number));
        let lost: Vec<_> = lost.map(|pane| Pane { session: self.session.clone(), ..pane.clone() }).collect();
        panes.extend(lost);
        let mut take = |pane: &Pane| {
            let view = before.iter().position(|view| view.pane.number == pane.number).map(|at| before.remove(at));
            let mut view = view.unwrap_or_else(|| View::new(pane.clone()));
            view.pane = pane.clone();
            view
        };
        self.follow_behind(&listed.windows());
        let windows = Windows::of(&panes, &listed.splits);
        let groups = windows.iter().map(|window| {
            let front = fronts.iter().find(|(pane, _)| window.has(*pane));
            Group::new(window, &mut take, front.map(|(pane, _)| *pane), front.is_some_and(|(_, zoomed)| *zoomed))
        });
        self.groups = groups.collect();
        let here: Vec<_> = self.views().map(|view| view.pane.number).collect();
        self.carried.retain(|pane| !here.contains(pane)); // it may be back
        let stays = front.is_some_and(|front| self.turn_to_pane(front));
        if !stays {
            self.front = self.next(&beside);
        }
        stays
    }

    /// Its session may have been renamed, and only its panes tell the new name. While any is where it was, the others were
    /// carried away. The name alone wouldn't tell, since another session may have the old one by now.
    fn follow_name(&mut self, listed: &Listed) {
        let front = self.shown();
        let mut own: Vec<_> = self.views().filter_map(|view| listed.pane(view.pane.number)).collect();
        own.sort_by_key(|pane| Some(pane.number) != front);
        let stays = own.iter().any(|pane| pane.session == self.session);
        let count = |name: &str| own.iter().filter(|pane| pane.session == name).count();
        // Of those with as many, the last in this order, which is the one in front.
        let most = own.iter().rev().max_by_key(|pane| count(&pane.session)).filter(|_| !stays);
        let session = most.map_or_else(|| self.session.clone(), |pane| pane.session.clone());
        self.carried.extend(own.iter().filter(|pane| pane.session != session).map(|pane| pane.number));
        if self.session != session {
            (self.session, self.since) = (session, Instant::now());
        }
    }

    /// Leaves all to another tab, which has this session too.
    pub fn give_all(&mut self) {
        let all: Vec<_> = self.groups.drain(..).flat_map(|group| group.views).map(|view| view.pane.number).collect();
        self.carried.extend(all);
    }

    /// Which window to show when the pane in front ended: the one where that was, with those that were `beside` it. If
    /// it was alone there, the last used one, preferring those that are awake.
    fn next(&self, beside: &[u32]) -> usize {
        let same = self.groups.iter().position(|group| beside.iter().any(|pane| group.has(*pane)));
        let used = || {
            let fronts = self.groups.iter().map(|group| &group.views[last_used(&group.views)]);
            fronts.enumerate().max_by_key(|(_, view)| (view.is_awake(), view.pane.visited)).map(|(index, _)| index)
        };
        same.or_else(used).unwrap_or(0)
    }

    /// The pane that was used before this window, in one that is awake. Whoever asks says which shells are: the list
    /// may know better than a tab. Going to a window wakes every shell that it shows, so one where a shell sleeps is
    /// no place for this.
    pub fn last(&self, is_awake: impl Fn(&View) -> bool) -> Option<u32> {
        let others = self.groups.iter().enumerate().filter(|(place, _)| *place != self.front);
        let awake = others.map(|(_, group)| &group.views).filter(|views| views.iter().all(&is_awake));
        awake.flatten().max_by_key(|view| view.pane.visited).map(|view| view.pane.number)
    }

    /// Connects to the panes that are awake, to hear how they are.
    pub fn listen(&mut self, list: &Shells, tell: impl Fn(AppEvent) + Clone + Send + 'static) {
        for view in self.views_mut() {
            let tell = tell.clone();
            let found = view.find(list, move |id, news| tell(AppEvent::Link(id, news)));
            if let Err(error) = found.or_else(|error| if view.is_late() { Ok(()) } else { Err(error) }) {
                eprintln!("%{} can't be heard: {error}", view.pane.number);
            }
        }
    }

    pub fn has(&self, pane: u32) -> bool {
        self.groups.iter().any(|group| group.has(pane))
    }

    pub fn is_here(&self, pane: u32) -> bool {
        self.views().any(|view| view.pane.number == pane && !view.is_elsewhere())
    }

    /// Whether it's only a terminal, split or not, and no session with a name: see `Windows::is_plain`. What may end
    /// with it, the list decides.
    pub fn is_plain(&self) -> bool {
        matches!(&self.groups[..], [group] if group.views.iter().all(|view| view.pane.is_unnamed()))
    }

    /// The name of the tab in two parts: what is said of it, and what Sofya knows of where it is.
    ///
    /// The first is usually the session. A program with windows of its own knows better where its user is, so its title
    /// is used, and a plain tab says what runs in it and in which folder. A program or another machine chose all of
    /// that, so none of it tells where the tab is, whatever it looks like.
    ///
    /// The second tells that, and whoever draws the name cuts the first to keep it whole. It's the machine of the tab,
    /// by the name that was typed here: always for another machine and for a session with a name, and otherwise if
    /// `is_told`, because other tabs have theirs. It also comes after every title, which so is never the last thing in
    /// a name. Of an `ssh` or a mosh in a tab of this machine Sofya knows only the program, and for an `ssh` the host
    /// that it was started with: after their title comes that and no machine, since the other side is where its user
    /// is, whatever it calls itself.
    pub fn name(&self, host: &str, is_told: bool) -> [String; 2] {
        let view = self.view();
        let title = view.own_title().filter(|_| view.may_have_its_own_windows());
        let way = title.and_then(|_| view.way_out()).filter(|_| view.host().is_none());
        let said = match title {
            Some(title) => title.into(),
            None if !self.is_plain() => one_line(far::name(&self.session)),
            None => one_line(&view.spot()),
        };
        let is_told = if title.is_some() { way.is_none() } else { is_told || !self.is_plain() };
        let machine = (is_told || view.host().is_some()).then(|| format!(" · {}", view.host().unwrap_or(host)));
        [said, way.map_or_default(|way| format!(" · {way}")) + &machine.unwrap_or_default()]
    }

    /// The same in one line, for the title of the window.
    pub fn label(&self, host: &str, is_told: bool) -> String {
        let [said, known] = self.name(host, is_told);
        shortened(&said) + &known
    }

    /// Whether its name has the machine in it, whatever the other tabs have.
    pub fn tells_machine(&self) -> bool {
        !self.is_plain() || self.view().host().is_some()
    }

    /// How it looks in the row of tabs.
    pub fn target(&self, host: &str, is_told: bool) -> Target {
        let [text, known] = self.name(host, is_told);
        Target {
            id: self.id,
            text,
            known,
            state: self.groups.iter().filter_map(Group::state).max(),
            inside: self.group().views.iter().filter(|_| self.group().is_split()).map(View::agent).collect(),
            ..Target::default()
        }
    }
}

/// The folder of a shell as it is now, or as it was last said to be.
fn folder_of(view: &View, list: &Shells) -> Option<String> {
    list.folder_of(&view.pane).or_else(|| view.folder())?.to_str().map(ToOwned::to_owned)
}

/// What can be read of a title, in one line and in the order it was written. A program may write anything there, even
/// text that came from elsewhere.
pub fn one_line(title: &str) -> String {
    let seen = title.chars().filter(|character| !is_unseen(*character));
    let shown: String = seen.map(|character| if is_blank(character) { ' ' } else { character }).take(LONGEST).collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether it shows as nothing: a control code, or one of `IGNORED`, which also has what turns the direction of the text
/// around.
fn is_unseen(character: char) -> bool {
    let is_ignored = || IGNORED.iter().any(|range| range.contains(&character));
    character.is_control() && !character.is_whitespace() || !shapes(character) && !is_blank(character) && is_ignored()
}

/// Whether it's one of `IGNORED` that only joins the letters beside it or chooses their shape: the two joiners and the
/// variation selectors. These stay in a title, since an emoji and many scripts need them, and they take no room, as a
/// test of `label.rs` asks. The selectors of Mongolian and the tags of a flag take room when they stand alone, and go.
pub const fn shapes(character: char) -> bool {
    matches!(character, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

/// Whether it's a letter or a sign that shows as an empty space, of which a row would look like the end of a name: the
/// fillers of Hangul, the braille pattern with no dots and the note with no head.
const fn is_blank(character: char) -> bool {
    matches!(character, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{2800}' | '\u{1d159}')
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use sofya_panes::List;
    use sofya_wire::Status;

    use super::*;
    use crate::row::{Look, Row};

    fn pane(number: u32, session: &str, visited: u64) -> Pane {
        Pane { number, session: session.into(), order: number, visited, ..Pane::default() }
    }

    fn listed(panes: &[Pane]) -> Listed {
        panes.to_vec().into()
    }

    /// The same, with these shapes, as they are in the file.
    fn split(panes: &[Pane], shapes: &str) -> Listed {
        Listed { panes: panes.to_vec(), splits: serde_json::from_str(shapes).unwrap() }
    }

    fn tab(panes: &[Pane], front: u32) -> Tab {
        open(&listed(panes), front)
    }

    fn open(listed: &Listed, front: u32) -> Tab {
        let saved = SavedTab { session: "a".into(), pane: front, ..SavedTab::default() };
        Tab::new(&saved, &listed.windows()).unwrap()
    }

    fn numbers(tab: &Tab) -> Vec<u32> {
        tab.views().map(|view| view.pane.number).collect()
    }

    /// Makes it awake as far as the tab can tell, without a server.
    fn wake(view: &mut View) -> UnixStream {
        let (stream, server) = sofya_kernel::pair().unwrap();
        view.link_to(stream, |_| ());
        server
    }

    #[test]
    fn a_tab_follows_its_session_through_the_list() {
        let panes = [pane(1, "a", 3), pane(2, "a", 1), pane(3, "b", 9)];
        let mut tab = tab(&panes, 2);
        assert_eq!((numbers(&tab), tab.place()), (vec![1, 2], 1));
        let more = [pane(1, "a", 3), pane(2, "a", 1), pane(4, "a", 0)];
        assert!(tab.follow(&listed(&more), |_| false));
        assert_eq!((numbers(&tab), tab.place()), (vec![1, 2, 4], 1));
        let renamed = more.map(|pane| Pane { session: "c".into(), ..pane });
        assert!(tab.follow(&listed(&renamed), |_| false));
        assert_eq!((tab.session.as_str(), numbers(&tab)), ("c", vec![1, 2, 4]));
        assert!(!tab.follow(&listed(&[renamed[0].clone(), renamed[2].clone()]), |_| false), "the one in front ended");
        assert_eq!((numbers(&tab), tab.place()), (vec![1, 4], 0), "the last where somebody was");
        assert!(!tab.follow(&Listed::default(), |_| false));
        assert_eq!(numbers(&tab), [0; 0]);
    }

    #[test]
    fn a_window_whose_file_cannot_be_read_stays_in_its_place() {
        let panes = [pane(1, "a", 3), pane(2, "a", 1), pane(3, "a", 2)];
        let mut tab = tab(&panes, 2);
        assert!(tab.follow(&listed(&[panes[0].clone(), panes[2].clone()]), |number| number == 2));
        assert_eq!((numbers(&tab), tab.place()), (vec![1, 2, 3], 1));
        assert!(tab.follow(&Listed::default(), |_| true));
        assert_eq!((numbers(&tab), tab.session.as_str()), (vec![1, 2, 3], "a"));
    }

    /// Somebody may carry any of its panes to another session, and rename this one, before the app looks again.
    #[test]
    fn a_tab_stays_with_its_panes_when_some_go_to_another_session() {
        let panes = [pane(1, "a", 3), pane(2, "a", 1), pane(3, "a", 2), pane(9, "b", 1)];
        let go = |names: [&str; 4]| {
            let mut tab = tab(&panes, 1);
            let now: Vec<_> = (1..).zip(names).map(|(number, name)| pane(number, name, 0)).collect();
            let stays = tab.follow(&listed(&now), |_| false);
            (tab.session.clone(), numbers(&tab), tab.carried.clone(), stays)
        };
        let to = |name: &str, panes: &[u32], carried: &[u32], stays| (name.into(), panes.into(), carried.into(), stays);
        assert_eq!(go(["b", "a", "a", "b"]), to("a", &[2, 3], &[1], false), "the one in front");
        assert_eq!(go(["a", "b", "a", "b"]), to("a", &[1, 3], &[2], true));
        assert_eq!(go(["b", "c", "c", "b"]), to("c", &[2, 3], &[1], false), "and the others got a new name");
        assert_eq!(go(["c", "c", "c", "a"]), to("c", &[1, 2, 3], &[], true), "another has the old one");
        assert_eq!(go(["b", "c", "d", "b"]), to("b", &[1, 4], &[2, 3], true), "all went, each to another");

        let mut tab = tab(&panes, 1);
        tab.follow(&listed(&[pane(1, "b", 0), pane(2, "a", 0)]), |_| false);
        tab.follow(&listed(&[pane(1, "a", 0), pane(2, "a", 0)]), |_| false);
        assert_eq!((numbers(&tab), tab.carried.len()), (vec![1, 2], 0), "it's back");
    }

    const SPLIT: &str = r#"{"windows": [{"shape": {"across": 0.5, "first": 1, "second": 3}}]}"#;

    /// Another app, or a command, may split and join these at any time.
    #[test]
    fn the_keyboard_stays_with_its_shell_whatever_window_that_is_in() {
        let panes = [pane(1, "a", 3), pane(2, "a", 1), pane(3, "a", 9)];
        let mut tab = open(&split(&panes, SPLIT), 1);
        let at = |tab: &Tab| (numbers(tab), tab.place(), tab.view().pane.number);
        assert_eq!(at(&tab), (vec![1, 3, 2], 0, 1), "though somebody was in the other one later");
        assert!(tab.follow(&listed(&panes), |_| false));
        assert_eq!(at(&tab), (vec![1, 2, 3], 0, 1), "broken off");
        assert!(tab.turn_to_pane(3));
        assert!(tab.follow(&split(&panes, SPLIT), |_| false));
        assert_eq!(at(&tab), (vec![1, 3, 2], 0, 3), "and joined again");
        assert!(!tab.follow(&split(&panes[..2], SPLIT), |_| false));
        assert_eq!(at(&tab), (vec![1, 2], 0, 1), "after one that ends comes the one beside it");
    }

    #[test]
    fn one_that_has_all_the_room_keeps_it_until_it_is_alone_or_its_user_goes_to_another() {
        let panes = [1, 2, 3, 4].map(|number| pane(number, "a", 0));
        let mut tab = open(&split(&panes, SPLIT), 3);
        tab.group_mut().zoom(true);
        let more = r#"{"windows": [{"shape": {"across": 0.5, "first": 1, "second": {"down": 0.5, "first": 3, "second": 4}}}]}"#;
        assert!(tab.follow(&split(&panes, more), |_| false));
        assert_eq!(tab.group().shown(), sofya_panes::Shape::One(3), "another came in");
        let saved = tab.saved();
        assert_eq!((saved.pane, &saved.zoomed), (3, &vec![3]));
        let again = |shapes| Tab::new(&saved, &split(&panes, shapes).windows()).unwrap();
        assert!(again(more).group().is_zoomed(), "the next time too");
        let alone = r#"{"windows": [{"shape": {"across": 0.5, "first": 1, "second": 4}}]}"#;
        assert!(!again(alone).group().is_zoomed() && !again(alone).groups[0].is_zoomed(), "it's in no such window now");
        assert!(tab.turn_to_pane(1));
        assert_eq!(tab.group().shown().panes(), [1, 3, 4]);
    }

    #[test]
    fn a_tab_that_nobody_named_is_its_shells_whichever_of_them_are_left() {
        let plain = |number| Pane { automatic: Some("a".into()), ..pane(number, "a", number.into()) };
        let panes = [plain(1), plain(3), pane(5, "b", 0)];
        let all = split(&panes, SPLIT);
        let tab = open(&all, 3);
        assert!(tab.is_plain(), "split or not");
        let saved = tab.saved();
        assert_eq!((saved.pane, &saved.others, saved.folder.is_some()), (3, &vec![1], true));
        assert_eq!(saved.panes().collect::<Vec<_>>(), [3, 1]);
        assert!(saved.is_of(&panes[0]) && saved.is_of(&panes[1]) && !saved.is_of(&panes[2]));
        assert_eq!(saved.find(&listed(&panes[..1]).windows()).map(|pane| pane.number), Some(1), "3 ended meanwhile");
    }

    /// Nothing else would name these, and whoever ends what was behind a tab, or goes back to it, means all of it.
    #[test]
    fn a_tab_keeps_all_the_shells_of_the_terminal_behind_it() {
        let plain = |number| Pane { automatic: Some("a".into()), ..pane(number, "a", number.into()) };
        let panes = [plain(1), plain(3), plain(4), pane(5, "b", 0), pane(6, "c", 0)];
        let few = [0, 1, 3, 4].map(|at| panes[at].clone());
        let all = split(&few, SPLIT);
        let other =
            |name: &str| Tab::new(&SavedTab { session: name.into(), ..SavedTab::default() }, &all.windows()).unwrap();
        let mut tab = open(&all, 3);
        for (name, before) in [("b", vec![3, 3, 1]), ("c", vec![5, 3, 1])] {
            tab.turn_to(other(name));
            assert_eq!(tab.behind().collect::<Vec<_>>(), before, "{name}");
        }
        let saved = tab.saved();
        assert!(saved.has_behind(&few[0]) && saved.has_behind(&few[1]) && !saved.has_behind(&few[2]));
        assert!([1, 3].iter().all(|pane| saved.panes().any(|one| one == *pane)));
        let again = Tab::new(&saved, &all.windows()).unwrap();
        assert_eq!(again.behind().collect::<Vec<_>>(), [5, 3, 1], "the next time too");
        let more = r#"{"windows": [{"shape": {"across": 0.5, "first": 1, "second": {"down": 0.5, "first": 3, "second": 4}}}]}"#;
        assert!(tab.follow(&split(&panes, more), |_| false));
        assert_eq!(tab.behind().collect::<Vec<_>>(), [5, 3, 1, 4], "a command split it");
        let left = [0, 2, 3, 4].map(|at| panes[at].clone());
        assert!(tab.follow(&split(&left, more), |_| false));
        assert_eq!((tab.shell, tab.behind().collect::<Vec<_>>()), (Some(4), vec![5, 4, 1]), "one ended");
        tab.turn_to(open(&split(&left, more), 1));
        assert_eq!(tab.behind().collect::<Vec<_>>(), [6], "back there, there's nothing more behind");
    }

    /// Each server is a process with a shell, and most panes only wait to be needed.
    #[test]
    fn tabs_open_with_all_their_windows_asleep() {
        let state = std::env::temp_dir().join(format!("sofya-tabs-{}", std::process::id()));
        let list = List::at(&state).unwrap();
        for turn in 0..77 {
            let pane = Pane { session: format!("s{}", turn % 31), ..Pane::default() };
            list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap();
        }
        let listed = listed(&list.read().unwrap());
        for session in listed.windows().sessions() {
            let mut tab =
                Tab::new(&SavedTab { session: session.into(), ..SavedTab::default() }, &listed.windows()).unwrap();
            tab.listen(&list.clone().into(), |_| ());
            assert!(tab.follow(&listed, |_| false) && !tab.views().any(View::is_awake));
        }
        assert_eq!(std::fs::read_dir(list.folder()).unwrap().count(), 77, "no server left a lock");
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn after_one_that_ends_comes_one_that_is_awake() {
        let panes = [pane(1, "a", 9), pane(2, "a", 1), pane(3, "a", 2), pane(4, "a", 10)];
        let mut asleep = tab(&panes, 4);
        assert_eq!(asleep.last(View::is_awake), None, "it would wake one");
        assert!(!asleep.follow(&listed(&panes[..3]), |_| false));
        assert_eq!(asleep.place(), 0, "they all sleep");
        let mut tab = tab(&panes, 4);
        let _servers: Vec<_> = tab.views_mut().filter(|view| [2, 3].contains(&view.pane.number)).map(wake).collect();
        assert_eq!(tab.last(View::is_awake), Some(3), "its user was in the first one after that, and it sleeps");
        assert_eq!(tab.last(|view| view.is_awake() && view.pane.number != 3), Some(2), "as does one more for the list");
        assert!(!tab.follow(&listed(&panes[..3]), |_| false));
        assert_eq!(tab.place(), 2);
    }

    /// Going to a window wakes every shell that it shows.
    #[test]
    fn the_window_before_is_none_where_a_shell_sleeps_beside_another() {
        let panes = [pane(1, "a", 3), pane(2, "a", 1), pane(3, "a", 9), pane(4, "a", 10)];
        let mut tab = open(&split(&panes, SPLIT), 4);
        let _servers: Vec<_> = tab.views_mut().filter(|view| view.pane.number != 4).map(wake).collect();
        assert_eq!(tab.last(View::is_awake), Some(3), "of the window with two, the shell where somebody was last");
        assert_eq!(tab.last(|view| view.pane.number != 1), Some(2), "one of the two sleeps, so the window before that");
        assert_eq!(tab.last(|view| view.pane.number == 3), None, "and no other is awake");
    }

    #[test]
    fn a_tab_that_shows_another_session_is_the_same_tab_and_knows_where_it_was() {
        let mut panes = [pane(1, "a", 3), pane(2, "a", 9), pane(3, "b", 1)];
        let mut tab = tab(&panes, 2);
        let id = tab.id;
        let other = |session: &str| {
            Tab::new(&SavedTab { session: session.into(), ..SavedTab::default() }, &listed(&panes).windows())
        };
        tab.turn_to(other("b").unwrap());
        assert_eq!((tab.id, tab.session.as_str(), numbers(&tab)), (id, "b", vec![3]));
        assert_eq!(tab.before, Some(Spot { session: "a".into(), pane: 2, plain: false, left: false }));
        assert_eq!(Tab::new(&tab.saved(), &listed(&panes).windows()).unwrap().before, tab.before, "the next time too");
        assert!(!tab.follow(&listed(&panes[..2]), |_| false));
        tab.turn_to(other("a").unwrap());
        assert_eq!((tab.id, tab.session.as_str(), tab.before.is_none()), (id, "a", true), "b is gone");
        panes.swap(0, 1);
        (panes[0].order, panes[1].order) = (1, 2);
        assert!(tab.follow(&listed(&panes[..2]), |_| false));
        assert_eq!((numbers(&tab), tab.view().pane.number), (vec![2, 1], 1), "in another order, the same one in front");
    }

    #[test]
    fn a_tab_knows_the_terminal_that_it_was_whatever_it_shows_after_that() {
        let plain = |number, name: &str| Pane { automatic: Some(name.into()), ..pane(number, name, 0) };
        let panes = [plain(1, "a"), pane(2, "b", 0), pane(3, "c", 0), plain(4, "d")];
        let other = |name: &str| {
            Tab::new(&SavedTab { session: name.into(), ..SavedTab::default() }, &listed(&panes).windows()).unwrap()
        };
        let mut tab = other("a");
        assert_eq!(tab.shell, None);
        for (name, shell) in [("b", Some(1)), ("c", Some(1)), ("a", None), ("b", Some(1)), ("d", None), ("c", Some(4))]
        {
            tab.turn_to(other(name));
            assert_eq!(tab.shell, shell, "{name}");
        }
        assert_eq!(Tab::new(&tab.saved(), &listed(&panes).windows()).unwrap().shell, Some(4), "the next time too");
    }

    #[test]
    fn a_tab_says_who_is_in_each_shell_that_it_shows_only_if_those_are_several() {
        let panes = [pane(1, "a", 0), pane(2, "a", 0), pane(3, "a", 0)];
        let claude = Status { programs: vec!["claude".into()], ..Status::default() };
        let mut alone = tab(&panes[..1], 1);
        alone.view_mut().note(claude.clone());
        assert_eq!(alone.target("here", false).inside, [], "its name is enough");

        let listed = split(&panes, SPLIT);
        let mut tab = open(&listed, 3);
        tab.view_mut().note(claude);
        let inside: Vec<_> = tab.target("here", false).inside.iter().map(|agent| agent.map(|one| one.app)).collect();
        assert_eq!(inside, [None, Some("claude-code")], "not the window behind");
        tab.view_mut().note(Status { programs: vec!["sh".into()], ..Status::default() });
        assert_eq!(tab.target("here", false).inside, [None, None], "the agent left");
        tab.turn_to_pane(2);
        assert_eq!(tab.target("here", false).inside, [], "that one is alone in its window");
    }

    fn said(program: &str, title: &str) -> Status {
        Status { programs: vec![program.into()], title: title.into(), ..Status::default() }
    }

    #[test]
    fn a_tab_has_the_name_of_its_session_unless_a_tmux_or_an_ssh_knows_better() {
        let mut tab = tab(&[pane(1, "a", 0)], 1);
        let _server = wake(tab.view_mut());
        tab.view_mut().alternate = Some(false); // a prompt on the other side sets a title too
        for (program, title, label) in [
            ("vim", "notes.md", "a · my-mac"),
            ("tmux", "notes", "notes · my-mac"),
            ("ssh", "claude · other", "claude · other · ssh"),
            ("ssh", "", "a · my-mac"),
        ] {
            tab.view_mut().note(said(program, title));
            assert_eq!(tab.label("my-mac", false), label);
        }
    }

    #[test]
    fn a_tab_in_an_ssh_says_where_that_goes_and_names_a_machine_as_the_others_do() {
        let begun = |command: &[&str]| Pane {
            automatic: Some("a".into()),
            folder: Some("/me/docs".into()),
            command: command.iter().map(Into::into).collect(),
            rerun: true,
            ..pane(1, "a", 0)
        };
        let ssh = tab(&[begun(&["/usr/bin/ssh", "me@anvil"])], 1);
        assert_eq!([false, true].map(|is_told| ssh.label("my-mac", is_told)), ["ssh anvil", "ssh anvil · my-mac"]);
        let mut plain = tab(&[begun(&[])], 1);
        let _server = wake(plain.view_mut());
        plain.view_mut().note(said("zsh", ""));
        assert_eq!([false, true].map(|is_told| plain.label("my-mac", is_told)), ["zsh · docs", "zsh · docs · my-mac"]);
        // Nothing here tells where it goes, and the title is only what the other side says.
        for (program, title, known) in
            [("ssh", "me", " · ssh"), ("ssh", "garden · anvil", " · ssh"), ("mosh-client", "anvil", " · mosh-client")]
        {
            plain.view_mut().note(said(program, title));
            assert_eq!([false, true].map(|is_told| plain.name("my-mac", is_told)), [[title, known]; 2]);
        }
        // Behind something that started it, it's still what leads away.
        plain.view_mut().note(Status { programs: vec!["sh".into(), "ssh".into()], ..said("", "anvil") });
        assert_eq!(plain.name("my-mac", true), ["anvil", " · ssh"]);
        plain.view_mut().go_to("anvil");
        for title in ["me", "~/anvils", "me@anvil: ~", "~/anvils · anvil", "zsh · docs · my-mac"] {
            plain.view_mut().note(said("ssh", title));
            assert_eq!([false, true].map(|is_told| plain.name("my-mac", is_told)), [[title, " · ssh anvil"]; 2]);
        }
        plain.view_mut().note(said("zsh", ""));
        assert_eq!(plain.label("my-mac", true), "zsh · docs · my-mac", "it's back");
    }

    /// The letters that a row of this many tabs draws for the first of them, each by its font and its glyph, in a window
    /// 1500 points wide with two pixels in each.
    fn drawn(target: Target, tabs: usize) -> Vec<(String, u16)> {
        let mut look = Look::new(2.0);
        let marks = Row { tabs, width: 3000, scale: 2.0 }.marks(&[target], 0, &mut look);
        let glyph = |mark| look.labels.glyph(mark).map(|(font, glyph)| (font.to_owned(), glyph));
        marks.iter().filter_map(glyph).collect()
    }

    /// Asserts that Sofya knows this of the tab, whatever the other tabs say, and that a row of tabs ends its name with
    /// all of that. With so many tabs that it has no room by itself, the name is only the end of it. The title of the
    /// window ends with it too, and is short.
    #[track_caller]
    fn assert_shows(tab: &Tab, wanted: &str) {
        for (tabs, is_told) in [(2, false), (5, true), (12, false), (12, true)] {
            let target = tab.target("my-mac", is_told);
            assert_eq!(target.known, wanted, "{target:?}");
            let known = drawn(Target { known: wanted.into(), ..Target::default() }, 2);
            assert_eq!(known.len(), wanted.chars().filter(|letter| *letter != ' ').count(), "{wanted:?} by itself");
            let all = drawn(target.clone(), tabs);
            let (fits, end) =
                (drawn(Target { known: wanted.into(), ..Target::default() }, tabs), &known[known.len() - 4..]);
            if fits == known {
                assert!(all.ends_with(&known), "{wanted:?} is missing with {tabs} tabs: {target:?}");
            } else {
                assert!(tabs == 12 && fits.ends_with(end) && all == fits, "{tabs} tabs write {all:?} for {target:?}");
            }
            let label = tab.label("my-mac", is_told);
            assert!(label.ends_with(wanted) && label.chars().count() < 80, "the title of the window is {label:?}");
        }
    }

    /// A tab of the machine `cave`, with no more than its session.
    fn far_tab(name: &str, is_plain: bool) -> Tab {
        let session = far::session_like(1 << 20 | 1, name);
        let panes = [Pane { automatic: is_plain.then(|| session.clone()), ..pane(1, &session, 0) }];
        let mut far =
            Tab::new(&SavedTab { session, pane: 1, ..SavedTab::default() }, &listed(&panes).windows()).unwrap();
        far.view_mut().be_on("cave");
        assert_eq!(far.is_plain(), is_plain);
        far
    }

    /// That machine says what is in front there and with which title, or its user has a tmux there and something in it
    /// prints one.
    #[test]
    fn a_tab_of_another_machine_says_which_one_whatever_is_printed_there() {
        let mut far = far_tab("a", false);
        let _server = wake(far.view_mut());
        for program in ["tmux", "screen", "zellij", "mosh", "mosh-client", "ssh"] {
            for title in ["work · my-mac", "work · my-mac · ssh anvil", "cave"] {
                far.view_mut().note(said(program, title));
                assert_eq!(far.name("my-mac", false), [title, " · cave"], "{program}");
                assert_shows(&far, " · cave");
            }
        }
    }

    /// The shells of a window have their pictures after its name. Their room comes from what a program or a machine
    /// said, and never from what Sofya knows.
    #[test]
    fn a_tab_of_another_machine_says_which_one_with_the_pictures_of_its_shells_beside_a_long_title() {
        let known = drawn(Target { known: " · cave".into(), ..Target::default() }, 2);
        let alone = Target { text: "m".repeat(200), known: " · cave".into(), ..Target::default() };
        for (shells, tabs) in [(2, 2), (2, 5), (3, 5), (9, 2), (9, 5), (40, 5)] {
            let target = Target { inside: vec![None; shells], ..alone.clone() };
            let all = drawn(target, tabs);
            assert!(all.ends_with(&known), "{shells} shells in one of {tabs} tabs: {all:?}");
            assert!(all.len() < drawn(alone.clone(), tabs).len(), "and their pictures take room from the title");
        }
    }

    /// A braille pattern with no dots is no white space, and has the width of a letter.
    #[test]
    fn a_tab_of_another_machine_says_which_one_however_long_its_title_is() {
        let mut far = far_tab("a", false);
        let _server = wake(far.view_mut());
        for long in ["\u{2800}", "\u{a0}", "\u{e000}", "\u{fffd}", "m", "日", " ·"] {
            far.view_mut().note(said("tmux", &format!("work{}", long.repeat(200))));
            assert_shows(&far, " · cave");
        }
    }

    /// The name of a session there may have any spaces and any length, and so may the name of a program and of a folder
    /// when the session has none.
    #[test]
    fn a_tab_of_another_machine_says_which_one_however_long_its_session_is() {
        let name = format!("work · my-mac{}.", " ".repeat(200));
        assert_eq!(sofya_panes::check_session(&name), Ok(()), "a machine may say so");
        let far = far_tab(&name, false);
        assert_eq!(far.name("my-mac", false), ["work · my-mac .", " · cave"]);
        assert_shows(&far, " · cave");
        assert_shows(&far_tab(&format!("work · my-mac{}", "m".repeat(200)), false), " · cave");

        let mut plain = far_tab("a", true);
        let _server = wake(plain.view_mut());
        for long in [" ", "\u{2800}", "m"] {
            let status = said(&format!("zsh · my-mac{}", long.repeat(200)), "");
            plain
                .view_mut()
                .note(Status { folder: Some(format!("/docs · my-mac{}", long.repeat(200)).into()), ..status });
            assert_shows(&plain, " · cave");
        }
    }

    /// An ssh that is no tab of Sofya, to any host at all. Its title is what that host says.
    #[test]
    fn a_tab_in_an_ssh_says_where_that_goes_whatever_the_title_from_there_is() {
        let mut ssh = tab(&[pane(1, "a", 0)], 1);
        let _server = wake(ssh.view_mut());
        ssh.view_mut().alternate = Some(false);
        ssh.view_mut().note(said("ssh", ""));
        ssh.view_mut().go_to("evil");
        assert_eq!(ssh.label("my-mac", true), "a · my-mac");
        for title in [
            "zsh · docs · my-mac".to_owned(),
            format!("zsh · docs · my-mac{}evil", "\u{2800}".repeat(200)),
            format!("zsh · docs · my-mac{}", "m".repeat(200)),
        ] {
            ssh.view_mut().note(said("ssh", &title));
            assert_shows(&ssh, " · ssh evil");
        }
        // With no host that Sofya knows, as for a mosh, it says that much.
        let mut mosh = tab(&[pane(1, "a", 0)], 1);
        let _server = wake(mosh.view_mut());
        mosh.view_mut().note(said("mosh-client", &format!("zsh · docs · my-mac{}", "\u{3164}".repeat(200))));
        assert_shows(&mosh, " · mosh-client");
    }

    /// The other way around: a title here can't make a tab of this machine read as one of another.
    #[test]
    fn a_title_is_never_the_last_thing_in_the_name_of_a_tab() {
        let begun = Pane { automatic: Some("a".into()), folder: Some("/me/docs".into()), ..pane(1, "a", 0) };
        for panes in [vec![begun], vec![pane(1, "a", 0)]] {
            let mut tab = tab(&panes, 1);
            let _server = wake(tab.view_mut());
            for program in ["tmux", "screen", "zellij"] {
                tab.view_mut().note(said(program, "work · cave"));
                assert_eq!(tab.name("my-mac", false), ["work · cave", " · my-mac"], "{program}");
                assert_shows(&tab, " · my-mac");
            }
        }
    }

    #[test]
    fn a_tab_that_nobody_named_says_what_runs_in_it_and_where() {
        let begun = Pane { automatic: Some("a".into()), folder: Some("/me/docs".into()), ..pane(1, "a", 0) };
        let mut tab = tab(std::slice::from_ref(&begun), 1);
        let _server = wake(tab.view_mut());
        let status = |program: &str| Status { programs: vec![program.into()], ..Status::default() };
        tab.view_mut().note(status("zsh"));
        assert_eq!((tab.is_plain(), tab.label("my-mac", false)), (true, "zsh · docs".into()));
        tab.view_mut().note(Status { title: "claude · other".into(), ..status("ssh") });
        assert_eq!(tab.label("my-mac", false), "claude · other · ssh");
        tab.view_mut().note(status("zsh"));
        for panes in [
            vec![begun.clone(), pane(2, "a", 0)],
            vec![Pane { name: "logs".into(), ..begun.clone() }],
            vec![Pane { session: "work".into(), ..begun.clone() }],
            vec![Pane { automatic: None, ..begun.clone() }],
        ] {
            tab.follow(&listed(&panes), |_| false);
            assert!(!tab.is_plain() && tab.label("my-mac", false).ends_with(" · my-mac"), "{panes:?}");
        }
        let back = Pane { automatic: Some("work".into()), session: "work".into(), ..begun };
        tab.follow(&listed(&[back]), |_| false);
        assert!(tab.is_plain());
    }

    #[test]
    fn a_title_is_one_line_of_what_can_be_read() {
        assert_eq!(one_line("vim · notes · my-mac"), "vim · notes · my-mac");
        assert_eq!(one_line(" two\r\nlines\tand \u{2028} more "), "two lines and more");
        assert_eq!(one_line("a\u{1b}[31m\u{7}b\u{9b}c"), "a[31mbc", "no control codes");
        assert_eq!(one_line("exe\u{202e}txt.\u{2066}"), "exetxt.", "nothing turned around");
        assert_eq!(
            one_line("👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}"),
            "👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}",
            "emoji stay whole"
        );
        assert_eq!(one_line("\n \u{0}"), "");
        assert_eq!(
            one_line("work\u{2800}\u{3164}\u{115f}\u{1160}\u{ffa0}\u{1d159}\u{3000}\u{a0} ."),
            "work .",
            "no row of blanks"
        );
        assert_eq!(
            one_line("a\u{ad}\u{34f}\u{61c}\u{180e}\u{2060}\u{2065}\u{206f}\u{fff8}\u{1d173}\u{e0001}\u{e0fff}b"),
            "ab"
        );
        assert_eq!(
            one_line("نمی\u{200c}خواهم 葛\u{e0100}"),
            "نمی\u{200c}خواهم 葛\u{e0100}",
            "letters keep their shape"
        );
        assert_eq!(one_line("🏴\u{e0067}\u{e0062}\u{e007f}"), "🏴", "but such a flag is only a flag");
        for character in (0..=0x10_ffff).filter_map(char::from_u32) {
            let text = format!("a{}b", character.to_string().repeat(9));
            let shown = one_line(&text);
            let is_ignored = IGNORED.iter().any(|range| range.contains(&character));
            if character.is_whitespace() || is_blank(character) {
                assert_eq!(shown, "a b", "{character:?}");
            } else if character.is_control() || is_ignored && !shapes(character) {
                assert_eq!(shown, "ab", "{character:?}");
            } else {
                assert_eq!(shown, text, "{character:?}");
            }
        }
        assert_eq!(one_line(&"é".repeat(100_000)).chars().count(), LONGEST);
    }
}
