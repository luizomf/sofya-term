//! The panel at the right: every pane, the ones that are awake first, and a search that goes to any of them. This file
//! has what it does, with its keys and its mouse. `rows.rs` has what it lists, and `look.rs` how it looks. Nothing here
//! waits for a server or a disk.
//!
//! What its user ends goes to sleep, and is only crossed out here: see `rows::Rows::end`. It leaves the list with
//! `Panel::take_ended`, when they leave the panel, and until then nothing has to be put back to undo that.
//!
//! Only its letters are kept while it's closed, in case it opens again.

mod ago;
#[cfg(test)]
mod ended;
mod find;
mod folders;
mod look;
mod menu;
#[cfg(test)]
mod order;
pub mod recent;
mod rows;
#[cfg(test)]
mod several;

use std::{
    collections::HashMap,
    env, iter,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub use ago::{ago, changes_in};
pub use folders::Found;
pub use look::on_panel;
use look::{Field, Frame, Look, Plan, Shown};
use menu::{Choice, Menu};
use rows::{Entry, Item, Rows, Session, Step};
use sofya_panes::{Pane, SHELLS, Window, agents::Agent};
use winit::{
    event::{ElementState, KeyEvent},
    keyboard::{Key, ModifiersState, NamedKey, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

use crate::{
    calls::Told,
    far,
    keys::Shortcut,
    link::News,
    painter::Mark,
    pin::{self, Says},
    prefix::is_modifier,
    quit::{Ending, Fate, Whole, host},
    search::{Search, Wanted},
    sessions::host as this_machine,
    shells::{Listed, Shells},
    tab::Tab,
    view::View,
};

/// The least room for the terminal beside a pinned panel, in logical pixels: some forty columns. With less, the panel
/// goes over the terminal, and only while it has the keyboard.
const LEAST_BESIDE: f32 = 360.0;
const PAGE: isize = 10;
/// The shortest time between two updates by what programs change.
const BETWEEN: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub size: [u32; 2],
    /// Where the tabs end.
    pub top: i16,
    pub scale: f32,
    /// The height of the foot beside the terminal, in pixels.
    pub foot: i32,
}

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Nothing,
    /// Give the keyboard back, and close unless it's pinned.
    Leave,
    /// Go to this pane, in a new tab or in the one that shows.
    Go {
        pane: u32,
        new_tab: bool,
    },
    /// Begin a session in this folder.
    Begin {
        folder: PathBuf,
        new_tab: bool,
    },
    /// Begin a session with this name in the current folder, in the tab that shows.
    BeginAs(String),
    /// End these, or put them to sleep, after a question if something runs there.
    End(Ending),
    /// Mark this pane, with this name, as not seen, or as seen.
    Mark(u32, String),
    /// Say this over the terminal.
    Say(String),
    /// Remember for the next time whether the panes that sleep are listed.
    Keep,
    Obey(Shortcut),
}

#[derive(Default)]
pub struct Panel {
    open: Option<Open>,
    look: Option<Look>,
    lit: bool,
    folders: folders::Folders,
    /// Beside the terminal it also lists the panes that sleep.
    unfolded: bool,
    /// Beside the terminal it has the icon that hides it, unless the title bar has it. With it, whether it says what it
    /// does, under a mouse that stays.
    pin: Option<Says>,
    /// Its user goes through the panes in their order, so that holds.
    walked: bool,
    /// The keys that went down here and are still down. Whoever has the keyboard next hears nothing of them.
    held: Vec<Held>,
    place: Place,
    /// In pixels from the corner of the window.
    mouse: [f64; 2],
    /// The part of a pixel that the wheel has moved so far.
    wheel: f32,
}

/// A pane that is awake and has no tab in this window, with the link that tells how it is.
struct Other {
    view: View,
    /// The link failed, or the server speaks no common version. All that is known is that the pane is there.
    is_mute: bool,
}

/// Another machine with panes in the list.
#[derive(Default)]
struct Machine {
    host: String,
    /// The home folder of the user there, if it's known.
    home: Option<PathBuf>,
    /// It can't be reached now.
    is_away: bool,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Open {
    pinned: bool,
    typing: bool,
    field: Search,
    /// What an input method hasn't finished yet.
    composing: String,
    rows: Rows,
    menu: Option<Menu>,
    listed: Listed,
    others: Vec<Other>,
    /// By the number of the machine.
    machines: HashMap<u32, Machine>,
    hover: Option<Item>,
    /// The mouse is over the panel.
    pointed: bool,
    /// What is under the mouse changed since it last moved, so a click does nothing.
    unsure: bool,
    scroll: i32,
    /// When it last took how the panes are, and when to do that again.
    followed: Option<Instant>,
    due: Option<Instant>,
    /// The cursor moved, so the list scrolls to it. Otherwise it stays where the wheel left it.
    follows: bool,
    plan: Plan,
    frame: Frame,
    drawn: Option<Vec<Mark>>,
    /// When a time that is shown changes.
    ticks: Option<Instant>,
}

impl Panel {
    pub fn new(unfolded: bool) -> Self {
        Self { unfolded, ..Self::default() }
    }

    pub const fn is_unfolded(&self) -> bool {
        self.unfolded
    }

    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn is_typing(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.typing)
    }

    pub fn is_pinned(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.pinned)
    }

    /// Whether a pinned one is in sight, which its key and its button would close. Out of sight they bring it.
    pub fn shows_pinned(&self) -> bool {
        self.is_pinned() && self.area().is_some()
    }

    /// Opens the panel, with the keyboard if it's `typing`. `tell` gets the folders, on other threads.
    pub fn open(
        &mut self,
        [pinned, typing]: [bool; 2],
        listed: Listed,
        (tabs, here, told): (&[Tab], u32, &HashMap<u32, Told>),
        list: &Shells,
        hear: impl Fn(u64, News) + Clone + Send + 'static,
    ) {
        self.open = Some(Open {
            pinned,
            typing,
            field: Search::default(),
            composing: String::new(),
            rows: Rows::new(self.unfolded),
            menu: None,
            listed: Listed::default(),
            others: vec![],
            machines: HashMap::new(),
            hover: None,
            pointed: false,
            unsure: false,
            scroll: 0,
            followed: None,
            due: None,
            follows: true,
            plan: Plan::default(),
            frame: Frame::default(),
            drawn: None,
            ticks: None,
        });
        self.take(listed, tabs, list, hear);
        self.follow(tabs, here, told);
        self.sort();
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    pub fn shortage(&self) -> Option<&str> {
        self.open.iter().flat_map(|open| &open.others).find_map(|other| other.view.shortage())
    }

    pub fn pin(&mut self, pinned: bool) {
        if let Some(open) = &mut self.open {
            open.pinned = pinned;
        }
        self.settle();
    }

    /// Takes the keyboard. The rows may be put in order first.
    pub fn begin_typing(&mut self) {
        if let Some(open) = &mut self.open {
            open.typing = true;
        }
        self.sort();
    }

    /// Gives the keyboard back, and closes unless it's pinned.
    pub fn leave(&mut self) {
        let Some(open) = &mut self.open else { return };
        if !open.pinned {
            return self.close();
        }
        open.typing = false;
        open.menu = None;
        open.field = Search::default();
        open.composing.clear();
        open.rows.look_for("");
        self.settle();
        self.catch_up();
    }

    /// What its user ended here, for the caller to take off the list. From now on nobody can have it back.
    pub fn take_ended(&mut self) -> Vec<u32> {
        let ended = self.open.as_mut().map_or_default(|open| open.rows.take_ended());
        if !ended.is_empty() {
            self.settle();
        }
        ended
    }

    /// Crosses out what went to sleep, for its user to have back with an undo. False if they have left the panel, and
    /// can't.
    pub fn note_ended(&mut self, ending: &Ending, asleep: &[u32]) -> bool {
        let Some(open) = self.open.as_mut().filter(|open| open.typing) else { return false };
        open.rows.end(ending.name.clone(), matches!(ending.whole, Whole::Session(_)), asleep.to_vec());
        open.follows = true;
        self.settle();
        true
    }

    fn undo(&mut self) -> Wish {
        if let Some(open) = &mut self.open {
            open.follows |= open.rows.undo();
        }
        self.settle();
        Wish::Nothing
    }

    /// Asks for the end of what the cursor is on, or for its sleep. The panel shows it as it was a moment ago, so
    /// whoever does this has to look whether something runs there.
    ///
    /// Not on another machine. What runs there is only known from what it said last, and it would end what has begun
    /// since.
    fn end(&self, fate: Fate) -> Wish {
        let Some(rows) = self.open.as_ref().map(|open| &open.rows) else { return Wish::Nothing };
        let (Some((group, row)), Some(cursor)) = (rows.chosen(), rows.cursor()) else { return Wish::Nothing };
        let (Item::Window(pane) | Item::Split(pane) | Item::Session(pane)) = *cursor else { return Wish::Nothing };
        if !is_here(pane) {
            let host = group.host.as_deref().unwrap_or("another machine");
            if row.entry.away {
                let way_out = "end it from its tab later, or close its tabs and it leaves this list";
                return Wish::Say(format!("there's no way to {host} now: {way_out}"));
            }
            return Wish::Say(format!("this is on {host}: go there first, and end it from its tab"));
        }
        Wish::End(match (cursor, rows.whole(pane)) {
            (Item::Session(_), Some((name, panes))) => {
                Ending::new(name.into(), Whole::Session(rows.count_windows(pane)), panes, fate)
            }
            (Item::Window(_), _) if row.entry.is_split() => {
                Ending::new(look::called(group, row), Whole::Window, rows.shells(pane), fate)
            }
            _ => Ending::new(look::called(group, row), Whole::Shell, vec![pane], fate),
        })
    }

    /// Asks to mark the pane that the cursor is on. A whole session has no answer.
    fn mark(&self) -> Wish {
        let rows = self.open.as_ref().map(|open| &open.rows);
        match rows.and_then(|rows| rows.cursor().zip(rows.chosen())) {
            Some((Item::Window(_) | Item::Split(_), (group, row))) => {
                Wish::Mark(row.entry.marked_pane(), look::called(group, row))
            }
            _ => Wish::Nothing,
        }
    }

    /// Does what this line of the menu says.
    fn choose(&mut self, choice: Option<Choice>) -> Wish {
        let Some(open) = &mut self.open else { return Wish::Nothing };
        let Some(Menu { of, session, shells, .. }) = open.menu.take() else { return Wish::Nothing };
        if open.rows.cursor() != Some(&of) {
            self.settle();
            return Wish::Nothing; // it has left the list, and the line was never about the one beside it
        }
        if let (Some(Choice::EndSession), Item::Window(pane) | Item::Split(pane)) = (choice, of)
            && let Some(window) = open.rows.window(pane)
        {
            open.rows.point_to(Item::Session(window)); // all that would go lights up
        }
        let target = open.rows.target();
        self.settle();
        match choice {
            Some(Choice::Go) => go(target.as_ref(), false),
            Some(Choice::GoInNewTab) => go(target.as_ref(), true),
            Some(Choice::Mark) => self.mark(),
            Some(choice @ (Choice::Sleep | Choice::End)) => {
                let mut wish = self.end(if choice == Choice::End { Fate::End } else { Fate::Sleep });
                if let Wish::End(ending) = &mut wish
                    && ending.whole == Whole::Window
                {
                    ending.panes.retain(|pane| shells.contains(pane)); // nor one that was split off it since
                }
                wish
            }
            Some(Choice::EndSession) => {
                let mut wish = self.end(Fate::End);
                if let Wish::End(ending) = &mut wish {
                    ending.panes.retain(|pane| session.contains(pane)); // one that joined since wasn't counted
                    let rows = self.open.as_ref().map(|open| &open.rows);
                    ending.whole = Whole::Session(rows.map_or(0, |rows| rows.count_windows_with(&ending.panes)));
                }
                wish
            }
            None => Wish::Nothing,
        }
    }

    /// Opens the menu of the pane or the session under the mouse, which also takes the cursor and the keyboard.
    pub fn open_menu(&mut self) {
        let mouse = whole(self.mouse);
        let found = self.find().or_else(|| self.find_session());
        let Some(open) = &mut self.open else { return };
        open.menu = None;
        open.drawn = None;
        if std::mem::take(&mut open.unsure) {
            return; // as in `click`
        }
        let Some(item @ (Item::Window(pane) | Item::Split(pane) | Item::Session(pane))) = found else { return };
        if open.rows.is_over_item(&item) {
            return;
        }
        open.typing = true; // nothing moves, as it would in `begin_typing`
        open.rows.point_to(item.clone());
        open.hover = None;
        if let Some((_, row)) = open.rows.chosen() {
            open.menu = Some(Menu::new(&open.rows, &row.entry, item, is_here(pane), mouse));
        }
    }

    /// The session whose name is under the mouse.
    fn find_session(&self) -> Option<Item> {
        let open = self.open.as_ref()?;
        let group = open.plan.named(self.place_in_list()?)?;
        let Item::Window(pane) = open.rows.last_used_in(group)? else { return None };
        Some(if open.rows.has_others(pane) { Item::Session(pane) } else { Item::Window(pane) })
    }

    /// The session whose name is under the mouse, with its machine.
    fn named(&self) -> Option<(String, Option<String>)> {
        let open = self.open.as_ref()?;
        let group = open.rows.groups().get(open.plan.named(self.place_in_list()?)?)?;
        Some((group.name.clone(), group.host.clone()))
    }

    /// Puts all in order again, unless the user is in the panel. Returns whether something moved.
    fn catch_up(&mut self) -> bool {
        let is_free = !self.walked && self.open.as_ref().is_some_and(Open::is_free);
        is_free && self.change(Rows::order)
    }

    /// Keeps every pane in its place, or no longer. Returns whether something moved.
    pub fn hold(&mut self, holds: bool) -> bool {
        self.walked = holds;
        self.catch_up()
    }

    /// The panes on top, in order, and the one of them where the user is.
    pub fn on_top(&self) -> Option<(Vec<u32>, Option<u32>)> {
        self.open.as_ref().map(|open| open.rows.top())
    }

    fn sort(&mut self) {
        if let Some(open) = &mut self.open {
            open.rows.sort();
            (open.scroll, open.follows) = (0, true);
            (open.hover, open.unsure) = (None, false);
        }
        self.settle();
    }

    /// Looks for folders where a session could begin. Those from the last time show meanwhile.
    pub fn read_folders(&mut self, tell: impl Fn(Found) + Clone + Send + 'static) {
        if let Some(open) = &self.open {
            let home = env::home_dir();
            self.folders.read(&folders_of(&open.listed.panes), home.as_deref(), tell);
        }
    }

    pub fn take_folders(&mut self, found: Found) {
        self.folders.take(found);
        self.change(|_| {});
    }

    /// Takes the new list, and connects to the panes that are awake and have no tab here, since nothing else tells how
    /// they are.
    pub fn take(
        &mut self,
        mut listed: Listed,
        tabs: &[Tab],
        list: &Shells,
        hear: impl Fn(u64, News) + Clone + Send + 'static,
    ) {
        let Some(open) = &mut self.open else { return };
        listed.panes.retain(|pane| !pane.covered);
        let panes = &listed.panes;
        let mut before = std::mem::take(&mut open.others);
        for pane in panes {
            if tabs.iter().any(|tab| tab.has(pane.number)) {
                continue;
            }
            let at = before.iter().position(|other| other.view.pane.number == pane.number);
            let mut view = at.map_or_else(|| View::new(pane.clone()), |at| before.swap_remove(at).view);
            view.pane = pane.clone();
            let is_mute = view.find(list, hear.clone()).is_err();
            if is_mute || view.is_awake() {
                open.others.push(Other { view, is_mute });
            }
        }
        open.machines.clear();
        for pane in panes {
            if let Some(machine) = far::machine_of(pane.number) {
                let known = |far::Known { host, home, trouble, .. }| Machine { host, home, is_away: trouble.is_some() };
                let found = || list.known(pane.number).map_or_default(known);
                open.machines.entry(machine).or_insert_with(found);
            }
        }
        open.listed = listed;
    }

    /// Whether to take what a program changed, such as a title. Some change it many times a second, and each time the
    /// window is painted again. If it's too early, `due` says when to ask again.
    pub fn is_time(&mut self, now: Instant) -> bool {
        let Some(open) = &mut self.open else { return false };
        open.due = open.followed.map(|last| last + BETWEEN).filter(|due| *due > now);
        open.due.is_none()
    }

    pub fn due(&self) -> Option<Instant> {
        self.open.as_ref()?.due
    }

    pub fn ticks(&self) -> Option<Instant> {
        self.area()?;
        self.open.as_ref()?.ticks.into_iter().chain(self.pin.and_then(Says::due)).min()
    }

    /// Whether a time that is shown has changed, and the panel has to be painted again. It's true only once for each
    /// change: a window that the system doesn't show would be asked to paint without end.
    pub fn tick(&mut self, now: Instant) -> bool {
        let says = self.pin.as_mut().is_some_and(|says| says.tick(now));
        self.open.as_mut().is_some_and(|open| {
            let is_time = open.ticks.take_if(|ticks| *ticks <= now).is_some() || says;
            open.drawn = open.drawn.take().filter(|_| !is_time);
            is_time
        })
    }

    /// Takes how the panes are now. Returns whether anything of it shows.
    pub fn follow(&mut self, tabs: &[Tab], here: u32, told: &HashMap<u32, Told>) -> bool {
        let Some(open) = &mut self.open else { return false };
        (open.followed, open.due) = (Some(Instant::now()), None);
        let of_tabs = tabs.iter().flat_map(Tab::views).map(|view| (view, view.is_awake()));
        let views: Vec<_> = of_tabs.chain(open.others.iter().map(|other| (&other.view, true))).collect();
        let find = |pane: &Pane| views.iter().find(|(view, _)| view.pane.number == pane.number);
        let machine = |pane: &Pane| far::machine_of(pane.number).and_then(|machine| open.machines.get(&machine));
        let windows = open.listed.windows();
        // `is_part` is for one of the shells of a window that has several.
        let entry = |pane: &Pane, is_plain: bool, is_part: bool| {
            let found = find(pane);
            let (name, title, host) = describe(pane, found.map(|(view, _)| *view), is_part);
            let home = machine(pane).map_or_else(env::home_dir, |machine| machine.home.clone());
            let readable = |folder: &Path| from_home(folder, home.as_deref());
            let folder = || pane.folder.as_deref().map_or_default(readable);
            let path = found.and_then(|(view, _)| view.folder()).or_else(|| pane.folder.clone());
            let path = path.map_or_default(|folder| readable(&folder));
            let agent = found.and_then(|(view, _)| view.agent());
            // Its session is called `ssh garden`, and its user is on that machine. The folder is only where they left
            // from.
            let is_all_said = is_plain && host && !is_part;
            let title = if is_all_said { String::new() } else { title };
            let path = if is_all_said { String::new() } else { path };
            let told = told.get(&pane.number).cloned().unwrap_or_default();
            let unseen = told.unseen(false);
            let Told { sign, words, since, .. } = told;
            Entry {
                pane: pane.number,
                number: windows.of_pane(pane.number).filter(|_| !is_plain).map_or(0, |window| windows.index(window)),
                address: far::address(&windows, pane, None),
                tells: !is_plain && !is_shown_by_its_picture(&name, agent),
                name: if is_all_said {
                    String::new()
                } else if is_plain && !is_part {
                    folder()
                } else {
                    name
                },
                title,
                host: host && !is_all_said,
                folder: last_part(&path),
                path,
                agent,
                awake: found.is_some_and(|(_, awake)| *awake),
                away: machine(pane).is_some_and(|machine| machine.is_away),
                rang: found.is_some_and(|(view, _)| view.rang),
                printed: found.is_some_and(|(view, _)| view.printed),
                sign,
                words,
                since,
                unseen,
                here: pane.number == here,
                visited: pane.visited,
                ended: false, // `Rows` knows
                splits: vec![],
            }
        };
        let window = |window: &Window, is_plain: bool| {
            let first = entry(window.first(), is_plain, false);
            if !window.is_split() {
                return first;
            }
            let name = if is_plain { first.name.clone() } else { window.first().name.clone() };
            let address = format!("{}:{}", far::name(window.session()), windows.index(window));
            Entry { tells: !is_plain && !name.is_empty(), name, address, ..first }
                .with(window.panes().map(|pane| entry(pane, is_plain, true)).collect())
        };
        let session = |key: &str| {
            let is_plain = windows.is_plain(key);
            let first = windows.session(key).next();
            let what_runs = |pane: &Pane| {
                find(pane).map_or_else(|| View::new(pane.clone()).what_runs(), |(view, _)| view.what_runs())
            };
            let run = |window: &Window| look::each_once(window.panes().map(what_runs));
            let name = first.filter(|_| is_plain).map_or_else(|| far::name(key).into(), run);
            // Two machines may have sessions of the same name.
            let host = first.map(Window::first).and_then(machine).map(|machine| machine.host.clone());
            Session {
                key: key.into(),
                name: host.as_ref().map_or_else(|| name.clone(), |host| format!("{name} · {host}")),
                host,
                entries: windows.session(key).map(|one| window(one, is_plain)).collect(),
            }
        };
        let now = windows.sessions().into_iter().map(session).collect();
        let is_free = !self.walked && open.is_free();
        self.change(|rows| {
            rows.follow(now);
            if is_free {
                rows.order();
            }
        })
    }

    /// Changes what is listed. Something else may be under the mouse after that.
    fn change(&mut self, change: impl FnOnce(&mut Rows)) -> bool {
        let under = (self.find(), self.named()); // the right button also takes the name of a session
        let Some(open) = &mut self.open else { return false };
        let (before, slept) = (open.rows.groups().to_vec(), open.rows.fold());
        change(&mut open.rows);
        open.rows.set_folders(self.folders.without(&folders_of(&open.listed.panes)));
        let (after, sleep) = (open.rows.groups(), open.rows.fold());
        if after == before && sleep == slept {
            return false;
        }
        self.settle();
        if (self.find(), self.named()) != under
            && let Some(open) = &mut self.open
        {
            (open.hover, open.unsure) = (None, true);
        }
        true
    }

    /// Takes news from a link of the panel. Gives them back if the link isn't one.
    pub fn hear(&mut self, link: u64, news: News) -> Option<News> {
        let others = self.open.iter_mut().flat_map(|open| &mut open.others);
        let Some(Other { view, .. }) = others.into_iter().find(|other| other.view.id == link) else {
            return Some(news);
        };
        match news {
            News::Status(status) => {
                view.rang = false; // it comes again, until somebody has been there
                view.note(*status);
            }
            News::Alternate(alternate) => view.alternate = Some(alternate),
            News::Direct(direct) => view.direct = direct,
            News::Bell => view.rang = true,
            News::Over(_) => view.end(None),
            // No window shows this pane, and notifications are for those with a tab.
            _ => {}
        }
        if let Some(open) = &mut self.open {
            open.others.retain(|other| other.is_mute || other.view.is_awake());
        }
        None
    }

    /// Fits the panel in the window. Returns how much of the width it takes from the terminal, in pixels.
    pub fn fit(&mut self, place: Place) -> u32 {
        if place != self.place {
            self.place = place;
            self.settle();
        }
        self.room()
    }

    /// Whether it has the icon that hides it while it's beside the terminal: the window says so where the title bar
    /// hasn't that icon.
    pub fn wear_pin(&mut self, wears: bool) {
        if wears != self.pin.is_some() {
            self.pin = wears.then(Says::default);
            self.settle();
        }
    }

    pub fn room(&self) -> u32 {
        if !self.is_beside() {
            return 0;
        }
        let far = (look::BESIDE + look::MARGIN) * self.place.scale;
        crate::row::whole(far).unsigned_abs().into()
    }

    fn is_beside(&self) -> bool {
        let least = (2.0f32.mul_add(look::MARGIN, look::BESIDE) + LEAST_BESIDE) * self.place.scale;
        self.is_pinned() && self.place.size[0] >= u32::from(crate::row::whole(least).unsigned_abs())
    }

    /// The corner and the size, in pixels, if it shows.
    pub fn area(&self) -> Option<[i32; 4]> {
        self.open.as_ref().filter(|open| open.typing || self.is_beside()).map(|open| open.frame.area)
    }

    pub fn floats(&self) -> bool {
        self.is_typing() && !self.is_beside()
    }

    pub fn caret(&self) -> Option<[i32; 4]> {
        let (open, look) = (self.open.as_ref().filter(|open| open.typing)?, self.look.as_ref()?);
        Some(open.frame.typing(&open.field(), look))
    }

    /// Tells it whether the window has the keyboard. Without it nothing in the panel is lit.
    pub fn light(&mut self, lit: bool) {
        if lit != self.lit {
            self.lit = lit;
            self.dress();
        }
    }

    fn settle(&mut self) {
        let is_beside = self.is_beside();
        let has_pin = self.pin.is_some() && is_beside;
        let Some(open) = &mut self.open else { return };
        let Place { size, top, scale, foot } = self.place;
        if scale <= 0.0 {
            return;
        }
        let look = self.look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        let look = self.look.insert(look.unwrap_or_else(|| Look::new(scale)));
        let size = size.map(|side| i32::try_from(side).unwrap_or(i32::MAX));
        // Beside the terminal it's as high as the window, and the tabs are only over the terminal.
        let (top, foot) = if is_beside { (0, Some(foot)) } else { (top.into(), None) };
        open.rows.set_beside(is_beside);
        let folds = open.rows.fold().is_some();
        // The width doesn't depend on what is listed.
        let width = Frame::new(size, top, 0, foot, folds, look).area[2];
        open.plan = Plan::new(&open.rows, width, look);
        open.frame = Frame::new(size, top, open.plan.height, foot, folds, look);
        open.frame.pin = has_pin;
        let view = open.frame.view();
        let follows = std::mem::take(&mut open.follows) && open.typing;
        if let Some(cursor) = open.rows.cursor().filter(|_| follows) {
            open.scroll = open.plan.follow(&open.rows, cursor, open.scroll, view, look);
        }
        open.scroll = open.plan.limit(open.scroll, view, look);
        open.drawn = None;
    }

    /// Turns the signs of agents that work, which are added to `turning`. `above` goes over them.
    pub fn turn(&mut self, above: &[Mark], turning: &mut Vec<Mark>) {
        self.marks();
        let Some(look) = &self.look else { return };
        let marks = self.open.as_mut().and_then(|open| open.drawn.as_mut());
        if let Some(marks) = marks {
            look.signs.turn(marks, above, turning);
        }
    }

    pub fn marks(&mut self) -> &[Mark] {
        let (is_there, is_beside) = (self.area().is_some(), self.is_beside());
        if self.is_stale() {
            self.dress();
        }
        let (Some(open), Some(look)) = (self.open.as_mut().filter(|_| is_there), &mut self.look) else { return &[] };
        if open.drawn.is_none() {
            let place = match open.rows.cursor() {
                Some(Item::Folder(folder)) => Some(readable(folder)),
                Some(Item::Fold) if open.rows.fold().is_some_and(|fold| fold.is_open) => {
                    Some("only those awake".into())
                }
                Some(Item::Fold) => Some("those asleep too".into()),
                _ => None,
            };
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
            let now = u64::try_from(now).unwrap_or(u64::MAX);
            let looked = if open.rows.is_lost() { looked(&open.machines) } else { String::new() };
            let next = open.rows.times().map(|since| changes_in(since, now)).min().filter(|_| is_beside);
            open.ticks = next.map(|next| Instant::now() + next);
            let says = (self.pin == Some(Says::Now)).then(|| pin::says(true));
            let shown = Shown {
                rows: &open.rows,
                field: &open.field(),
                hover: open.hover.as_ref(),
                says: says.as_deref(),
                is_lit: open.typing && self.lit,
                is_pinned: open.pinned,
                scroll: open.scroll,
                place,
                looked: &looked,
                now,
                ends: matches!(
                    open.rows.cursor(),
                    Some(Item::Window(pane) | Item::Split(pane) | Item::Session(pane)) if is_here(*pane)
                ),
                menu: open.menu.as_ref(),
            };
            open.drawn = Some(look::marks(&shown, &open.plan, &open.frame, look));
        }
        open.drawn.as_deref().unwrap_or_default()
    }

    /// Whether only the panel may have this key event: it belongs to a key that went down here.
    pub fn swallows(&mut self, event: &KeyEvent) -> bool {
        let typing = self.is_typing();
        swallows(&mut self.held, typing, event.physical_key, event.state, event.repeat)
    }

    /// Notes the key that opened or closed the panel.
    pub fn hold_key(&mut self, key: PhysicalKey) {
        self.held.retain(|held| held.key != key);
        self.held.push(Held { key, types: false });
    }

    pub fn press(&mut self, event: &KeyEvent, modifiers: ModifiersState, shortcut: Option<Shortcut>) -> Wish {
        let key = event.key_without_modifiers();
        self.press_key(&key, event.text.as_deref(), modifiers, shortcut, event.repeat)
    }

    /// Does this without a key, as from a menu or a button. The panel has to take it: see `takes`.
    pub fn choose_shortcut(&mut self, shortcut: Shortcut) -> Wish {
        let no_key = Key::Unidentified(winit::keyboard::NativeKey::Unidentified);
        self.press_key(&no_key, None, ModifiersState::empty(), Some(shortcut), false)
    }

    fn press_key(
        &mut self,
        key: &Key,
        typed: Option<&str>,
        modifiers: ModifiersState,
        shortcut: Option<Shortcut>,
        repeat: bool,
    ) -> Wish {
        let Some(open) = &mut self.open else { return Wish::Nothing };
        if is_modifier(key) {
            return Wish::Nothing;
        }
        if let Some(menu) = &mut open.menu {
            open.drawn = None;
            match key {
                Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => {
                    menu.go(*key == Key::Named(NamedKey::ArrowDown));
                    return Wish::Nothing;
                }
                Key::Named(NamedKey::Enter) if repeat => return Wish::Nothing,
                Key::Named(NamedKey::Enter) => {
                    let choice = menu.chosen();
                    return self.choose(choice);
                }
                Key::Named(NamedKey::Escape) => return self.choose(None),
                _ => open.menu = None, // the key is for the pane, as without the menu
            }
        }
        let (command, control) = (modifiers.super_key(), modifiers.control_key());
        let is_plain = (modifiers & !ModifiersState::SHIFT).is_empty();
        let acts = *key == Key::Named(NamedKey::Enter) || matches!(shortcut, Some(Shortcut::End | Shortcut::NotSeen));
        if open.rows.take_strayed() && acts {
            return Wish::Nothing; // it was meant for the row that has just left, as in `click`
        }
        let step = match key.as_ref() {
            Key::Named(NamedKey::Escape) if is_plain && open.rows.is_lost() => {
                return self.edit(&Key::Named(NamedKey::Backspace), None, ModifiersState::SUPER);
            }
            Key::Named(NamedKey::Escape) => return Wish::Leave,
            Key::Named(NamedKey::Enter) if control || modifiers.alt_key() || repeat => return Wish::Nothing,
            // With Enter alone, each typo would begin a session.
            Key::Named(NamedKey::Enter) if open.rows.is_lost() && command => {
                return Wish::BeginAs(open.rows.query().into());
            }
            Key::Named(NamedKey::Enter) if open.rows.cursor() == Some(&Item::Fold) => return self.toggle_fold(),
            Key::Named(NamedKey::Enter) => return go(open.rows.target().as_ref(), command),
            Key::Named(NamedKey::Tab) if is_plain => {
                if modifiers.shift_key() {
                    Step::Previous
                } else {
                    Step::Next
                }
            }
            Key::Named(NamedKey::ArrowDown) if is_plain => Step::Down(1),
            Key::Named(NamedKey::ArrowUp) if is_plain => Step::Down(-1),
            Key::Named(NamedKey::PageDown) => Step::Down(PAGE),
            Key::Named(NamedKey::PageUp) => Step::Down(-PAGE),
            Key::Named(NamedKey::ArrowDown | NamedKey::End) => Step::Last,
            Key::Named(NamedKey::ArrowUp | NamedKey::Home) => Step::First,
            Key::Named(NamedKey::ArrowRight) if is_plain && open.field.text().is_empty() => Step::Right(1),
            Key::Named(NamedKey::ArrowLeft) if is_plain && open.field.text().is_empty() => Step::Right(-1),
            // As in fzf, and in a shell.
            Key::Character("n" | "j") if modifiers == ModifiersState::CONTROL => Step::Down(1),
            Key::Character("p" | "k") if modifiers == ModifiersState::CONTROL => Step::Down(-1),
            Key::Character("u") if modifiers == ModifiersState::CONTROL => {
                return self.edit(&Key::Named(NamedKey::Backspace), None, ModifiersState::SUPER);
            }
            Key::Character("w") if modifiers == ModifiersState::CONTROL => {
                return self.edit(&Key::Named(NamedKey::Backspace), None, ModifiersState::ALT);
            }
            Key::Character("c" | "g" | "[") if modifiers == ModifiersState::CONTROL => return Wish::Leave,
            Key::Named(NamedKey::Backspace) => return self.edit(key, None, modifiers),
            Key::Character("z") if modifiers == ModifiersState::SUPER => return self.undo(),
            _ => {
                return match shortcut {
                    Some(Shortcut::End) => self.end(Fate::End),
                    Some(Shortcut::NotSeen) => self.mark(),
                    Some(Shortcut::SelectAll | Shortcut::Search) => {
                        open.field.focus();
                        self.settle();
                        Wish::Nothing
                    }
                    Some(Shortcut::Close) => Wish::Leave,
                    Some(shortcut) if is_harmless(shortcut) => Wish::Obey(shortcut),
                    Some(_) => Wish::Nothing,
                    None => self.edit(key, typed, modifiers),
                };
            }
        };
        open.rows.go(step);
        open.follows = true;
        self.settle();
        Wish::Nothing
    }

    fn toggle_fold(&mut self) -> Wish {
        if let Some(open) = &mut self.open {
            self.unfolded = open.rows.toggle_fold();
            (open.hover, open.follows) = (None, true);
        }
        self.settle();
        Wish::Keep
    }

    fn edit(&mut self, key: &Key, typed: Option<&str>, modifiers: ModifiersState) -> Wish {
        let Some(open) = &mut self.open else { return Wish::Nothing };
        if open.field.press(key, typed, modifiers) == Wanted::Search {
            open.look();
        }
        self.settle();
        Wish::Nothing
    }

    /// Inserts text from a paste, a drop or an input method.
    pub fn insert(&mut self, text: &str) {
        if let Some(open) = &mut self.open {
            open.field.insert(text);
            open.look();
        }
        self.settle();
    }

    pub fn compose(&mut self, text: &str) {
        if let Some(open) = &mut self.open {
            open.menu = open.menu.take().filter(|_| text.is_empty());
            text.clone_into(&mut open.composing);
            open.drawn = None;
        }
    }

    /// Takes the place of the mouse, in pixels. Returns whether something looks different.
    pub fn point(&mut self, at: [f64; 2]) -> bool {
        let is_still = whole(at) == whole(self.mouse); // on a Mac, winit also tells the place with each click
        self.mouse = at;
        let found = self.find();
        let Some(open) = &mut self.open else { return false };
        (open.unsure, open.pointed) = (open.unsure && is_still, true);
        if let (Some(menu), Some(look)) = (&mut open.menu, &self.look) {
            let lit = look::menu::find(menu, whole(at), &open.frame, look);
            let changes = lit != menu.lit && !is_still; // the arrows may have moved it since
            if changes {
                (menu.lit, open.drawn) = (lit, None);
            }
            return changes;
        }
        // The time before the icon says what it does is told to the window with the next tick.
        let is_on_pin = found == Some(Item::Pin);
        let says = self.pin.as_mut().is_some_and(|says| says.point(is_on_pin, Instant::now()));
        let changes = found != open.hover || says;
        if changes {
            open.hover = found;
            open.drawn = None;
        }
        changes
    }

    /// The mouse left the panel, or the window is no longer in front.
    pub fn forget_mouse(&mut self) -> bool {
        let Some(open) = &mut self.open else { return false };
        let unsaid = self.pin.as_mut().is_some_and(|says| says.point(false, Instant::now()));
        let forgot = open.hover.take().is_some() || unsaid;
        open.drawn = open.drawn.take().filter(|_| !forgot);
        let was_pointed = std::mem::take(&mut open.pointed);
        was_pointed && self.catch_up() || forgot
    }

    /// Does what Enter would do there. On the search it takes the keyboard.
    pub fn click(&mut self, new_tab: bool) -> Wish {
        let found = self.find();
        let mouse = whole(self.mouse);
        let Some(open) = &mut self.open else { return Wish::Nothing };
        if let (Some(menu), Some(look)) = (&open.menu, &self.look) {
            let line = look::menu::find(menu, mouse, &open.frame, look);
            let choice = line.map(|line| menu.lines[line].choice);
            return self.choose(choice);
        }
        if std::mem::take(&mut open.unsure) {
            return Wish::Nothing; // it was meant for what was there before
        }
        if let Some(item) = found {
            match item {
                Item::Fold => return self.toggle_fold(),
                Item::New => return Wish::BeginAs(open.rows.query().into()),
                Item::Undo => return self.undo(),
                Item::Pin => {
                    if let Some(says) = &mut self.pin {
                        says.click();
                    }
                    open.drawn = None;
                    return Wish::Obey(Shortcut::Pin);
                }
                item if open.rows.is_over_item(&item) => return Wish::Nothing,
                Item::Window(_) | Item::Split(_) | Item::Session(_) | Item::Folder(_) => {}
            }
            open.rows.point_to(item);
            self.settle();
            return self.open.as_ref().map_or(Wish::Nothing, |open| go(open.rows.target().as_ref(), new_tab));
        }
        let [_, y] = whole(self.mouse);
        if (open.frame.search[0]..open.frame.search[1]).contains(&y) {
            if open.typing {
                open.field.focus();
            } else {
                self.begin_typing();
            }
            self.settle();
        }
        Wish::Nothing
    }

    fn find(&self) -> Option<Item> {
        let open = self.open.as_ref()?;
        let [x, y] = whole(self.mouse);
        let [left, _, width, _] = open.frame.area;
        if let Some([left, top, width, height]) = open.frame.pin_area(self.look.as_ref()?)
            && (left..left + width).contains(&x)
            && (top..top + height).contains(&y)
        {
            return Some(Item::Pin);
        }
        if (open.frame.fold[0]..open.frame.fold[1]).contains(&y) {
            return (left..left + width).contains(&x).then_some(Item::Fold);
        }
        if y >= open.frame.fold[1] {
            let [left, top, width, height] = open.frame.undo(self.look.as_ref()?);
            let is_there = (left..left + width).contains(&x) && (top..top + height).contains(&y);
            return (is_there && open.rows.farewell().is_some()).then_some(Item::Undo);
        }
        open.plan.find(&open.rows, self.place_in_list()?)
    }

    /// Where the mouse is in the list, however far that is scrolled.
    fn place_in_list(&self) -> Option<[i32; 2]> {
        let open = self.open.as_ref()?;
        let [x, y] = whole(self.mouse);
        let shows = (open.frame.list[0]..open.frame.list[1]).contains(&y);
        let look = self.look.as_ref().filter(|_| shows)?;
        let y = open.plan.under(y - open.frame.list[0], open.scroll, open.frame.view(), look)?;
        Some([x - open.frame.area[0], y])
    }

    /// Nothing moves under an open menu, as on a Mac. It doesn't close either: a tap with two fingers, which opens it, may
    /// scroll a little too.
    pub fn scroll(&mut self, down: f32) {
        if self.open.as_ref().is_some_and(|open| open.menu.is_some()) {
            return;
        }
        self.wheel += down;
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        #[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels at a time")]
        let down = whole as i32;
        let (Some(open), Some(look)) = (&mut self.open, &self.look) else { return };
        let scroll = open.plan.limit(open.scroll.saturating_add(down), open.frame.view(), look);
        if scroll != open.scroll {
            (open.scroll, open.hover, open.drawn) = (scroll, None, None);
        }
    }

    pub fn dress(&mut self) {
        if let Some(open) = &mut self.open {
            open.drawn = None;
        }
    }

    pub fn is_stale(&self) -> bool {
        let is_late = |open: &Open| open.ticks.is_some_and(|ticks| ticks <= Instant::now());
        self.open.as_ref().is_some_and(|open| open.drawn.is_none() || is_late(open))
    }
}

impl Open {
    /// Whether what is in the panel may move: the user has neither the keyboard nor the mouse in it.
    const fn is_free(&self) -> bool {
        !self.typing && !self.pointed
    }

    fn field(&self) -> Field {
        Field {
            text: format!("{}{}", self.field.text(), self.composing),
            all: self.field.is_selected() && self.composing.is_empty(),
            typing: self.typing,
        }
    }

    fn look(&mut self) {
        self.rows.look_for(self.field.text());
        (self.scroll, self.follows) = (0, true);
        (self.hover, self.unsure) = (None, false);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    key: PhysicalKey,
    /// It went down in the panel, so it repeats there. The key that opened the panel doesn't: it would close it again,
    /// or type in it.
    types: bool,
}

/// `held` has the keys that went down in the panel, or opened it. Each of them is the panel's until it's up, whoever
/// has the keyboard then. So an Enter that goes to a pane doesn't reach its shell if it's held too long.
fn swallows(held: &mut Vec<Held>, typing: bool, key: PhysicalKey, state: ElementState, repeat: bool) -> bool {
    let at = held.iter().position(|one| one.key == key);
    match (state, at) {
        (ElementState::Released, Some(at)) => {
            held.swap_remove(at);
            true
        }
        // It went down before the panel had the keyboard, and whoever heard that also has to hear this.
        (ElementState::Released, None) => false,
        (ElementState::Pressed, Some(at)) if repeat => !(typing && held[at].types),
        (ElementState::Pressed, None) if repeat => typing,
        (ElementState::Pressed, at) => {
            // Its release was never heard, as when another app had the keyboard meanwhile.
            if let Some(at) = at {
                held.swap_remove(at);
            }
            if typing {
                held.push(Held { key, types: true });
            }
            false
        }
    }
}

/// Whether this pane is on this machine.
const fn is_here(pane: u32) -> bool {
    far::machine_of(pane).is_none()
}

fn go(item: Option<&Item>, new_tab: bool) -> Wish {
    match item {
        Some(Item::Window(pane) | Item::Split(pane)) => Wish::Go { pane: *pane, new_tab },
        Some(Item::Folder(folder)) => Wish::Begin { folder: folder.clone(), new_tab },
        Some(Item::Session(_) | Item::Fold | Item::New | Item::Undo | Item::Pin) | None => Wish::Nothing,
    }
}

/// Whether this does something while the panel has the keyboard.
#[cfg(any(target_os = "macos", test))]
pub const fn takes(shortcut: Shortcut) -> bool {
    let is_own = matches!(
        shortcut,
        Shortcut::End | Shortcut::NotSeen | Shortcut::SelectAll | Shortcut::Search | Shortcut::Close
    );
    is_own || is_harmless(shortcut)
}

/// What the window still does while the panel is open. Other shortcuts are for the terminal, and some of them would end
/// a shell or clear a screen that nobody is looking at.
const fn is_harmless(shortcut: Shortcut) -> bool {
    matches!(
        shortcut,
        Shortcut::Panel
            | Shortcut::Pin
            | Shortcut::NextCall
            | Shortcut::Paste
            | Shortcut::Bigger
            | Shortcut::Smaller
            | Shortcut::OwnSize
            | Shortcut::Settings
            | Shortcut::Reload
            | Shortcut::FullScreen
            | Shortcut::Bar
            | Shortcut::Row
            | Shortcut::Status
            | Shortcut::Emoji
            | Shortcut::Minimize
            | Shortcut::Open
            | Shortcut::OpenTab
            | Shortcut::Reopen
            | Shortcut::Tab(_)
            | Shortcut::NextTab
            | Shortcut::PreviousTab
            | Shortcut::Walk(_)
            | Shortcut::LastUsed
    )
}

/// Whether it shows another tab, so that its user is done with the panel.
pub const fn goes_elsewhere(shortcut: Shortcut) -> bool {
    matches!(
        shortcut,
        Shortcut::Open
            | Shortcut::OpenTab
            | Shortcut::Reopen
            | Shortcut::Tab(_)
            | Shortcut::NextTab
            | Shortcut::PreviousTab
            | Shortcut::Walk(_)
            | Shortcut::LastUsed
            | Shortcut::NextCall
    )
}

/// The folders of the sessions on this machine.
fn folders_of(panes: &[Pane]) -> Vec<&Path> {
    panes
        .iter()
        .filter(|pane| far::machine_of(pane.number).is_none())
        .filter_map(|pane| pane.folder.as_deref())
        .collect()
}

/// What the header of one of several terminals says of it: what runs there, and the host of an ssh.
pub fn name_of(view: &View) -> String {
    let (name, title, is_host) = describe(&view.pane, Some(view), true);
    if is_host { format!("{name} {title}") } else { name }
}

/// A folder of this machine as a prompt shows it.
pub fn readable(folder: &Path) -> String {
    from_home(folder, env::home_dir().as_deref())
}

fn from_home(folder: &Path, home: Option<&Path>) -> String {
    let within = home.and_then(|home| folder.strip_prefix(home).ok().map(|rest| Path::new("~").join(rest)));
    sofya_panes::readable(&within.as_deref().unwrap_or(folder).to_string_lossy())
}

/// A shell has `>_` and an agent its own picture. Any other program is known by its name.
fn is_shown_by_its_picture(name: &str, agent: Option<&Agent>) -> bool {
    agent.map_or_else(|| SHELLS.contains(&name.trim_start_matches('-')), |agent| name == agent.program)
}

/// The machines that a search covers, with this one first.
fn looked(machines: &HashMap<u32, Machine>) -> String {
    let mut others: Vec<_> = machines.iter().collect();
    others.sort_by_key(|(slot, _)| **slot);
    let there = |(_, Machine { host, is_away, .. }): (_, &Machine)| {
        if *is_away { format!("{host} (as it was: there's no way to it now)") } else { host.clone() }
    };
    let mut all: Vec<_> = iter::once(this_machine()).chain(others.into_iter().map(there)).collect();
    let last = all.pop().unwrap_or_default();
    if all.is_empty() { last } else { format!("{} and {last}", all.join(", ")) }
}

fn last_part(folder: &str) -> String {
    folder.rsplit('/').next().unwrap_or_default().into()
}

/// The name of a pane, what else there is to say of it, and whether that is a host. The name is its own, or else the
/// program that runs. The rest is the title from the program, or the host of an ssh.
/// The name is that of its window, if it has one, unless it `is_part` of one with others: then it's what runs there.
fn describe(pane: &Pane, view: Option<&View>, is_part: bool) -> (String, String, bool) {
    let program = view.and_then(View::program);
    let name = if pane.name.is_empty() || is_part {
        program.map_or_else(|| name_asleep(pane), sofya_panes::readable)
    } else {
        pane.name.clone()
    };
    let place = view.map_or_else(|| host(pane.runs()), View::goes_to).map(ToOwned::to_owned);
    let is_host = place.is_some();
    let title = place.or_else(|| view.and_then(View::own_title).map(|title| plain(title).to_owned()));
    let title = title.filter(|title| !is_same(title, far::name(&pane.session)) && !is_same(title, &name));
    let is_host = is_host && title.is_some();
    (name, title.unwrap_or_default(), is_host)
}

/// What it runs when it wakes, or its folder, unless the name of the session says so already.
fn name_asleep(pane: &Pane) -> String {
    let program = pane.runs().first().and_then(|program| Path::new(program).file_name());
    let folder = Some(pane.label()).filter(|label| !is_same(label, far::name(&pane.session)));
    let program = program.map(|program| sofya_panes::readable(&program.to_string_lossy()));
    program.or(folder).unwrap_or_else(|| "shell".into())
}

/// A title without the signs at its start, since some programs change those many times a second.
fn plain(title: &str) -> &str {
    let text = |title: &'_ str| title.find(|one: char| one.is_alphanumeric() || "~/".contains(one));
    let title = title.split_at(text(title).unwrap_or(title.len())).1;
    // A single letter before a dash is such a sign too.
    match title.split_once(" - ") {
        Some((sign, rest)) if sign.chars().count() == 1 => rest.trim(),
        _ => title.trim(),
    }
}

/// Whether two names mean the same: a session can't have every character that a folder can.
fn is_same(one: &str, other: &str) -> bool {
    let letters = |name: &str| name.replace('.', "_").to_lowercase();
    letters(one) == letters(other)
}

#[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
fn whole(at: [f64; 2]) -> [i32; 2] {
    at.map(|at| at.floor() as i32)
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, fs, os::unix::fs::DirBuilderExt as _, sync::Arc};

    use winit::keyboard::KeyCode;

    use sofya_panes::{List, Splits};

    use super::*;
    use crate::saved::SavedTab;

    const NONE: ModifiersState = ModifiersState::empty();
    const PLACE: Place = Place { size: [3400, 2100], top: 60, scale: 2.0, foot: 66 };

    pub struct Stage {
        pub panel: Panel,
        pub panes: Vec<Pane>,
        pub splits: Splits,
        pub tabs: Vec<Tab>,
        pub list: Shells,
    }

    impl Stage {
        /// Sessions of three panes, all asleep, and a tab with the third pane.
        pub fn new(name: &str, sessions: u32) -> Self {
            let folder = env::temp_dir().join(format!("sofya-panel-{name}-{}", std::process::id()));
            fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).unwrap();
            let pane = |number: u32| Pane {
                number,
                session: format!("garden-{:02}", (number - 1) / 3),
                name: ["code", "term", "notes"][(number as usize - 1) % 3].into(),
                order: number,
                visited: if number > 3 { 0 } else { number.into() },
                ..Pane::default()
            };
            let panes: Vec<_> = (1..=sessions * 3).map(pane).collect();
            let tab = SavedTab { session: "garden-00".into(), pane: 3, ..SavedTab::default() };
            let tabs = vec![Tab::new(&tab, &Listed::from(panes.clone()).windows()).unwrap()];
            let list = List::at(&folder).unwrap().into();
            Self { panel: Panel::default(), panes, splits: Splits::default(), tabs, list }
        }

        pub fn listed(&self) -> Listed {
            Listed { panes: self.panes.clone(), splits: self.splits.clone() }
        }

        pub fn take(&mut self) {
            self.panel.take(self.listed(), &self.tabs, &self.list, |_, _| ());
        }

        pub fn open(&mut self, how: [bool; 2]) {
            self.panel.open(how, self.listed(), (&self.tabs, 3, &HashMap::new()), &self.list, |_, _| ());
            self.panel.fit(PLACE);
        }

        pub fn press(&mut self, key: &Key, typed: Option<&str>, modifiers: ModifiersState) -> Wish {
            self.panel.press_key(key, typed, modifiers, None, false)
        }

        pub fn write(&mut self, text: &str) {
            for letter in text.chars().map(String::from) {
                assert_eq!(self.press(&Key::Character(letter.as_str().into()), Some(&letter), NONE), Wish::Nothing);
            }
        }

        pub fn enter(&mut self) -> Wish {
            self.press(&Key::Named(NamedKey::Enter), Some("\r"), NONE)
        }
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(self.list.here().state()));
        }
    }

    #[test]
    fn a_menu_says_so_when_the_panel_does_nothing_with_it() {
        for (shortcut, what) in crate::listing::SHORTCUTS {
            let mut stage = Stage::new("menu", 2);
            stage.open([false, true]);
            stage.write("gar");
            let key = Key::Unidentified(winit::keyboard::NativeKey::Unidentified);
            let wish = stage.panel.press_key(&key, None, NONE, Some(shortcut), false);
            let selects = matches!(shortcut, Shortcut::SelectAll | Shortcut::Search);
            assert_eq!(takes(shortcut), selects || wish != Wish::Nothing, "{what}");
        }
    }

    #[test]
    fn letters_and_enter_right_after_it_opens_go_where_they_say() {
        let mut stage = Stage::new("typed", 12);
        stage.open([false, true]);
        assert_eq!(stage.enter(), Wish::Go { pane: 2, new_tab: false }, "back to the last one");
        stage.write("11 not");
        assert_eq!(stage.enter(), Wish::Go { pane: 36, new_tab: false });
        assert_eq!(
            stage.press(&Key::Named(NamedKey::Enter), Some("\r"), ModifiersState::SUPER),
            Wish::Go { pane: 36, new_tab: true }
        );
        stage.write("zzz");
        assert_eq!(stage.enter(), Wish::Nothing, "there's no such window, and it may only be a typo");
        assert_eq!(
            stage.press(&Key::Named(NamedKey::Enter), Some("\r"), ModifiersState::SUPER),
            Wish::BeginAs("11 notzzz".into())
        );
        assert_eq!(stage.press(&Key::Named(NamedKey::Escape), Some("\u{1b}"), NONE), Wish::Nothing, "it clears");
        stage.write("zzz");
        assert_eq!(stage.press(&Key::Character("u".into()), Some("\u{15}"), ModifiersState::CONTROL), Wish::Nothing);
        assert_eq!(stage.enter(), Wish::Go { pane: 2, new_tab: false });
        assert_eq!(stage.press(&Key::Named(NamedKey::Escape), Some("\u{1b}"), NONE), Wish::Leave);
        for letter in ["c", "g", "["] {
            let key = Key::Character(letter.into());
            assert_eq!(stage.press(&key, None, ModifiersState::CONTROL), Wish::Leave, "Control {letter}, as in fzf");
        }
    }

    #[test]
    fn enter_goes_to_the_row_that_is_lit_however_many_there_are() {
        let mut stage = Stage::new("lit", 12);
        stage.open([false, true]);
        stage.write("garden code");
        let down = Key::Named(NamedKey::ArrowDown);
        for (row, session) in (0..12).enumerate() {
            let (_, chosen) = stage.panel.open.as_ref().unwrap().rows.chosen().unwrap();
            assert!(chosen.item == Item::Window(session * 3 + 1), "row {row}: {chosen:?}");
            assert_eq!(stage.enter(), Wish::Go { pane: session * 3 + 1, new_tab: false });
            assert_eq!(stage.press(&down, None, NONE), Wish::Nothing);
        }
    }

    #[test]
    fn titles_that_never_stop_changing_are_taken_a_few_times_a_second() {
        let mut stage = Stage::new("titles", 2);
        let mut now = Instant::now();
        assert!(!stage.panel.is_time(now) && stage.panel.due().is_none(), "it's closed");
        stage.open([true, false]);
        now += BETWEEN / 2;
        assert!(!stage.panel.is_time(now));
        let due = stage.panel.due().unwrap();
        assert!(!stage.panel.is_time(now + Duration::from_millis(50)));
        assert_eq!(stage.panel.due(), Some(due), "and another one doesn't put it off");
        assert!(stage.panel.is_time(due));
        stage.panel.follow(&stage.tabs, 3, &HashMap::new());
        assert_eq!(stage.panel.due(), None, "nothing waits");
    }

    #[test]
    fn no_shortcut_reaches_the_window_behind_if_it_could_hurt_it() {
        let mut stage = Stage::new("shortcuts", 2);
        stage.open([false, true]);
        let mut press = |shortcut| {
            stage.panel.press_key(&Key::Character("x".into()), None, ModifiersState::SUPER, Some(shortcut), false)
        };
        for shortcut in [Shortcut::Clear, Shortcut::CloseAll, Shortcut::Copy] {
            assert_eq!(press(shortcut), Wish::Nothing, "{shortcut:?}");
        }
        assert_eq!(press(Shortcut::Close), Wish::Leave, "only the panel closes");
        assert_eq!(press(Shortcut::NextTab), Wish::Obey(Shortcut::NextTab));
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(stage.panel.press_key(&enter, None, NONE, None, true), Wish::Nothing, "held since before");
    }

    #[test]
    fn a_key_that_went_down_in_the_panel_never_reaches_a_shell() {
        use ElementState::{Pressed, Released};
        let [enter, letter] = [KeyCode::Enter, KeyCode::KeyL].map(PhysicalKey::Code);
        let mut held = vec![];
        let mut swallow = |typing, key, state, repeat| swallows(&mut held, typing, key, state, repeat);
        assert!(!swallow(true, letter, Released, false), "the program heard that it went down, before the panel");
        assert!(!swallow(true, enter, Pressed, false), "it's the panel's");
        assert!(!swallow(true, enter, Pressed, true));
        // The panel is closed now.
        assert!(swallow(false, enter, Pressed, true), "still down");
        assert!(swallow(false, enter, Released, false));
        assert!(!swallow(false, enter, Pressed, false), "a new one is the shell's");
        assert!(!swallow(false, enter, Pressed, true));
        assert!(!swallow(false, enter, Released, false));
        assert!(swallow(true, letter, Pressed, true), "and one held since before the panel doesn't write in it");
        assert!(!swallow(true, letter, Pressed, false));
        assert!(!swallow(false, letter, Pressed, false), "nobody said that it was up");
        assert!(!swallow(false, letter, Released, false), "but that was long ago");
    }

    #[test]
    fn the_key_that_opened_it_held_a_little_long_neither_closes_it_nor_writes() {
        use ElementState::{Pressed, Released};
        let mut panel = Panel::default();
        let key = PhysicalKey::Code(KeyCode::KeyP);
        panel.hold_key(key);
        assert!(swallows(&mut panel.held, true, key, Pressed, true));
        assert!(swallows(&mut panel.held, true, key, Released, false));
        assert!(!swallows(&mut panel.held, true, key, Pressed, false), "pressed again, it closes it");
        assert!(!swallows(&mut panel.held, true, key, Pressed, true), "a letter may be held");
    }

    #[test]
    fn a_pinned_one_takes_its_room_only_if_the_terminal_keeps_enough() {
        let mut stage = Stage::new("pinned", 2);
        stage.open([true, false]);
        assert_eq!((stage.panel.room(), stage.panel.floats(), stage.panel.is_typing()), (736, false, false));
        assert!(stage.panel.shows_pinned());
        let narrow = Place { size: [1450, 2100], ..PLACE };
        assert_eq!((stage.panel.fit(narrow), stage.panel.area()), (0, None), "there's no room for both");
        assert!(!stage.panel.shows_pinned(), "so its button brings it");
        stage.panel.begin_typing();
        assert!(stage.panel.floats() && stage.panel.area().is_some(), "but it's there when it's called");
        assert!(stage.panel.shows_pinned(), "and its button takes it away");
        stage.panel.leave();
        assert!(stage.panel.is_pinned() && stage.panel.area().is_none());
        assert_eq!(stage.panel.fit(PLACE), 736);
        stage.panel.pin(false);
        stage.panel.begin_typing();
        stage.panel.leave();
        assert!(!stage.panel.is_open());
        stage.open([false, true]);
        assert_eq!((stage.panel.room(), stage.panel.floats()), (0, true), "over the terminal, which keeps its size");
        assert!(!stage.panel.shows_pinned(), "one that isn't pinned leaves its button as it was");
    }

    #[test]
    fn one_beside_the_terminal_has_the_icon_that_hides_it_where_the_title_bar_has_none() {
        let mut stage = Stage::new("icon", 2);
        stage.open([true, false]);
        // The end of the search and the middle of its height, at twice the size.
        let on_icon = |panel: &Panel| {
            let [left, top, width, _] = panel.area().unwrap();
            [f64::from(left + width - 46), f64::from(top + 44)]
        };
        let at = on_icon(&stage.panel);
        assert!(!stage.panel.point(at) && stage.panel.find().is_none(), "the title bar has it");
        stage.panel.wear_pin(true);
        assert_eq!(stage.panel.find(), Some(Item::Pin));
        assert!(stage.panel.point(at), "it lights under the mouse");
        let (plain, soon) = (stage.panel.marks().len(), stage.panel.ticks().unwrap());
        assert!(!stage.panel.tick(soon.checked_sub(Duration::from_millis(1)).unwrap()));
        assert!(stage.panel.tick(soon), "a mouse that stays is told what a click does");
        assert!(stage.panel.marks().len() > plain + 10);
        stage.panel.open_menu();
        assert!(!stage.panel.is_typing(), "the right button has no menu for it");
        assert_eq!(stage.panel.click(false), Wish::Obey(Shortcut::Pin), "what the key of the panel does");
        assert_eq!(stage.panel.marks().len(), plain, "and a click takes its words away");
        assert!(!stage.panel.is_typing(), "the keyboard stays where it was");
        assert!(stage.panel.forget_mouse(), "and the light goes with the mouse");

        let narrow = Place { size: [1450, 2100], ..PLACE };
        stage.panel.fit(narrow);
        stage.panel.begin_typing();
        assert!(stage.panel.floats());
        let at = on_icon(&stage.panel);
        stage.panel.point(at);
        assert_eq!(stage.panel.find(), None, "one over the terminal has none");
        stage.panel.click(false);
        assert!(stage.panel.is_typing() && stage.panel.is_pinned(), "a click there is for the search");
    }

    #[test]
    fn a_pinned_one_keeps_its_border_when_the_keyboard_leaves_and_only_the_light_goes() {
        let mut stage = Stage::new("edge", 2);
        stage.open([true, true]);
        stage.panel.light(true);
        let colors = |panel: &mut Panel| {
            let marks = panel.marks();
            [marks[0].color, marks[marks.len() - 1].color] // the surface comes first, and the border last
        };
        let lit = colors(&mut stage.panel);
        assert_eq!(lit, [[0x23, 0x23, 0x25], [0x32, 0x32, 0x36]]);
        stage.panel.light(false);
        let rest = colors(&mut stage.panel);
        assert_eq!(rest, [[0x1a, 0x1a, 0x1c], [0x22, 0x22, 0x24]], "another app has the keyboard");
        stage.panel.light(true);
        assert_eq!(colors(&mut stage.panel), lit);
        stage.panel.leave();
        assert_eq!(colors(&mut stage.panel), rest, "the terminal has it");
    }

    #[test]
    fn a_pinned_one_is_as_high_as_the_window_whatever_is_in_it_and_one_that_floats_is_under_the_tabs() {
        let mut stage = Stage::new("high", 2);
        stage.open([true, false]);
        let [_, top, _, height] = stage.panel.area().unwrap();
        assert_eq!([top, top + height], [16, 2100 - 16]);
        stage.panel.pin(false);
        stage.panel.begin_typing();
        assert_eq!(stage.panel.area().unwrap()[1], 60 + 16);
    }

    #[test]
    fn a_click_goes_to_what_was_under_the_mouse_and_not_to_what_has_just_come() {
        let mut stage = Stage::new("mouse", 4);
        stage.open([false, true]);
        let [left, _, width, _] = stage.panel.area().unwrap();
        let top = stage.panel.open.as_ref().unwrap().frame.list[0];
        // The first line of the panes that sleep, below its heading.
        let at = [f64::from(left + width / 2 - 40), f64::from(top + 2 * (6 + 24 + 11))];
        assert!(stage.panel.point(at));
        let Wish::Go { pane, .. } = stage.panel.click(false) else { panic!("there's nothing there") };
        assert!(pane <= 3);
        stage.panes.retain(|pane| pane.number > 3);
        stage.panel.take(stage.panes.clone().into(), &[], &stage.list, |_, _| ());
        assert!(stage.panel.follow(&[], 0, &HashMap::new()));
        assert!(stage.panel.point(at), "a click says where it is, and it hasn't moved");
        assert_eq!(stage.panel.click(false), Wish::Nothing, "another one moved there");
        stage.panel.point([at[0] + 1.0, at[1]]);
        assert!(matches!(stage.panel.click(false), Wish::Go { pane: 4.., .. }));
    }

    #[test]
    fn what_sleeps_opens_beside_the_terminal_by_a_click_and_by_enter() {
        let mut stage = Stage::new("fold", 4);
        stage.open([true, true]);
        let count = |stage: &Stage| stage.panel.open.as_ref().unwrap().rows.count();
        let awake = count(&stage);
        let [left, _, _, _] = stage.panel.area().unwrap();
        let [top, bottom] = stage.panel.open.as_ref().unwrap().frame.fold;
        stage.panel.point([f64::from(left + 40), f64::from(i32::midpoint(top, bottom))]);
        assert_eq!(stage.panel.click(false), Wish::Keep, "it goes nowhere");
        assert_eq!((awake, count(&stage)), (0, 12), "nothing is awake in this test");
        assert_eq!(stage.press(&Key::Named(NamedKey::End), None, NONE), Wish::Nothing);
        assert_eq!(stage.enter(), Wish::Keep);
        assert_eq!(count(&stage), 0);
        assert_eq!(stage.enter(), Wish::Keep);
        assert_eq!(count(&stage), 12);
    }

    /// The panes behind that line are in no row, and any of them may come or go.
    #[test]
    fn the_line_of_those_that_sleep_says_how_many_there_are_by_now() {
        let mut stage = Stage::new("count", 4);
        stage.open([true, false]);
        let fold = |stage: &Stage| stage.panel.open.as_ref().unwrap().rows.fold().map(|fold| fold.windows);
        stage.panel.marks();
        assert_eq!((fold(&stage), stage.panel.is_stale()), (Some(12), false));
        for left in [11, 0] {
            stage.panes.truncate(left);
            stage.panel.take(stage.panes.clone().into(), &[], &stage.list, |_, _| ());
            assert!(stage.panel.follow(&[], 0, &HashMap::new()), "it says another number");
            assert_eq!((fold(&stage), stage.panel.is_stale()), (Some(left).filter(|left| *left > 0), true));
            stage.panel.marks();
        }
        let [top, bottom] = stage.panel.open.as_ref().unwrap().frame.fold;
        assert_eq!(top, bottom, "and it goes with the last of them");
    }

    #[test]
    fn a_time_changes_by_itself_once_a_minute_and_only_where_it_shows() {
        let mut stage = Stage::new("ticks", 1);
        stage.open([true, false]);
        stage.panel.marks();
        assert!(!stage.panel.is_stale() && stage.panel.ticks().is_none(), "no window has one");
        let since = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
        let told = |pane| (pane, Told { since: Some(since - 59_000), ..Told::default() });
        stage.panel.toggle_fold();
        stage.panel.follow(&stage.tabs, 3, &(1..=3).map(told).collect());
        stage.panel.marks();
        let left = stage.panel.ticks().unwrap().saturating_duration_since(Instant::now());
        assert!(left <= Duration::from_secs(1) && !stage.panel.is_stale(), "{left:?}");
        stage.panel.open.as_mut().unwrap().ticks = Some(Instant::now());
        assert!(stage.panel.is_stale());
        assert!(stage.panel.tick(Instant::now()));
        assert!(stage.panel.is_stale() && stage.panel.ticks().is_none(), "nothing more to wait for until it's painted");
        assert!(!stage.panel.tick(Instant::now()), "or whoever waits would ask again at once, and again");
        stage.panel.marks();
        assert!(!stage.panel.is_stale() && stage.panel.ticks().is_some(), "until the next one");
        stage.panel.fit(Place { size: [1000, 2100], ..PLACE });
        assert!(stage.panel.area().is_none() && stage.panel.ticks().is_none(), "there's no room for it");
    }

    #[test]
    fn a_wheel_that_turns_slowly_moves_the_list_in_the_end() {
        let mut stage = Stage::new("wheel", 80);
        stage.open([false, true]);
        let mut scroll = |down| {
            stage.panel.scroll(down);
            stage.panel.open.as_ref().unwrap().scroll
        };
        assert_eq!([0.5, 0.25, 0.25, 9.5, -0.5, -1.0].map(&mut scroll), [0, 0, 1, 10, 10, 9]);
        assert_eq!(scroll(-99.0), 0);
        let last = scroll(1e6);
        assert_eq!((last > 100, scroll(1.0)), (true, last), "it has an end");
    }

    /// The painter finds a letter by the address of its picture, and never forgets one.
    #[test]
    fn opening_it_again_brings_no_new_pictures() {
        let mut stage = Stage::new("again", 6);
        let mut seen = HashSet::new();
        let mut count = vec![];
        for _ in 0..50 {
            stage.open([false, true]);
            stage.write("gar");
            let images = stage.panel.marks().iter().filter_map(|mark| mark.image.as_ref());
            seen.extend(images.map(|part| Arc::as_ptr(&part.image)));
            stage.panel.close();
            assert_eq!(stage.panel.marks().len(), 0);
            count.push(seen.len());
        }
        assert!(count[0] > 10);
        assert_eq!(count[0], count[49]);
    }

    #[test]
    fn names_say_what_runs_there_and_titles_only_what_is_new() {
        let pane = |name: &str, command: &[&str]| Pane {
            session: "my_site".into(),
            name: name.into(),
            folder: Some("/x/my.site".into()),
            command: command.iter().map(Into::into).collect(),
            rerun: true,
            ..Pane::default()
        };
        let name = |pane: &Pane| describe(pane, None, false).0;
        assert_eq!(name(&pane("code", &["/bin/vim"])), "code");
        assert_eq!(name(&pane("", &["/bin/vim", "notes"])), "vim");
        let asleep = describe(&pane("code", &["/usr/bin/ssh", "me@anvil"]), None, false);
        assert_eq!(asleep, ("code".into(), "anvil".into(), true), "where it goes when it wakes");
        assert_eq!(name(&pane("", &[])), "shell", "the folder is what the session says");
        assert_eq!(name(&Pane { folder: Some("/x/attic".into()), ..pane("", &[]) }), "attic");
        assert_eq!(plain("✳ Fix the door"), "Fix the door");
        assert_eq!(plain("π - my.site"), "my.site");
        assert_eq!(plain("~/garden"), "~/garden");
        assert_eq!(plain("⠋ "), "");
        assert_eq!(plain("a - b"), "b");
        assert_eq!(plain("vim - notes"), "vim - notes");
        assert!(is_same("my.site", "my_site") && !is_same("my.site", "site"));
    }

    #[test]
    #[ignore = "it measures, and wants a release build"]
    fn a_hundred_windows_open_and_answer_within_a_frame() {
        let mut stage = Stage::new("hundred", 40);
        let mut time = |what: &str, run: &mut dyn FnMut(&mut Stage)| {
            let start = Instant::now();
            run(&mut stage);
            stage.panel.marks();
            let took = start.elapsed();
            println!("{what}: {took:?}");
            took.as_millis()
        };
        time("the first time, with every letter to draw", &mut |stage| stage.open([false, true]));
        let mut slowest = 0;
        for _ in 0..5 {
            slowest = slowest.max(time("open", &mut |stage| stage.open([false, true])));
            slowest = slowest.max(time("one letter", &mut |stage| stage.write("g")));
            slowest = slowest.max(time("one more", &mut |stage| stage.write("n")));
        }
        // Pango takes longer the second time, until it knows all the letters in all their places.
        let most = if cfg!(target_os = "macos") { 16 } else { 50 };
        assert!(slowest < most, "{slowest} ms");
    }
}
