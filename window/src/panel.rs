//! The panel at the right: every window, the awake ones by last use, and a search that goes to any of them. What's here
//! is what it's doing, and its keys and its mouse. What it lists is in `rows.rs`, how it looks in `look.rs`, and
//! nothing here waits for a server or for a disk.
//!
//! While it's closed there's nothing of it but its letters, in case it opens again.

mod ago;
mod find;
mod folders;
mod look;
#[cfg(test)]
mod order;
mod rows;

use std::{
    collections::HashMap,
    env, iter,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub use folders::Found;
use look::{Field, Frame, Look, Plan, Shown};
pub use look::{NEEDS, halfway, needs};
use rows::{Entry, Item, Program, Rows, Session, Step};
use sofya_panes::{Pane, SHELLS, index, is_plain, sessions};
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
    quit::host,
    search::{Search, Wanted},
    sessions::host as this_machine,
    shells::Shells,
    tab::Tab,
    view::View,
};

/// What the terminal has to keep beside a pinned one, in logical pixels: some forty columns. With less than that
/// the panel goes over it, and only while it has the keyboard.
const LEAST_BESIDE: f32 = 360.0;
/// In rows.
const PAGE: isize = 10;
/// From one time that it takes what programs changed to the next.
const BETWEEN: Duration = Duration::from_millis(250);

/// Where the window lets the panel be.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// Of the window, in pixels.
    pub size: [u32; 2],
    /// Where its tabs end.
    pub top: i16,
    pub scale: f32,
    /// How high its foot is beside the terminal, in pixels.
    pub foot: i32,
}

/// What its user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Nothing,
    /// To give the keyboard back, and to close if it isn't pinned.
    Leave,
    /// To go to this pane, in a new tab or in the one that shows.
    Go {
        pane: u32,
        new_tab: bool,
    },
    /// To begin a session in this folder.
    Begin {
        folder: PathBuf,
        new_tab: bool,
    },
    /// To begin one by this name, where the user is, in the tab that shows.
    BeginAs(String),
    /// To have it like this the next time: those that sleep are listed, or not any more.
    Keep,
    /// Something that the window does.
    Obey(Shortcut),
}

#[derive(Default)]
pub struct Panel {
    open: Option<Open>,
    look: Option<Look>,
    /// The window has the keyboard, and so whoever types here does.
    lit: bool,
    folders: folders::Folders,
    /// Beside the terminal it lists those that sleep, the next time that it opens too.
    unfolded: bool,
    /// The keys that went down here and are still down. Whoever has the keyboard next hears nothing of them.
    held: Vec<Held>,
    place: Place,
    /// Where the mouse was last over it, in pixels from the corner of the window.
    mouse: [f64; 2],
    /// The part of a pixel that the wheel moved the list so far.
    wheel: f32,
}

/// A pane that is awake and has no tab in this window, and whether there's a way to hear from it.
struct Other {
    view: View,
    /// Its server is of another version, or in some trouble. All that's known is that it's there.
    is_mute: bool,
}

/// Another one whose windows are in the list.
#[derive(Default)]
struct Machine {
    host: String,
    /// Of its user there, if it tells.
    home: Option<PathBuf>,
    /// There's no way to it now.
    is_away: bool,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Open {
    pinned: bool,
    typing: bool,
    field: Search,
    /// What an input method has yet to finish.
    composing: String,
    rows: Rows,
    /// The list, as it was last read.
    panes: Vec<Pane>,
    others: Vec<Other>,
    /// By the number of each other machine that has a window here: what it's called, and whether there's no way to it now.
    machines: HashMap<u32, Machine>,
    hover: Option<Item>,
    /// Its user has the mouse over it.
    pointed: bool,
    /// What's under the mouse became something else since it moved, so a click takes none.
    unsure: bool,
    scroll: i32,
    /// When it last took how the windows are, and when it's to do it again.
    followed: Option<Instant>,
    due: Option<Instant>,
    /// The cursor moved, so the list goes where it is. Otherwise it stays where the wheel left it.
    follows: bool,
    plan: Plan,
    frame: Frame,
    /// What to paint, until something changes.
    drawn: Option<Vec<Mark>>,
    /// When something in that says another time.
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

    /// It has the keyboard.
    pub fn is_typing(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.typing)
    }

    /// It stays when its user goes somewhere else.
    pub fn is_pinned(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.pinned)
    }

    /// Opens it, with the keyboard if it's `typing`. `tell` hears of the folders, from other threads.
    pub fn open(
        &mut self,
        [pinned, typing]: [bool; 2],
        panes: Vec<Pane>,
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
            panes: vec![],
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
        self.take(panes, tabs, list, hear);
        self.follow(tabs, here, told);
        self.sort();
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// See `View::shortage`.
    pub fn shortage(&self) -> Option<&str> {
        self.open.iter().flat_map(|open| &open.others).find_map(|other| other.view.shortage())
    }

    pub fn pin(&mut self, pinned: bool) {
        if let Some(open) = &mut self.open {
            open.pinned = pinned;
        }
        self.settle();
    }

    /// Takes the keyboard. Its rows may have another order from then on.
    pub fn begin_typing(&mut self) {
        if let Some(open) = &mut self.open {
            open.typing = true;
        }
        self.sort();
    }

    /// Gives the keyboard back. What isn't pinned closes.
    pub fn leave(&mut self) {
        let Some(open) = &mut self.open else { return };
        if !open.pinned {
            return self.close();
        }
        open.typing = false;
        open.field = Search::default();
        open.composing.clear();
        open.rows.look_for("");
        self.settle();
        self.catch_up();
    }

    /// Puts all in order again, if its user has nothing in it. Returns whether something moved.
    fn catch_up(&mut self) -> bool {
        let is_free = self.open.as_ref().is_some_and(Open::is_free);
        is_free && self.change(Rows::order)
    }

    fn sort(&mut self) {
        if let Some(open) = &mut self.open {
            open.rows.sort();
            (open.scroll, open.follows) = (0, true);
            (open.hover, open.unsure) = (None, false);
        }
        self.settle();
    }

    /// Looks for the folders where a session could begin. What was found before shows meanwhile.
    pub fn read_folders(&mut self, tell: impl Fn(Found) + Clone + Send + 'static) {
        if let Some(open) = &self.open {
            let home = env::home_dir();
            self.folders.read(&folders_of(&open.panes), home.as_deref(), tell);
        }
    }

    pub fn take_folders(&mut self, found: Found) {
        self.folders.take(found);
        self.change(|_| {});
    }

    /// Takes the list as it is now, and links to those awake that have no tab here: nothing else tells how they
    /// are.
    pub fn take(
        &mut self,
        panes: Vec<Pane>,
        tabs: &[Tab],
        list: &Shells,
        hear: impl Fn(u64, News) + Clone + Send + 'static,
    ) {
        let Some(open) = &mut self.open else { return };
        let panes: Vec<_> = panes.into_iter().filter(|pane| !pane.covered).collect();
        let mut before = std::mem::take(&mut open.others);
        for pane in &panes {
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
        for pane in &panes {
            if let Some(machine) = far::machine_of(pane.number) {
                let known = |far::Known { host, home, trouble, .. }| Machine { host, home, is_away: trouble.is_some() };
                let found = || list.known(pane.number).map_or_default(known);
                open.machines.entry(machine).or_insert_with(found);
            }
        }
        open.panes = panes;
    }

    /// Whether to take what a program changed, such as a title: some change it many times a second, and each time
    /// the window is painted again. Before its time, `due` says when that is.
    pub fn is_time(&mut self, now: Instant) -> bool {
        let Some(open) = &mut self.open else { return false };
        open.due = open.followed.map(|last| last + BETWEEN).filter(|due| *due > now);
        open.due.is_none()
    }

    pub fn due(&self) -> Option<Instant> {
        self.open.as_ref()?.due
    }

    /// When a time that it shows is another.
    pub fn ticks(&self) -> Option<Instant> {
        self.area()?;
        self.open.as_ref()?.ticks
    }

    /// Whether a time that it shows is another by now, and it's to be painted again. It's true once for each: what's painted
    /// says when the next one is, and a window that the system doesn't show would be asked for it for ever.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.open.as_mut().is_some_and(|open| {
            let is_time = open.ticks.take_if(|ticks| *ticks <= now).is_some();
            open.drawn = open.drawn.take().filter(|_| !is_time);
            is_time
        })
    }

    /// Takes how the windows are by now. Returns whether anything of it shows.
    pub fn follow(&mut self, tabs: &[Tab], here: u32, told: &HashMap<u32, Told>) -> bool {
        let Some(open) = &mut self.open else { return false };
        (open.followed, open.due) = (Some(Instant::now()), None);
        let of_tabs = tabs.iter().flat_map(|tab| &tab.views).map(|view| (view, view.is_awake()));
        let views: Vec<_> = of_tabs.chain(open.others.iter().map(|other| (&other.view, true))).collect();
        let find = |pane: &Pane| views.iter().find(|(view, _)| view.pane.number == pane.number);
        let machine = |pane: &Pane| far::machine_of(pane.number).and_then(|machine| open.machines.get(&machine));
        let entry = |pane: &Pane, is_plain: bool| {
            let found = find(pane);
            let (name, title, host) = describe(pane, found.map(|(view, _)| *view));
            let home = machine(pane).map_or_else(env::home_dir, |machine| machine.home.clone());
            let readable = |folder: &Path| from_home(folder, home.as_deref());
            let folder = || pane.folder.as_deref().map_or_default(readable);
            let path = found.and_then(|(view, _)| view.folder()).or_else(|| pane.folder.clone());
            let path = path.map_or_default(|folder| readable(&folder));
            let is_claude = found.is_some_and(|(view, _)| view.runs_claude());
            // Its session is called `ssh garden` here, and its user is there: the folder is only where they left from.
            let is_all_said = is_plain && host;
            let title = if is_all_said { String::new() } else { title };
            let path = if is_all_said { String::new() } else { path };
            let Told { sign, words, since } = told.get(&pane.number).cloned().unwrap_or_default();
            Entry {
                pane: pane.number,
                number: if is_plain { 0 } else { index(&open.panes, pane) },
                tells: !is_plain && !is_shown_by_its_picture(&name, is_claude),
                name: if is_all_said {
                    String::new()
                } else if is_plain {
                    folder()
                } else {
                    name
                },
                title,
                host: host && !is_all_said,
                folder: last_part(&path),
                path,
                runs: if is_claude { Program::Claude } else { Program::Any },
                awake: found.is_some_and(|(_, awake)| *awake),
                away: machine(pane).is_some_and(|machine| machine.is_away),
                rang: found.is_some_and(|(view, _)| view.rang),
                printed: found.is_some_and(|(view, _)| view.printed),
                sign,
                words,
                since,
                here: pane.number == here,
                visited: pane.visited,
            }
        };
        let machines = in_order(&open.machines, tabs);
        let session = |key: &str| {
            let is_plain = is_plain(&open.panes, key);
            let panes = || sofya_panes::session(&open.panes, key);
            let what_runs = |pane: &Pane| {
                find(pane).map_or_else(|| View::new(pane.clone()).what_runs(), |(view, _)| view.what_runs())
            };
            let name = panes().next().filter(|_| is_plain).map_or_else(|| far::name(key).into(), what_runs);
            // Its machine is a part of what it's called: another may have one of the same name.
            let host = panes().next().and_then(machine).map(|machine| machine.host.clone());
            let slot = panes().next().and_then(|pane| far::machine_of(pane.number));
            Session {
                key: key.into(),
                name: host.as_ref().map_or_else(|| name.clone(), |host| format!("{name} · {host}")),
                host,
                place: machines.iter().position(|machine| *machine == slot).unwrap_or_default(),
                tab: tabs.iter().position(|tab| tab.session == key).unwrap_or(usize::MAX),
                entries: panes().map(|pane| entry(pane, is_plain)).collect(),
            }
        };
        let now = sessions(&open.panes).into_iter().map(session).collect();
        let is_free = open.is_free();
        self.change(|rows| {
            rows.follow(now);
            if is_free {
                rows.order();
            }
        })
    }

    /// Changes what's listed. The mouse may be over something else then.
    fn change(&mut self, change: impl FnOnce(&mut Rows)) -> bool {
        let under = self.find();
        let Some(open) = &mut self.open else { return false };
        let (before, slept) = (open.rows.groups().to_vec(), open.rows.fold());
        change(&mut open.rows);
        open.rows.set_folders(self.folders.without(&folders_of(&open.panes)));
        let (after, sleep) = (open.rows.groups(), open.rows.fold());
        if after == before && sleep == slept {
            return false;
        }
        self.settle();
        if self.find() != under
            && let Some(open) = &mut self.open
        {
            (open.hover, open.unsure) = (None, true);
        }
        true
    }

    /// What came through a link of its own. Gives it back if it's of no such link.
    pub fn hear(&mut self, link: u64, news: News) -> Option<News> {
        let others = self.open.iter_mut().flat_map(|open| &mut open.others);
        let Some(Other { view, .. }) = others.into_iter().find(|other| other.view.id == link) else {
            return Some(news);
        };
        match news {
            News::Status(status) => {
                view.rang = false; // it says so again, until somebody has been there
                view.note(*status);
            }
            News::Alternate(alternate) => view.alternate = Some(alternate),
            News::Bell => view.rang = true,
            News::Over(_) => view.end(None),
            // It has the mouse of nobody, and its notices are for those who have a tab.
            _ => {}
        }
        if let Some(open) = &mut self.open {
            open.others.retain(|other| other.is_mute || other.view.is_awake());
        }
        None
    }

    /// Fits it in the window, now that this or the panel changed. Returns how much of the width it takes from the
    /// terminal, in pixels.
    pub fn fit(&mut self, place: Place) -> u32 {
        if place != self.place {
            self.place = place;
            self.settle();
        }
        self.room()
    }

    pub fn room(&self) -> u32 {
        if !self.is_beside() {
            return 0;
        }
        let far = (look::BESIDE + look::MARGIN) * self.place.scale;
        crate::row::whole(far).unsigned_abs().into()
    }

    /// It has a place of its own, and not over the terminal.
    fn is_beside(&self) -> bool {
        let least = (2.0f32.mul_add(look::MARGIN, look::BESIDE) + LEAST_BESIDE) * self.place.scale;
        self.is_pinned() && self.place.size[0] >= u32::from(crate::row::whole(least).unsigned_abs())
    }

    /// Where it is, if it shows: its corner and its size, in pixels.
    pub fn area(&self) -> Option<[i32; 4]> {
        self.open.as_ref().filter(|open| open.typing || self.is_beside()).map(|open| open.frame.area)
    }

    /// Over the terminal, until its user is done with it.
    pub fn floats(&self) -> bool {
        self.is_typing() && !self.is_beside()
    }

    /// Where whoever types is, in pixels.
    pub fn caret(&self) -> Option<[i32; 4]> {
        let (open, look) = (self.open.as_ref().filter(|open| open.typing)?, self.look.as_ref()?);
        Some(open.frame.typing(&open.field(), look))
    }

    /// Whether the window has the keyboard. Without it nothing in it is lit.
    pub fn light(&mut self, lit: bool) {
        if lit != self.lit {
            self.lit = lit;
            self.dress();
        }
    }

    /// Finds where everything goes.
    fn settle(&mut self) {
        let is_beside = self.is_beside();
        let Some(open) = &mut self.open else { return };
        let Place { size, top, scale, foot } = self.place;
        if scale <= 0.0 {
            return; // no window yet
        }
        let look = self.look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        let look = self.look.insert(look.unwrap_or_else(|| Look::new(scale)));
        let size = size.map(|side| i32::try_from(side).unwrap_or(i32::MAX));
        // Beside the terminal it's as high as the window, with the tabs over the terminal alone.
        let (top, foot) = if is_beside { (0, Some(foot)) } else { (top.into(), None) };
        open.rows.set_beside(is_beside);
        let folds = open.rows.fold().is_some();
        // As wide as it is, whatever is in it.
        let width = Frame::new(size, top, 0, foot, folds, look).area[2];
        open.plan = Plan::new(&open.rows, width, look);
        open.frame = Frame::new(size, top, open.plan.height, foot, folds, look);
        let view = open.frame.view();
        let follows = std::mem::take(&mut open.follows) && open.typing;
        if let Some(cursor) = open.rows.cursor().filter(|_| follows) {
            open.scroll = open.plan.follow(&open.rows, cursor, open.scroll, view, look);
        }
        open.scroll = open.plan.limit(open.scroll, view, look);
        open.drawn = None;
    }

    /// What to paint over all the rest.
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
            let next = open.rows.times().map(|since| ago::changes_in(since, now)).min().filter(|_| is_beside);
            open.ticks = next.map(|next| Instant::now() + next);
            let shown = Shown {
                rows: &open.rows,
                field: &open.field(),
                hover: open.hover.as_ref(),
                is_lit: open.typing && self.lit,
                is_pinned: open.pinned,
                scroll: open.scroll,
                place,
                looked: &looked,
                now,
            };
            open.drawn = Some(look::marks(&shown, &open.plan, &open.frame, look));
        }
        open.drawn.as_deref().unwrap_or_default()
    }

    /// Whether this key is none of anybody's business but the panel's: the end of one that went down here, or one
    /// that is still down since then.
    pub fn swallows(&mut self, event: &KeyEvent) -> bool {
        let typing = self.is_typing();
        swallows(&mut self.held, typing, event.physical_key, event.state, event.repeat)
    }

    /// This one opened it, or closed it.
    pub fn hold(&mut self, key: PhysicalKey) {
        self.held.retain(|held| held.key != key);
        self.held.push(Held { key, types: false });
    }

    pub fn press(&mut self, event: &KeyEvent, modifiers: ModifiersState, shortcut: Option<Shortcut>) -> Wish {
        let key = event.key_without_modifiers();
        self.press_key(&key, event.text.as_deref(), modifiers, shortcut, event.repeat)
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
        let (command, control) = (modifiers.super_key(), modifiers.control_key());
        let is_plain = (modifiers & !ModifiersState::SHIFT).is_empty();
        let step = match key.as_ref() {
            Key::Named(NamedKey::Escape) if is_plain && open.rows.is_lost() => {
                return self.edit(&Key::Named(NamedKey::Backspace), None, ModifiersState::SUPER);
            }
            Key::Named(NamedKey::Escape) => return Wish::Leave,
            Key::Named(NamedKey::Enter) if control || modifiers.alt_key() || repeat => return Wish::Nothing,
            // Enter alone would begin one for each typo.
            Key::Named(NamedKey::Enter) if open.rows.is_lost() && command => {
                return Wish::BeginAs(open.rows.query().into());
            }
            Key::Named(NamedKey::Enter) if open.rows.cursor() == Some(&Item::Fold) => return self.toggle_fold(),
            Key::Named(NamedKey::Enter) => return go(open.rows.cursor(), command),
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
            _ => {
                return match shortcut {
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

    /// Shows those that sleep, or puts them away, until its user does it again.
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

    /// Pasted, dropped, or from an input method.
    pub fn insert(&mut self, text: &str) {
        if let Some(open) = &mut self.open {
            open.field.insert(text);
            open.look();
        }
        self.settle();
    }

    pub fn compose(&mut self, text: &str) {
        if let Some(open) = &mut self.open {
            text.clone_into(&mut open.composing);
            open.drawn = None;
        }
    }

    /// The mouse is here now, in pixels. Returns whether something looks different.
    pub fn point(&mut self, at: [f64; 2]) -> bool {
        let is_still = whole(at) == whole(self.mouse); // on a Mac winit says where it is with each click too
        self.mouse = at;
        let found = self.find();
        let Some(open) = &mut self.open else { return false };
        (open.unsure, open.pointed) = (open.unsure && is_still, true);
        let changes = found != open.hover;
        if changes {
            open.hover = found;
            open.drawn = None;
        }
        changes
    }

    /// It's somewhere else, or its user is.
    pub fn forget_mouse(&mut self) -> bool {
        let Some(open) = &mut self.open else { return false };
        let forgot = open.hover.take().is_some();
        open.drawn = open.drawn.take().filter(|_| !forgot);
        let was_pointed = std::mem::take(&mut open.pointed);
        was_pointed && self.catch_up() || forgot
    }

    /// A click is what Enter would be there. One on the search gives it the keyboard.
    pub fn click(&mut self, new_tab: bool) -> Wish {
        let found = self.find();
        let Some(open) = &mut self.open else { return Wish::Nothing };
        if std::mem::take(&mut open.unsure) {
            return Wish::Nothing; // it was aimed at what was there before
        }
        if let Some(item) = found {
            match item {
                Item::Fold => return self.toggle_fold(),
                Item::New => return Wish::BeginAs(open.rows.query().into()),
                Item::Window(_) | Item::Folder(_) => {}
            }
            open.rows.point_to(item);
            self.settle();
            return self.open.as_ref().map_or(Wish::Nothing, |open| go(open.rows.cursor(), new_tab));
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

    /// What's under the mouse.
    fn find(&self) -> Option<Item> {
        let open = self.open.as_ref()?;
        let [x, y] = whole(self.mouse);
        let [left, _, width, _] = open.frame.area;
        if (open.frame.fold[0]..open.frame.fold[1]).contains(&y) {
            return (left..left + width).contains(&x).then_some(Item::Fold);
        }
        let shows = (open.frame.list[0]..open.frame.list[1]).contains(&y);
        let look = self.look.as_ref().filter(|_| shows)?;
        let y = open.plan.under(y - open.frame.list[0], open.scroll, open.frame.view(), look);
        open.plan.find(&open.rows, [x - left, y])
    }

    /// The wheel moved the list this far down, in pixels.
    pub fn scroll(&mut self, down: f32) {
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

    /// Takes the colors that the settings have by now.
    pub fn dress(&mut self) {
        if let Some(open) = &mut self.open {
            open.drawn = None;
        }
    }

    /// Whether it has to be painted again.
    pub fn is_stale(&self) -> bool {
        let is_late = |open: &Open| open.ticks.is_some_and(|ticks| ticks <= Instant::now());
        self.open.as_ref().is_some_and(|open| open.drawn.is_none() || is_late(open))
    }
}

/// This machine, which has no number, then the others by where their first tab is, and then those with no tab, by name.
fn in_order(machines: &HashMap<u32, Machine>, tabs: &[Tab]) -> Vec<Option<u32>> {
    let first_tab = |slot: u32| tabs.iter().position(|tab| far::machine_of_session(&tab.session) == Some(slot));
    let mut others: Vec<_> = machines.iter().map(|(slot, machine)| (*slot, &machine.host)).collect();
    others.sort_by_key(|(slot, host)| (first_tab(*slot).unwrap_or(usize::MAX), *host, *slot));
    iter::once(None).chain(others.into_iter().map(|(slot, _)| Some(slot))).collect()
}

impl Open {
    /// Its user has neither the keyboard nor the mouse in it, so what's in it may move.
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

    /// Finds what's in the field by now.
    fn look(&mut self) {
        self.rows.look_for(self.field.text());
        (self.scroll, self.follows) = (0, true);
        (self.hover, self.unsure) = (None, false);
    }
}

/// A key that is down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    key: PhysicalKey,
    /// It went down in the panel, and goes on there while it's held. The one that opened it doesn't, or it would
    /// close it again, or write in it.
    types: bool,
}

/// `held` has the keys that went down in the panel, or opened it. Each of them is the panel's until it's up, wherever the
/// keyboard is by then: the Enter that went to a window, held a little long, isn't for its shell.
fn swallows(held: &mut Vec<Held>, typing: bool, key: PhysicalKey, state: ElementState, repeat: bool) -> bool {
    let at = held.iter().position(|one| one.key == key);
    match (state, at) {
        (ElementState::Released, Some(at)) => {
            held.swap_remove(at);
            true
        }
        // One from before the panel has whoever heard that it's down.
        (ElementState::Released, None) => false,
        (ElementState::Pressed, Some(at)) if repeat => !(typing && held[at].types),
        (ElementState::Pressed, None) if repeat => typing,
        (ElementState::Pressed, at) => {
            // Nobody said that it was up, as when another app had the keyboard meanwhile.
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

fn go(item: Option<&Item>, new_tab: bool) -> Wish {
    match item {
        Some(Item::Window(pane)) => Wish::Go { pane: *pane, new_tab },
        Some(Item::Folder(folder)) => Wish::Begin { folder: folder.clone(), new_tab },
        Some(Item::Fold | Item::New) | None => Wish::Nothing,
    }
}

/// What the window does as well with the panel open. The others are for the terminal, and one that ends a shell or
/// empties its screen would do it to a window that nobody is looking at.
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
            | Shortcut::Reload
            | Shortcut::FullScreen
            | Shortcut::Bar
            | Shortcut::Row
            | Shortcut::Emoji
            | Shortcut::Minimize
            | Shortcut::Open
            | Shortcut::OpenTab
            | Shortcut::Reopen
            | Shortcut::Tab(_)
            | Shortcut::NextTab
            | Shortcut::PreviousTab
    )
}

/// It shows another tab, so its user is done with the panel.
pub const fn goes_elsewhere(shortcut: Shortcut) -> bool {
    matches!(
        shortcut,
        Shortcut::Open
            | Shortcut::OpenTab
            | Shortcut::Reopen
            | Shortcut::Tab(_)
            | Shortcut::NextTab
            | Shortcut::PreviousTab
            | Shortcut::NextCall
    )
}

/// Those of this machine, where a session could begin.
fn folders_of(panes: &[Pane]) -> Vec<&Path> {
    panes
        .iter()
        .filter(|pane| far::machine_of(pane.number).is_none())
        .filter_map(|pane| pane.folder.as_deref())
        .collect()
}

/// A folder of here as a prompt has it.
fn readable(folder: &Path) -> String {
    from_home(folder, env::home_dir().as_deref())
}

/// The same, for whoever has this home.
fn from_home(folder: &Path, home: Option<&Path>) -> String {
    let within = home.and_then(|home| folder.strip_prefix(home).ok().map(|rest| Path::new("~").join(rest)));
    sofya_panes::readable(&within.as_deref().unwrap_or(folder).to_string_lossy())
}

/// `>_` is any shell, and Claude has a picture of its own. Any other program is known by its name.
fn is_shown_by_its_picture(name: &str, is_claude: bool) -> bool {
    if is_claude { name == "claude" } else { SHELLS.contains(&name.trim_start_matches('-')) }
}

/// The machines that a search goes through, this one first.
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

/// Of a folder as a prompt has it: the rest of the path is what most of them share.
fn last_part(folder: &str) -> String {
    folder.rsplit('/').next().unwrap_or_default().into()
}

/// The name of a window, and what else there is to say of it. The name is its own, or else what runs there, and
/// the rest is the title that the program gives, or the host where an ssh goes.
fn describe(pane: &Pane, view: Option<&View>) -> (String, String, bool) {
    let program = view.and_then(View::program);
    let name = if pane.name.is_empty() {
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

/// What it runs when it wakes, or where its shell was, unless the session says so already.
fn name_asleep(pane: &Pane) -> String {
    let program = pane.runs().first().and_then(|program| Path::new(program).file_name());
    let folder = Some(pane.label()).filter(|label| !is_same(label, far::name(&pane.session)));
    let program = program.map(|program| sofya_panes::readable(&program.to_string_lossy()));
    program.or(folder).unwrap_or_else(|| "shell".into())
}

/// A title without the signs that it starts with, of which some programs change one many times a second.
fn plain(title: &str) -> &str {
    let text = |title: &'_ str| title.find(|one: char| one.is_alphanumeric() || "~/".contains(one));
    let title = title.split_at(text(title).unwrap_or(title.len())).1;
    // A letter may be a sign too, with a dash after it.
    match title.split_once(" - ") {
        Some((sign, rest)) if sign.chars().count() == 1 => rest.trim(),
        _ => title.trim(),
    }
}

/// Whether two names say the same: a session's can't have every character that a folder's has.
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

    use sofya_panes::List;

    use super::*;
    use crate::saved::SavedTab;

    const NONE: ModifiersState = ModifiersState::empty();
    const PLACE: Place = Place { size: [3400, 2100], top: 60, scale: 2.0, foot: 66 };

    pub struct Stage {
        pub panel: Panel,
        pub panes: Vec<Pane>,
        pub tabs: Vec<Tab>,
        pub list: Shells,
    }

    impl Stage {
        /// Sessions of three windows, all asleep, and a tab in the third window.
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
            let tabs = vec![Tab::new(&tab, &panes).unwrap()];
            Self { panel: Panel::default(), panes, tabs, list: List::at(&folder).unwrap().into() }
        }

        pub fn open(&mut self, how: [bool; 2]) {
            self.panel.open(how, self.panes.clone(), (&self.tabs, 3, &HashMap::new()), &self.list, |_, _| ());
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
        for shortcut in [Shortcut::End, Shortcut::Clear, Shortcut::CloseAll, Shortcut::Copy] {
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
        // The panel is closed by now.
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
        panel.hold(key);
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
        let narrow = Place { size: [1450, 2100], ..PLACE };
        assert_eq!((stage.panel.fit(narrow), stage.panel.area()), (0, None), "there's no room for both");
        stage.panel.begin_typing();
        assert!(stage.panel.floats() && stage.panel.area().is_some(), "but it's there when it's called");
        stage.panel.leave();
        assert!(stage.panel.is_pinned() && stage.panel.area().is_none());
        assert_eq!(stage.panel.fit(PLACE), 736);
        stage.panel.pin(false);
        stage.panel.begin_typing();
        stage.panel.leave();
        assert!(!stage.panel.is_open());
        stage.open([false, true]);
        assert_eq!((stage.panel.room(), stage.panel.floats()), (0, true), "over the terminal, which keeps its size");
    }

    #[test]
    fn a_pinned_one_keeps_its_border_when_the_keyboard_leaves_and_only_the_light_goes() {
        let mut stage = Stage::new("edge", 2);
        stage.open([true, true]);
        stage.panel.light(true);
        let colors = |panel: &mut Panel| {
            let marks = panel.marks();
            [marks[0].color, marks[marks.len() - 1].color] // its surface comes first, and its border last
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
        // The first line sleeps, with its windows side by side.
        let at = [f64::from(left + width / 2 - 40), f64::from(top + 2 * (6 + 11))];
        assert!(stage.panel.point(at));
        let Wish::Go { pane, .. } = stage.panel.click(false) else { panic!("there's nothing there") };
        assert!(pane <= 3);
        stage.panes.retain(|pane| pane.number > 3);
        stage.panel.take(stage.panes.clone(), &[], &stage.list, |_, _| ());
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

    /// Those behind that line are in no row, and one of them may end or come, as all those of another machine do at once.
    #[test]
    fn the_line_of_those_that_sleep_says_how_many_there_are_by_now() {
        let mut stage = Stage::new("count", 4);
        stage.open([true, false]);
        let fold = |stage: &Stage| stage.panel.open.as_ref().unwrap().rows.fold().map(|fold| fold.windows);
        stage.panel.marks();
        assert_eq!((fold(&stage), stage.panel.is_stale()), (Some(12), false));
        for left in [11, 0] {
            stage.panes.truncate(left);
            stage.panel.take(stage.panes.clone(), &[], &stage.list, |_, _| ());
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

    /// What the painter keeps of a letter is found by where its picture is, and it never forgets one.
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
        let name = |pane: &Pane| describe(pane, None).0;
        assert_eq!(name(&pane("code", &["/bin/vim"])), "code");
        assert_eq!(name(&pane("", &["/bin/vim", "notes"])), "vim");
        let asleep = describe(&pane("code", &["/usr/bin/ssh", "me@anvil"]), None);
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
        // Pango takes a second opening until it knows all the letters, in all their places. From then on it's a frame there too.
        let most = if cfg!(target_os = "macos") { 16 } else { 50 };
        assert!(slowest < most, "{slowest} ms");
    }
}
