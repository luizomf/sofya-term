//! A window of the app: it takes the keyboard and the mouse, and paints the latest frame.
//!
//! It draws only when something changed, and not only for the CPU: a Metal driver keeps hundreds of megabytes ready
//! while an app draws, and gives them back about a second after it stops. That's why the cursor stops blinking too,
//! once nobody types.

mod aside;
mod calls;
mod ending;
mod glide;
#[cfg(target_os = "macos")]
mod menus;
mod output;
mod pages;
mod panel;
mod pasting;
mod recent;
mod selected;
mod sending;
mod splits;

pub use pasting::{Found, Spot, Use};
pub use recent::NOWHERE;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, LineWriter, Write},
    mem,
    ops::{ControlFlow, RangeInclusive},
    path::Path,
    slice,
    sync::{Arc, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub use calls::is_act;
use calls::is_by_hand;
use sofya_panes::Shape;
use sofya_wire::{Act, Button, Frame, Notice, Pointer, Request, Scrolled, Size};
use winit::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, KeyEvent, Modifiers, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
    window::{CursorIcon, Fullscreen, UserAttentionType, Window, WindowId},
};

use crate::{
    Outcome,
    app::Wish,
    back,
    calls::{Hand, Moment, Told},
    chrome::{Chrome, Touch},
    coming::{Coming, Ended},
    create,
    dots::Said,
    far,
    glide::Glide,
    group::Group,
    keys::{self, Shortcut, Side},
    layout::{Layout, Place},
    link::News,
    memory,
    naming::{Fared, Naming},
    notice,
    painter::{self, CursorLook, Gpu, Painter, Scene},
    panel::{
        Panel,
        recent::{Card, over},
    },
    prefix::{self, Command, Prefix, Press, Step},
    question::confirm_paste,
    quit::{self, Asleep, end_one},
    recent::Recent,
    row,
    saved::{Area, Closed, SavedTab, SavedWindow},
    sending::Sendings,
    sessions::{SpawnRequest, add_window, host},
    settings,
    shells::{Listed, Shells},
    signs,
    still::{Rows, Target},
    system::{self, Canvas, FORMAT, Fate, Piece},
    tab::{self, AppEvent, Tab, one_line},
    theme::mix,
    view::{NAME, SILENCE, View},
};

pub const SIZE: LogicalSize<f64> = LogicalSize::new(960.0, 640.0);
/// The size of the letters in logical pixels, when the settings have none.
pub const FONT_SIZE: f32 = 13.0;
pub const FONT_SIZES: RangeInclusive<f32> = 4.0..=100.0;
const ALONE: &str = "this window has one shell only: Control B % opens a split at its right, and Control B \" below it";
const NO_KEY: &str = "Control B has nothing on that key: sofya list-keys says what there is";
const MARGIN: f32 = 8.0;
/// How far a new window is from the last one, in logical pixels.
const STEP: f64 = 30.0;
const BLINK: Duration = Duration::from_millis(600);
/// How long the cursor blinks after the last key.
const RESTLESS: Duration = Duration::from_secs(10);
const LINES_PER_NOTCH: f32 = 3.0;
/// After the last frame, how long the memory for the next ones stays. Longer than a blink.
const CALM: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_millis(10);
/// Longer than macOS takes to bring a window to full screen.
const ENTRY: Duration = Duration::from_secs(1);
/// Enough for a few windows, which go one after the other.
const ENTRIES: u32 = 20;
/// How much of its colors a screen keeps while another window has it.
const FADED: f32 = 0.45;
/// A click that brings the window to the front comes right after the keyboard does.
const SAME: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    /// It never had the keyboard. Until it does, nobody is called: a bell that comes as a window opens may be old, as
    /// those that tmux repeats.
    New,
    Here,
    Away,
}

impl Focus {
    fn lost(self) -> Self {
        if self == Self::New { Self::New } else { Self::Away }
    }
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct TerminalWindow {
    /// In nanoseconds since 1970, which tells windows apart, even across days. A window that takes over another's tabs
    /// keeps this too.
    pub born: u64,
    window: Arc<Window>,
    chrome: Chrome,
    canvas: Canvas,
    /// When the canvas may let its memory go, if nothing is painted before.
    calm: Option<Instant>,
    /// When to try to show the last change again.
    retry: Option<Instant>,
    /// When to check whether the server of the window in front has answered.
    answer: Option<Instant>,
    /// How many times in a row the last change couldn't be shown.
    refused: u32,
    /// The last change was drawn, though it may not be on the screen yet.
    painted: bool,
    look: CursorLook,
    size: [u32; 2],
    painter: Painter,
    proxy: EventLoopProxy<AppEvent>,
    list: Shells,
    host: String,
    /// Empty only when the last one closed, and then the window goes too.
    tabs: Vec<Tab>,
    current: usize,
    layout: Layout,
    prefix: Prefix,
    coming: Coming,
    sendings: Sendings,
    /// A key that did something here when it went down. Its release isn't sent to the program.
    spent: Option<PhysicalKey>,
    naming: Option<Naming>,
    panel: Panel,
    recent: Option<Recent>,
    card: Card,
    /// Something changed that has to be saved for the next start.
    pub stale: bool,
    font_size: f32,
    modifiers: ModifiersState,
    option: Side,
    focus: Focus,
    /// When it got the keyboard.
    came: Instant,
    hidden: bool,
    /// When to paint the next step of a sign that turns.
    turns: Option<Instant>,
    /// Its place outside of full screen.
    area: Option<Area>,
    /// While it goes back to full screen: when to check whether it did, and how many times it tried.
    entering: Option<(Instant, u32)>,
    last_key: Instant,
    /// When its user last did something in it, or went to what it shows.
    touched: Instant,
    /// The same, without a mouse that only moves.
    acted: Instant,
    /// What their user typed for the programs of which panes, until the app takes it.
    typed: Vec<(u32, Hand, Moment)>,
    /// The panes that were in front of their user and no longer are, until the app takes them.
    left: Vec<Vec<u32>>,
    /// What programs want their user to know, until the app takes it.
    notices: Vec<notice::Notice>,
    told: HashMap<u32, Told>,
    /// What was ended in the panel, until its user leaves it.
    ended: Vec<Asleep>,
    /// A message that shows for a moment, and until when.
    remark: Option<(String, Instant)>,
    composing: String,
    pace: Option<LineWriter<File>>,
    /// What the wheel moved so far, in columns and lines, short of a whole one.
    wheel: [f32; 2],
    glide: Glide,
    /// Where the mouse is in the window, in pixels.
    mouse: [f64; 2],
    /// The pane under the mouse, or the last one that was, and where the mouse is in it.
    under: u32,
    /// The pane that was in front before the last press on a tab or a window.
    came_from: u32,
    pointer: [i32; 2],
    /// The buttons that went down in that pane, which has the mouse until they're up.
    held: Vec<Button>,
    /// The address under the mouse, while Command is down.
    address: Option<sofya_wire::Link>,
    /// Where the system was told that text goes: a corner and a size, in pixels.
    caret: [u32; 4],
    /// The button that is down opened an address, so the server doesn't hear of it.
    opening: bool,
    /// The selected text was asked for by the search, and not by the mouse.
    seeks: bool,
}

impl TerminalWindow {
    /// Opens a window with these tabs, at least one, where `saved` says.
    pub fn open(
        events: &ActiveEventLoop,
        gpu: &mut Option<Gpu>,
        proxy: &EventLoopProxy<AppEvent>,
        list: &Shells,
        tabs: Vec<Tab>,
        saved: &SavedWindow,
        font_size: f32,
    ) -> Outcome<Self> {
        let mut attributes = Window::default_attributes().with_title(NAME).with_inner_size(SIZE);
        attributes = Chrome::attributes(attributes);
        if let Some(area) = saved.area {
            attributes = attributes.with_inner_size(area.size()).with_position(area.position());
        }
        let window = Arc::new(events.create_window(attributes)?);
        if let Some(area) = saved.area {
            // Again: macOS opens it on the main display, wherever it was asked for.
            window.set_outer_position(area.position());
        }
        // Without this a dead key loses its accent.
        window.set_ime_allowed(true);
        window.set_cursor(CursorIcon::Text);
        let (tell, id) = (teller(proxy), window.id());
        let click = tell.clone();
        let take_drop = move |pieces, at| tell(AppEvent::Dropped(id, pieces, at));
        let mut chrome = Chrome::new(Arc::clone(&window), take_drop, move |does| click(AppEvent::Clicked(id, does)));
        if saved.other_bar {
            chrome.toggle_bar(); // before anything depends on the size of the inside
        }
        chrome.show_status(!saved.no_status);

        let gpu = match gpu {
            Some(gpu) => gpu,
            None => gpu.insert(Gpu::new()?),
        };
        let mut canvas = system::canvas(&window, gpu).ok_or("no way to draw here")?;
        let size = pixels(window.inner_size());
        canvas.resize(size);

        let scale = scale(&window);
        let painter = Painter::new(gpu, FORMAT, font_size * scale);
        let born = if saved.born == 0 { new_birth() } else { saved.born };
        let focused = window.has_focus();
        let now = Instant::now();
        let mut opened = Self {
            born,
            chrome,
            window,
            canvas,
            calm: None,
            retry: None,
            answer: None,
            refused: 0,
            painted: false,
            look: CursorLook::Hidden,
            size,
            painter,
            proxy: proxy.clone(),
            list: list.clone(),
            host: host(),
            current: saved.front.min(tabs.len().saturating_sub(1)),
            tabs,
            layout: Layout::default(),
            prefix: Prefix::default(),
            coming: Coming::default(),
            sendings: Sendings::default(),
            spent: None,
            naming: None,
            panel: Panel::new(saved.unfolded),
            recent: None,
            card: Card::default(),
            stale: true,
            font_size,
            modifiers: ModifiersState::empty(),
            option: Side::Left,
            focus: if focused { Focus::Here } else { Focus::New },
            came: now,
            hidden: false,
            turns: None,
            area: None,
            entering: saved.full_screen.then_some((now, 0)),
            last_key: now,
            touched: now,
            acted: now,
            typed: vec![],
            left: vec![],
            notices: vec![],
            told: HashMap::new(),
            ended: vec![],
            remark: None,
            composing: String::new(),
            pace: None,
            wheel: [0.0; 2],
            glide: Glide::default(),
            mouse: [0.0; 2],
            under: 0,
            came_from: 0,
            pointer: [0; 2],
            held: vec![],
            address: None,
            caret: [0; 4],
            opening: false,
            seeks: false,
        };
        let tell = teller(proxy);
        opened.tabs.iter_mut().for_each(|tab| tab.listen(list, tell.clone()));
        if saved.pinned {
            // Without the keyboard, since nobody has just asked for it.
            opened.open_panel([true, false]);
        }
        opened.enter(true);
        opened.area = opened.own_area();
        // At the end, or the window would have no other size to go back to.
        opened.enter_full_screen();
        Ok(opened)
    }

    pub fn keep_pace(&mut self, file: &Path) -> Outcome<()> {
        self.pace = Some(LineWriter::new(create(file)?));
        Ok(())
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub const fn font_size(&self) -> f32 {
        self.font_size
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.current]
    }

    pub fn view(&self) -> &View {
        self.tab().view()
    }

    fn view_mut(&mut self) -> &mut View {
        self.tabs[self.current].view_mut()
    }

    fn send(&self, request: &Request) {
        self.view().send(request);
    }

    /// Sends what was typed to the pane in front. If a window is about to begin on another machine, or something is
    /// still on its way to this pane, it waits for that.
    fn give(&mut self, request: Request) {
        let pane = self.view().pane.number;
        if self.coming.takes(pane) {
            return self.coming.hold(request);
        }
        self.view_mut().note_typed(&request);
        if let Some(request) = self.sendings.hold(pane, request) {
            self.note_hand(&request);
            self.send(&request);
            self.show_notice(); // an earlier error was read by now
        }
    }

    fn clear_bell(&mut self) {
        let focused = self.is_focused();
        let shown = self.shown();
        let mut rang = false;
        for pane in shown.into_iter().filter(|_| focused) {
            rang |= self.view_of(pane).is_some_and(|view| mem::take(&mut view.rang));
        }
        if rang || self.told.contains_key(&self.view().pane.number) {
            self.name(false);
        }
    }

    /// The icon in the Dock jumps once, unless a window of the app has the keyboard.
    pub fn jump(&self) {
        self.window.request_user_attention(Some(UserAttentionType::Informational));
    }

    /// The user asked another machine for a window. From now on, what they type is for that one.
    pub fn expect_window(&mut self, order: u64) {
        self.coming.expect(order, self.view().pane.number);
    }

    /// The window of this order has come, or never will. None if this window didn't ask for it.
    pub fn end_wait(&mut self, order: u64) -> Option<Ended> {
        let shown = self.tabs.get(self.current)?.view().pane.number;
        let ended = self.coming.end(order, shown)?;
        self.show_notice();
        let is_awaited = ended.is_awaited && self.is_in_terminal() && !self.prefix.is_waiting();
        Some(Ended { is_awaited, ..ended })
    }

    /// The window that was awaited is in front now, and gets what was typed for it.
    pub fn take_typed(&mut self, order: u64, typed: &[Request]) {
        self.coming.go_on(order, self.view().pane.number);
        for request in typed {
            self.view_mut().note_typed(request);
            self.note_hand(request);
            self.send(request);
        }
    }

    /// Shows that the window is on its way, if it takes long.
    pub fn look_for_coming(&mut self) {
        if self.coming.look() && !self.is_empty() {
            self.show_notice();
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focus == Focus::Here
    }

    pub fn tabs(&self) -> slice::Iter<'_, Tab> {
        self.tabs.iter()
    }

    pub fn tabs_mut(&mut self) -> slice::IterMut<'_, Tab> {
        self.tabs.iter_mut()
    }

    /// Its last tab was closed, and the window should go too.
    pub const fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// A new tab or window begins with a shell in the folder of the one in front.
    pub fn spawn_request(&self) -> SpawnRequest {
        SpawnRequest { folder: self.list.folder_in_sight(&self.view().pane), ..SpawnRequest::default() }
    }

    pub const fn next(&self) -> usize {
        self.current + 1
    }

    /// Brings it to the front with the app. False while it comes out of the Dock: then this has to be called again.
    pub fn raise(&self) -> bool {
        self.window.set_minimized(false);
        system::raise(&self.window); // macOS ignores this while it's minimized
        self.window.is_minimized() != Some(true)
    }

    /// The place for a tab that had these panes at its left: after the last of them that is still here.
    pub fn after(&self, left: &[u32]) -> usize {
        let beside = self.tabs.iter().rposition(|tab| left.iter().any(|pane| tab.has(*pane)));
        beside.map_or(0, |index| index + 1)
    }

    /// The place right after the tab with this id, or the first.
    pub fn place_after(&self, tab: Option<u64>) -> usize {
        let Some(tab) = tab else { return 0 };
        self.tabs.iter().position(|one| one.id == tab).map_or_else(|| self.next(), |index| index + 1)
    }

    pub fn add(&mut self, mut tab: Tab, place: usize) {
        self.let_go();
        tab.listen(&self.list, teller(&self.proxy));
        self.current = place.min(self.tabs.len());
        self.tabs.insert(self.current, tab);
        self.enter(true);
    }

    /// Has the tab with this pane show another session instead. False if there's no such tab here.
    pub fn turn(&mut self, pane: u32, other: Tab) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.has(pane)) else { return false };
        self.let_go();
        self.current = index;
        self.tabs[index].turn_to(other);
        self.tabs[index].listen(&self.list, teller(&self.proxy));
        self.enter(true);
        true
    }

    fn show(&mut self, index: usize) {
        if index != self.current {
            self.let_go();
            self.current = index;
            self.enter(true);
        }
    }

    /// Goes to this window of the session, from 0, and there to the pane where its user was last.
    fn show_window(&mut self, index: usize) {
        let Some(pane) = self.tab().groups.get(index).map(Group::front) else { return };
        if index != self.tab().place() {
            self.let_go();
            self.tabs[self.current].turn_to_pane(pane);
            self.enter(true);
        }
    }

    /// Notes that the user chose to leave what this tab showed before, so it won't go back there by itself.
    pub fn note_left(&mut self, pane: u32) {
        let tab = self.tabs.iter_mut().find(|tab| tab.has(pane));
        if let Some(spot) = tab.and_then(|tab| tab.before.as_mut()) {
            spot.left = true;
            self.stale = true;
        }
    }

    pub fn go_to(&mut self, pane: u32) -> bool {
        let Some(tab) = self.tabs.iter().position(|tab| tab.has(pane)) else { return false };
        if !self.tabs[tab].group().has(pane) {
            if tab == self.current {
                self.let_go();
            }
            self.tabs[tab].turn_to_pane(pane);
            if tab == self.current {
                self.enter(true);
            }
        }
        self.show(tab);
        self.move_to(pane, true);
        true
    }

    fn move_after(&mut self, left: &[u64]) {
        let tab = self.tabs.remove(self.current);
        let place = self.tabs.iter().rposition(|tab| left.contains(&tab.id)).map_or(0, |index| index + 1);
        self.tabs.insert(place, tab);
        self.current = place;
        self.name(true);
        self.stale = true;
    }

    /// Shows the window in front no more.
    fn let_go(&mut self) {
        self.note_leaving();
        self.leave_pane();
        self.tabs[self.current].group_mut().views.iter_mut().for_each(View::detach);
    }

    /// Has the pane in front lose the keyboard and the mouse, as if the window had.
    fn leave_pane(&mut self) {
        self.glide.stop();
        self.coming.leave();
        self.leave_bar();
        for button in mem::take(&mut self.held) {
            self.point(Act::Release(button));
        }
        if self.is_focused() {
            self.send(&Request::Focus(false));
        }
        self.naming = None;
    }

    /// Starts to show a window of a session. If shells of it sleep, `wakes` tells whether the user went there, or only
    /// got here because another one ended: then they go on sleeping, and aren't taken from another terminal either.
    fn enter(&mut self, wakes: bool) {
        self.enter_and_wake(|_| wakes);
    }

    /// The same, with an answer for each pane.
    fn enter_and_wake(&mut self, wakes: impl Fn(u32) -> bool) {
        self.held.clear();
        self.name(true); // the row of tabs may have another height, and leave another room
        self.fit();
        for pane in self.shown() {
            self.show_pane(pane, wakes(pane));
        }
        self.wait_for_answers();
        self.wheel = [0.0; 2];
        self.last_key = Instant::now(); // shows the cursor at once
        self.touched = self.last_key;
        self.stale = true;
        self.point_out(None);
        self.follow();
        self.name(true);
    }

    /// Shows that a server doesn't answer, if it's time for that, and tries again if it couldn't be reached.
    pub fn look_for_answer(&mut self) {
        let is_time = self.answer.take_if(|answer| *answer <= Instant::now()).is_some();
        if !is_time || self.is_empty() {
            return;
        }
        let (mut was_late, mut waits) = (false, false);
        for pane in self.shown() {
            let (list, tell) = (self.list.clone(), teller(&self.proxy));
            let Some(view) = self.view_of(pane) else { continue };
            if !view.is_late() {
                // The way to that machine may have been lost before this was asked for.
                if view.is_awaited()
                    && let Err(error) = view.find(&list, move |id, news| tell(AppEvent::Link(id, news)))
                {
                    eprintln!("%{pane} can't be heard: {error}");
                }
                continue;
            }
            let found = view.find(&list, move |id, news| tell(AppEvent::Link(id, news)));
            if let Err(error) = found.or_else(|error| if view.is_late() { Ok(()) } else { Err(error) }) {
                view.end(Some(one_line(&error.to_string())));
            }
            self.begin_to_show(pane);
            was_late = true;
            waits |= self.is_waited_for(pane);
        }
        self.answer = waits.then(|| Instant::now() + SILENCE);
        if was_late {
            self.name(false);
        }
        self.follow();
    }

    /// Writes the names of the tabs and the window. `asked` tells whether the user changed them.
    fn name(&mut self, asked: bool) {
        // If other tabs say on which machine they are, this one does too, even if it's this machine.
        let is_told = |tab: &Tab| self.tabs.iter().any(|other| other.id != tab.id && other.tells_machine());
        let title = self.tab().label(&self.host, is_told(self.tab()));
        self.window.set_title(&if self.view().rang { format!("{title} (rang)") } else { title });
        let named = Some(self.tab()).filter(|tab| !tab.is_plain());
        let state = |view: &View| self.told.get(&view.pane.number)?.sign?.state(view.is_awake());
        let marked = |target: Target, state: Option<signs::State>| Target { state: state.max(target.state), ..target };
        let tab = |tab: &Tab| marked(tab.target(&self.host, is_told(tab)), tab.views().filter_map(state).max());
        let window = |group: &Group| marked(group.target(), group.views.iter().filter_map(state).max());
        let rows = Rows {
            tabs: self.tabs.iter().map(tab).collect(),
            tab: self.tab().id,
            session: named.map_or_default(|tab| far::name(&tab.session).into()),
            windows: named.map_or_default(|tab| tab.groups.iter().map(window).collect()),
            window: self.tab().group().target().id,
        };
        let group = self.tab().group();
        let all = |view: &View| state(view).max(view.state());
        let hidden: Vec<_> = group.views.iter().filter(|view| !group.shows(view.pane.number)).map(all).collect();
        let several = group.shown_views().filter(|_| group.is_split());
        self.chrome.show_dots(several.map(|view| (view.pane.number, Said::new(all(view), &hidden))).collect());
        if self.chrome.name(rows, asked) {
            self.fit();
        }
        self.tell_header();
        self.tell_panel(asked);
    }

    /// Updates in the row of tabs what waited until the mouse was still.
    pub fn settle(&mut self) {
        if self.chrome.settle() {
            self.fit();
        }
    }

    /// Follows the list: windows that began or ended, and new names. Panes whose shell ended go. A tab with none left
    /// shows what `back` returns, or goes too. So does one of `twice`, whose session has another tab.
    pub fn sync(
        &mut self,
        listed: &Listed,
        asked: bool,
        twice: &HashSet<u64>,
        mut back: impl FnMut(&Tab) -> Option<SavedTab>,
    ) {
        let front = self.tabs.get(self.current).map(|tab| tab.id);
        let shape = self.tabs.get(self.current).map(|tab| tab.group().shown());
        let saved = self.saved();
        let mut stays = true;
        let session = self.tabs.get(self.current).map(|tab| tab.session.clone());
        for tab in &mut self.tabs {
            let same = tab.follow(listed, |pane| !self.list.is_gone(pane));
            if twice.contains(&tab.id) {
                tab.give_all();
            }
            if tab.groups.is_empty()
                && let Some(other) = back(tab).and_then(|other| Tab::new(&other, &listed.windows()))
            {
                tab.turn_to(other);
            }
            tab.listen(&self.list, teller(&self.proxy));
            stays &= same || Some(tab.id) != front;
        }
        let before = self.tabs[..self.current.min(self.tabs.len())].iter().filter(|tab| tab.groups.is_empty()).count();
        self.tabs.retain(|tab| !tab.groups.is_empty());
        self.current = (self.current - before).min(self.tabs.len().saturating_sub(1));
        if front.is_some_and(|front| self.tabs.iter().all(|tab| tab.id != front)) {
            self.current =
                self.tabs.iter().position(|tab| Some(&tab.session) == session.as_ref()).unwrap_or(self.current);
        }
        self.stale |= self.saved() != saved;
        if self.tabs.is_empty() {
            return;
        }
        if let Some((between, share)) = self.chrome.moved_line() {
            self.tabs[self.current].group_mut().move_line(between, share); // the list hears of it at the end
        }
        self.follow_sendings(); // the pane of one may be gone
        self.list_in_panel(listed);
        let before = shape.as_ref().map_or_default(Shape::panes);
        self.leave_hidden(&before);
        if !stays || front != Some(self.tab().id) {
            self.naming = None;
            self.enter(false);
        } else if self.view().is_back() {
            let back: Vec<_> = self.tab().views().filter(|view| view.is_back()).map(|view| view.pane.number).collect();
            self.enter_and_wake(|pane| back.contains(&pane));
        } else {
            self.name(asked);
            if shape.is_some_and(|shape| shape != self.tab().group().shown()) {
                self.fit();
            }
            self.show_new(&before);
            self.follow(); // the notice over the pane may be another one
        }
        self.follow_carried();
    }

    pub fn open_window(&mut self) -> Outcome<()> {
        let folder = self.list.folder_in_sight(&self.view().pane);
        let pane = add_window(self.list.here(), &self.tab().session, folder)?;
        // First of all, since a new line of tabs changes the size. The shell that was in front would draw its prompt
        // again, and out of sight that would count as news.
        self.let_go();
        self.sync(&self.list.read()?, true, &HashSet::new(), |_| None);
        if !self.go_to(pane.number) && !self.is_empty() {
            self.enter(false); // it may have ended already
        }
        Ok(())
    }

    /// Puts the pane in front to sleep, or ends it, after a question if something runs there. One that ended goes with
    /// the next `sync`. True if all of its window sleeps now.
    pub fn end_window(&mut self, fate: quit::Fate) -> Outcome<bool> {
        let pane = self.view().pane.number;
        let tell = teller(&self.proxy);
        end_one(self.list.here(), pane, fate, move |process| tell(AppEvent::Sure { pane, process, fate }))?;
        let sleeps = fate == quit::Fate::Sleep && !self.list.is_awake(pane);
        if sleeps {
            self.view_mut().end(None);
            self.enter(false);
        }
        Ok(sleeps && !self.tab().group().views.iter().any(View::is_awake))
    }

    fn catch_up(&mut self) {
        match self.list.read() {
            // With nothing left here, the app follows the list instead, and removes the window too.
            Ok(listed) if listed.panes.iter().any(|pane| self.tabs.iter().any(|tab| tab.has(pane.number))) => {
                self.sync(&listed, true, &HashSet::new(), |_| None);
            }
            Ok(_) => {}
            Err(error) => eprintln!("the list can't be read: {error}"),
        }
    }

    /// Has the window in front change places with this one of its session.
    fn swap(&mut self, other: Option<usize>) {
        let Some(other) = other.and_then(|index| self.tab().groups.get(index)) else { return };
        let moved = self.list.swap(self.view().pane.number, other.front());
        self.show_order(moved);
    }

    fn move_window_after(&mut self, window: u64, left: &[u64]) {
        let left: Vec<_> = left.iter().filter_map(|pane| u32::try_from(*pane).ok()).collect();
        if let Ok(pane) = window.try_into() {
            let moved = self.list.without_waiting().move_after(pane, &left);
            self.show_order(moved);
        }
    }

    fn show_order(&mut self, moved: io::Result<()>) {
        match moved {
            Ok(()) => self.catch_up(),
            // The list is busy, and a drag that goes on asks again.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => eprintln!("the window stays in its place: {error}"),
        }
    }

    /// Closes the tab in front, whose shells go on, and returns what brings it back.
    pub fn close(&mut self, next: Option<u32>) -> Closed {
        let window = SavedWindow { front: 0, tabs: vec![self.tab().closed(&self.list)], ..self.saved() };
        let left = self.tabs[..self.current].iter().flat_map(Tab::views).map(|view| view.pane.number).collect();
        self.let_go();
        self.tabs.remove(self.current);
        self.stale = true;
        if !self.tabs.is_empty() {
            let next = next.and_then(|pane| self.tabs.iter().position(|tab| tab.has(pane)));
            self.current = next.unwrap_or_else(|| self.current.min(self.tabs.len() - 1));
            self.enter(false);
        }
        Closed { window, left, split: None }
    }

    /// The pane with the keyboard, and what brings it back once it's closed out of its window. None if it's alone there.
    pub fn closed_split(&self) -> Option<(u32, Closed)> {
        let (tab, split) = self.tab().closed_split(&self.list)?;
        let pane = tab.pane;
        let window = SavedWindow { front: 0, tabs: vec![tab], ..self.saved() };
        Some((pane, Closed { window, left: vec![], split: Some(split) }))
    }

    pub fn close_all(&mut self) -> Closed {
        let tabs = self.tabs.iter().map(|tab| tab.closed(&self.list)).collect();
        let window = SavedWindow { tabs, ..self.saved() };
        self.let_go();
        self.tabs.clear();
        Closed { window, left: vec![], split: None }
    }

    /// What the next start needs to open this window again.
    pub fn saved(&self) -> SavedWindow {
        SavedWindow {
            born: self.born,
            area: self.area,
            full_screen: self.entering.is_some() || self.window.fullscreen().is_some(),
            pinned: self.panel.is_pinned(),
            unfolded: self.panel.is_unfolded(),
            other_bar: self.chrome.has_other_bar(),
            no_status: !self.chrome.wants_status(),
            front: self.current,
            tabs: self.tabs.iter().map(Tab::saved).collect(),
        }
    }

    /// Its place on the screen. None in full screen.
    pub fn own_area(&self) -> Option<Area> {
        let (position, size) = system::area(&self.window).filter(|_| self.window.fullscreen().is_none())?;
        Some(Area::new(position, size))
    }

    /// A place for a new window, which hides neither this one nor `others`: see `Area::beside`.
    pub fn area_beside(&self, others: &[Area]) -> Option<Area> {
        let area = self.own_area()?;
        let Some((position, size)) = system::room(&self.window) else { return Some(area) };
        let step = LogicalSize::new(STEP, STEP).to_physical::<u32>(self.window.scale_factor()).width;
        Some(area.beside(others, step, Area::new(position, size)))
    }

    /// Tries again until it is in full screen: macOS takes one window there at a time, and refuses the others.
    pub fn enter_full_screen(&mut self) {
        let Some((when, tries)) = self.entering.filter(|(when, _)| *when <= Instant::now()) else { return };
        if self.window.fullscreen().is_some() || tries == ENTRIES {
            self.entering = None;
            return;
        }
        self.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        self.entering = Some((when + ENTRY, tries + 1));
    }

    fn toggle_full_screen(&mut self) {
        self.entering = None;
        let full = self.window.fullscreen().is_some();
        self.window.set_fullscreen((!full).then_some(Fullscreen::Borderless(None)));
    }

    /// Takes what came over this connection. Returns it if no pane here has that connection.
    pub fn hear(&mut self, link: u64, news: News) -> Option<News> {
        let find = |tab: &Tab| tab.views().find(|view| view.hears(link)).map(|view| view.pane.number);
        let found = self.tabs.iter().enumerate().find_map(|(index, tab)| Some((index, find(tab)?)));
        let Some((tab, pane)) = found else {
            let left = self.panel.hear(link, news).and_then(|news| self.card.hear(link, news));
            if left.is_none() {
                self.tell_panel(false);
            }
            return left;
        };
        let shows = tab == self.current && self.tab().group().shows(pane);
        let in_front = shows && pane == self.view().pane.number;
        let here = shows && self.is_focused();
        let view = self.tabs[tab].views_mut().find(|view| view.pane.number == pane)?;
        // The second only comes to who asked.
        view.hears |= matches!(news, News::NewFrame | News::Found(_));
        match news {
            News::NewFrame => {
                view.renew();
                if view.takes_title() {
                    self.name(false);
                }
                if shows {
                    self.follow();
                }
            }
            News::Status(status) => {
                view.note(*status);
                let is_back = shows && view.is_given_back();
                self.name(false);
                // One alone waits for its user, who may go on over there.
                if is_back && self.tab().group().is_split() {
                    self.show_new(&self.shown());
                    self.follow();
                }
            }
            News::Alternate(alternate) => view.alternate = Some(alternate),
            News::Direct(direct) => view.direct = direct,
            News::Taken => {
                view.be_taken();
                self.follow();
            }
            News::Cut(said) => {
                view.lose_way(said);
                // Only this connection may be gone, and not the way to the machine: then the pane is back at once.
                self.list.hurry(view.pane.number);
                self.name(false);
                self.follow();
            }
            News::Over(result) => {
                // Nothing else would tell its user that it failed.
                let unbegun = || view.never_began().then(|| unbegun(&self.list.complaint(pane)));
                let trouble = result.err().map(|error| one_line(&error)).or_else(unbegun);
                view.end_for_now(trouble);
                if shows {
                    self.answer = Some(Instant::now() + SILENCE); // if no other server comes by then, it's asleep
                }
                self.name(false);
                self.follow();
            }
            News::Bell if !here => {
                view.rang = true;
                if self.focus != Focus::New && view.limiter.may_ring(Instant::now()) {
                    self.jump();
                }
                self.name(false);
            }
            News::Notice(notice) if !here => self.pass_on(tab, pane, &notice),
            // The user went on typing, and the question would take those keys, where an Enter means yes.
            News::Risky(_) if !in_front || !view.was_pasted_since(self.acted) || system::is_asking() => {
                let why =
                    "each line would have run as a command, and you went on before Sofya could ask: paste it again";
                self.notices.push(notice::aside("Nothing was pasted", why));
            }
            News::Risky(text) => {
                let (tell, allowed) = (teller(&self.proxy), News::Allowed(text.clone()));
                if confirm_paste(&text, move || tell(AppEvent::Link(link, allowed))) {
                    view.paste_anyway(text);
                }
            }
            News::Allowed(text) => view.paste_anyway(text),
            News::Selected(text) if in_front => self.take_selected(&text),
            News::Found(link) if view.hears_of_link() && shows && pane == self.under => self.point_out(link),
            // When this window didn't ask for the text, a program copied it.
            News::Copied(text) => {
                let asked = view.owes_selected.take();
                // Another machine may keep its answer to a copy until its user is elsewhere: in another tab, or in the
                // shell beside it.
                let may = in_front || view.host().is_none();
                if may && (asked.is_none() || output::waits(asked, in_front)) && !system::copy(&text) {
                    eprintln!("the clipboard didn't take what was copied");
                }
            }
            News::Output(output) => {
                let since = view.owes_output.take();
                self.take_output(&output, since, in_front);
            }
            // The last one is for the app.
            News::Bell | News::Notice(_) | News::Selected(_) | News::Found(_) | News::Asks { .. } => {}
        }
        // The screen may arrive before the news that an ssh is in front.
        if let Some(missing) = self.view_of(pane).and_then(View::misses_sofya) {
            teller(&self.proxy)(AppEvent::Missing(pane, missing));
        }
        self.follow_sendings();
        None
    }

    /// Has the system show a notification of the program in this pane.
    fn pass_on(&mut self, tab: usize, pane: u32, notice: &Notice) {
        let [title, body] = [&notice.title, &notice.body].map(|text| one_line(text));
        let what = format!("{title}\n{body}");
        let is_plain = self.tabs[tab].is_plain();
        let Some(view) = self.tabs[tab].views_mut().find(|view| view.pane.number == pane) else { return };
        if self.focus == Focus::New || !view.limiter.may_say(&what, Instant::now()) {
            return;
        }
        // Only the list knows its place, and another app may have changed that.
        let listed = || self.list.read().unwrap_or_default();
        let place = if is_plain {
            tab::place(&view.spot(), None, view.host())
        } else {
            let spot = far::spot(&listed().windows(), &view.pane);
            tab::place(&view.pane.session, Some((&spot, &view.label())), view.host())
        };
        // A title is what the program says, on another machine too, or at the end of an ssh.
        let elsewhere = view.host().map(ToOwned::to_owned).or_else(|| view.way_out());
        let titled = view.own_title().map(|title| tab::titled(title, elsewhere.as_deref()));
        let own = titled.as_deref().unwrap_or(&place);
        // With no title, or the same one, the name of the pane is the title. Otherwise it's below.
        let (title, own) = if title.is_empty() || title == own { (own, "") } else { (title.as_str(), own) };
        let (title, subtitle) = (title.to_owned(), own.to_owned());
        self.notices.push(notice::Notice { pane: view.pane.number, title, subtitle, body, calls: false });
    }

    /// Gives the keyboard to the shell that something was dropped on, as a click does.
    pub fn go_to_drop(&mut self, at: [f64; 2]) {
        let at = at.map(|at| at * f64::from(scale(&self.window)));
        if let Some(pane) = self.layout.under(at).filter(|_| !self.panel.is_typing()) {
            self.move_to(pane, true);
        }
    }

    /// Gives what was dropped on the window to whatever has the keyboard.
    pub fn take_dropped(&mut self, pieces: Vec<Piece>) {
        self.acted = Instant::now();
        if pieces.is_empty() {
            self.remark("what you dropped here didn't come".into());
        } else if self.panel.is_typing() {
            self.panel.insert(&system::typed(&pieces));
            self.show_panel();
        } else {
            self.give_pieces(pieces);
        }
    }

    pub fn handle(&mut self, event: WindowEvent) -> Option<Wish> {
        self.touched = if is_by_hand(&event) { Instant::now() } else { self.touched };
        self.acted = if is_act(&event) { self.touched } else { self.acted };
        let touch = self.chrome.touch(&event);
        let touch = self.lift().unwrap_or(touch);
        if self.is_for_card(&event) {
            return self.touch_card(&event, &touch);
        }
        if matches!(event, WindowEvent::MouseInput { state: ElementState::Pressed, .. }) {
            self.begin_click(touch == Touch::Panel);
        }
        self.tell_header();
        match touch {
            Touch::Through | Touch::Away => {}
            Touch::Taken => self.point_out(None),
            Touch::Tab(_) | Touch::Window(_) => self.press_row(&touch),
            Touch::Move(ref left) => self.move_after(left),
            Touch::MoveWindow { window, ref left } => self.move_window_after(window, left),
            Touch::Header(pane, button) => return self.press_header(pane, button),
            Touch::Line(between, share) => self.move_line(between, share),
            Touch::LineStays(between, share) => self.keep_line(between, share),
            Touch::Carry(pane, at) => self.carry(pane, at),
            Touch::Drop(pane, at) => return self.put_pane(pane, at),
            Touch::Search => self.type_in_bar(true),
            Touch::Panel => {
                self.point_out(None);
                return self.touch_panel(&event);
            }
        }
        if touch != Touch::Through {
            return None;
        }
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
            self.area = self.own_area().or(self.area);
        }
        match event {
            WindowEvent::CloseRequested => return Some(Wish::CloseAll),
            WindowEvent::RedrawRequested => self.paint(),
            // Also after a change of scale, as when the window moves to another display. winit reports that one before
            // the size that follows, so the program isn't told yet, or it would hear of a size that never was.
            WindowEvent::Resized(size) => {
                self.size = pixels(size);
                self.canvas.resize(self.size);
                self.fit();
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.note_leaving();
                    self.stale = true; // the place counts too, in case of a crash later
                    self.wait_for_key(false);
                    self.forget_recent(); // they went to another app, and not to what is lit
                }
                self.focus = if focused { Focus::Here } else { self.focus.lost() };
                self.came = Instant::now();
                self.light_up();
                self.clear_bell();
                self.last_key = Instant::now();
                self.send(&Request::Focus(focused));
                self.window.request_redraw();
            }
            WindowEvent::Occluded(hidden) => {
                self.hidden = hidden;
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => self.take_modifiers(modifiers),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => return self.press(&event),
            WindowEvent::Ime(Ime::Commit(text)) => return self.type_text(text),
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                self.composing = text;
                if self.panel.is_typing() {
                    self.panel.compose(&self.composing);
                    self.place_caret();
                }
                self.show_bar();
                self.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, phase, .. } => self.scroll_by_hand(delta, phase),
            WindowEvent::CursorMoved { position: PhysicalPosition { x, y }, .. } => {
                self.leave_rows();
                self.mouse = [x, y];
                self.window.set_cursor_visible(true);
                // winit also sends this with each click, without a move.
                if self.aim() {
                    self.point(Act::Move);
                }
                self.seek_address();
            }
            WindowEvent::MouseInput { state, button, .. } => self.click(state, button),
            WindowEvent::CursorLeft { .. } => {
                self.point_out(None);
                self.leave_rows();
            }
            _ => {}
        }
        None
    }

    fn begin_click(&mut self, in_panel: bool) {
        self.glide.stop();
        self.wait_for_key(false);
        if !in_panel {
            self.leave_panel();
        }
    }

    /// From an input method, or the list of emoji.
    fn type_text(&mut self, text: String) -> Option<Wish> {
        self.composing.clear();
        self.typed();
        if !self.is_in_bar() {
            let step = self.prefix.compose(&text);
            if let ControlFlow::Break(wish) = self.take_step(step) {
                return wish;
            }
        }
        if self.panel.is_typing() {
            self.panel.compose("");
            self.panel.insert(&text);
            self.show_panel();
        } else if self.is_in_bar() {
            self.insert_in_bar(&text);
        } else if self.view().notice().is_none() {
            self.give(Request::Text(text));
        }
        None
    }

    fn take_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers.state();
        self.option = Side::of(modifiers);
        if let Some(recent) = self.recent.as_mut().filter(|_| !self.modifiers.control_key()) {
            recent.let_go();
        }
        self.seek_address();
    }

    fn press(&mut self, event: &KeyEvent) -> Option<Wish> {
        let pressed = event.state == ElementState::Pressed;
        // A remark may name a key, whose modifiers go down first.
        if pressed && !prefix::is_modifier(&event.logical_key) {
            self.end_remark(true);
        }
        self.glide.stop();
        if self.press_recent(event) {
            return None;
        }
        // The mouse may stay for hours where it last clicked, and the panel wouldn't follow the pane in front meanwhile.
        // But whoever goes back looks for the rows where they are.
        if pressed && !self.panel.is_typing() && !prefix::is_modifier(&event.logical_key) {
            self.leave_rows();
        }
        if pressed && event.logical_key == Key::Named(NamedKey::Escape) && self.give_up() {
            self.spent = Some(event.physical_key);
            self.catch_up(); // the line goes back too
            return None;
        }
        if !self.is_in_bar() {
            let key = event.key_without_modifiers();
            let press = Press {
                physical: event.physical_key,
                key: &key,
                text: event.text.as_deref(),
                dead: matches!(event.logical_key, Key::Dead(_)),
                modifiers: self.modifiers,
                state: event.state,
                repeat: event.repeat,
            };
            let is_through = self.view().takes_control_b() && !self.coming.takes(self.view().pane.number);
            let step = self.prefix.press(press, !self.panel.is_typing() && is_through);
            if let ControlFlow::Break(wish) = self.take_step(step) {
                return wish;
            }
        }
        // Some keys are the program's while a shell is alone, also when they're held.
        let is_split = self.tab().group().is_split();
        let shortcut = keys::shortcut(event, self.modifiers);
        let shortcut = shortcut.and_then(|one| if is_split { Some(one) } else { one.with_one_shell() });
        let is_over = event.repeat && shortcut.is_some_and(|one| !keys::may_repeat(one));
        if self.panel.swallows(event) || is_over {
            return None;
        }
        if pressed && self.panel.is_typing() {
            let wish = self.panel.press(event, keys::as_on_a_mac(self.modifiers), shortcut);
            return self.grant(wish);
        }
        if pressed && matches!(shortcut, Some(Shortcut::Panel | Shortcut::Pin)) {
            self.panel.hold_key(event.physical_key);
        }
        // Shortcuts that type something are for a shell.
        let shortcut = shortcut.filter(|one| !(self.is_in_bar() && matches!(one, Shortcut::Type(_))));
        if let Some(shortcut) = shortcut {
            self.spent.take_if(|spent| *spent == event.physical_key && !event.repeat);
            if shortcut == Shortcut::Close && is_split && pressed {
                self.spent = Some(event.physical_key);
            }
            // A key held a little too long would send the same file again and again.
            let is_again = match shortcut {
                Shortcut::Paste => self.view().host().is_some(),
                // And end one shell after another, the last one too, or those of the tab that comes to the front.
                Shortcut::Close => is_split || self.spent == Some(event.physical_key),
                _ => false,
            };
            if pressed && !(event.repeat && is_again) {
                return self.obey(shortcut);
            }
        } else if self.is_in_bar() {
            if pressed {
                self.press_in_bar(event);
            }
        } else if self.view().notice().is_some() || self.view().may_be_back() {
            if pressed && !event.repeat && event.logical_key == Key::Named(NamedKey::Enter) {
                self.bring_back();
            }
        } else if self.spent == Some(event.physical_key) && (!pressed || event.repeat) {
            self.spent = self.spent.filter(|_| pressed);
        } else if pressed && !event.repeat && self.is_for_sending(event) {
            self.spent = Some(event.physical_key);
        } else {
            self.spent.take_if(|spent| *spent == event.physical_key); // its release never came
            let request = keys::translate(event, self.modifiers, self.option);
            // Command alone is also for the mouse, so it doesn't count as typing.
            if pressed && matches!(request, Request::Key(_)) {
                self.typed();
                self.window.set_cursor_visible(false); // until the mouse moves
            }
            let selects = self.selects(&request);
            self.give(request);
            if selects {
                self.ask_for_selected();
            }
        }
        None
    }

    /// Does what Control B and the key after it mean. Goes on with what isn't for them.
    fn take_step(&mut self, step: Step) -> ControlFlow<Option<Wish>> {
        self.chrome.show_waiting(self.prefix.is_waiting());
        ControlFlow::Break(match step {
            Step::Through => return ControlFlow::Continue(()),
            Step::Taken => None,
            Step::Unknown => {
                self.remark(NO_KEY.into());
                None
            }
            // The other commands are for the pane in front, and the user might mean the one that the panel shows.
            Step::Do(command) if self.panel.is_typing() && command != Command::Panel => None,
            Step::Do(command) => self.command(command),
        })
    }

    fn wait_for_key(&mut self, waits: bool) {
        if !waits {
            self.prefix.give_up();
        }
        self.chrome.show_waiting(waits);
    }

    /// The window that was used before this one in its session, for whoever wakes nothing: see
    /// `Shells::is_awake_for_a_visit`.
    fn last_window(&self) -> Option<u32> {
        self.tab().last(|view| self.list.is_awake_for_a_visit(view.pane.number, Some(view.is_awake())))
    }

    fn command(&mut self, command: Command) -> Option<Wish> {
        let (count, front) = (self.tab().groups.len(), self.tab().place());
        match command {
            Command::Open => return Some(Wish::OpenWindow),
            Command::Sleep => return Some(Wish::Sleep),
            Command::End => return Some(Wish::EndWindow),
            Command::CloseTab => return Some(Wish::CloseTab),
            Command::Go(number) if number <= count => self.show_window(number - 1),
            Command::Go(_) => {}
            Command::Next => self.show_window((front + 1) % count),
            Command::Previous => self.show_window(front.checked_sub(1).unwrap_or(count - 1)),
            Command::Last => match self.last_window() {
                Some(last) => {
                    self.go_to(last);
                }
                None => self.remark(back::NO_WINDOW.into()),
            },
            Command::LastSession => return Some(Wish::GoBack),
            Command::Leave => return Some(Wish::Leave),
            Command::MoveLeft => self.swap(front.checked_sub(1)),
            Command::MoveRight => self.swap(Some(front + 1)),
            Command::NameWindow => self.begin_naming(false),
            Command::NameSession => self.begin_naming(true),
            Command::Panel => self.toggle_panel(),
            Command::Split(side) => return Some(Wish::Split(side)),
            Command::BreakOff | Command::Toward(_) | Command::NextShell | Command::Zoom
                if !self.tab().group().is_split() =>
            {
                self.remark(ALONE.into());
            }
            Command::BreakOff => return Some(Wish::BreakOff),
            Command::Toward(side) => self.move_toward(side),
            Command::NextShell => self.move_along(true),
            Command::Zoom => self.zoom(),
        }
        None
    }

    fn begin_naming(&mut self, session: bool) {
        self.naming = Some(Naming::begin(session, self.tab()));
        self.show_bar();
        self.window.request_redraw(); // the look of the cursor shows who has the keyboard
    }

    fn obey(&mut self, shortcut: Shortcut) -> Option<Wish> {
        match shortcut {
            Shortcut::Open => return Some(Wish::Open),
            Shortcut::OpenTab => return Some(Wish::OpenTab),
            Shortcut::Reopen => return Some(Wish::Reopen),
            Shortcut::Close => return Some(Wish::Close),
            Shortcut::CloseTab => return Some(Wish::CloseTab),
            Shortcut::CloseAll => return Some(Wish::CloseAll),
            Shortcut::End => return Some(Wish::End),
            Shortcut::NextCall => return Some(Wish::NextCall),
            Shortcut::Walk(way) => return Some(Wish::Walk(way)),
            Shortcut::LastUsed => return self.go_back(),
            Shortcut::NotSeen => return Some(Wish::Mark(self.view().pane.number, None)),
            Shortcut::Settings => return Some(Wish::Settings),
            Shortcut::Reload => return Some(Wish::Reload),
            Shortcut::Quit => return Some(Wish::Quit),
            Shortcut::Tab(index) => self.show(index.min(self.tabs.len() - 1)),
            Shortcut::NextTab => self.show((self.current + 1) % self.tabs.len()),
            Shortcut::PreviousTab => self.show(self.current.checked_sub(1).unwrap_or(self.tabs.len() - 1)),
            Shortcut::Copy => self.view_mut().ask_selected(),
            Shortcut::CopyOutput => self.copy_output(),
            Shortcut::Paste => self.paste(),
            Shortcut::Search => {
                self.naming = None;
                self.view_mut().open_search();
                self.show_bar();
            }
            Shortcut::SearchSelected => self.seek_selected(),
            Shortcut::Seek(to) => self.send(&Request::Seek(to)),
            Shortcut::EndSearch => {
                if self.naming.is_none() {
                    self.leave_bar();
                }
                self.view_mut().end_search();
                self.show_bar();
            }
            Shortcut::SelectAll if self.is_in_bar() => self.type_in_bar(true),
            Shortcut::SelectAll => {
                self.send(&Request::SelectAll);
                self.ask_for_selected();
            }
            Shortcut::Clear => self.send(&Request::Clear),
            Shortcut::Scroll(scroll) => {
                if self.view().send(&Request::Scroll(scroll)) {
                    self.follow();
                }
            }
            Shortcut::Bigger => self.set_font_size(self.font_size + 1.0),
            Shortcut::Smaller => self.set_font_size(self.font_size - 1.0),
            Shortcut::OwnSize => self.set_font_size(settings::now().size),
            Shortcut::Bar => {
                self.chrome.toggle_bar();
                self.stale = true;
            }
            Shortcut::Row => {
                self.chrome.toggle_row();
                self.fit();
            }
            Shortcut::Split(side) => return Some(Wish::Split(side)),
            Shortcut::Go(side) => self.move_toward(side),
            Shortcut::NextShell | Shortcut::PreviousShell => self.move_along(shortcut == Shortcut::NextShell),
            Shortcut::Zoom => self.zoom(),
            Shortcut::Stretch(side) => self.stretch(side),
            Shortcut::Even => self.even(),
            Shortcut::Status => self.show_status(!self.chrome.has_strip()),
            Shortcut::Panel => self.toggle_panel(),
            Shortcut::Pin => self.toggle_pin(),
            Shortcut::Emoji => system::pick_emoji(),
            Shortcut::Minimize => self.window.set_minimized(true),
            Shortcut::FullScreen => {
                self.toggle_full_screen();
                self.stale = true;
            }
            Shortcut::Type(text) => {
                self.typed();
                self.give(Request::Text(text.into()));
            }
        }
        None
    }

    /// Shows or hides the status line, with the windows of the session in front.
    pub fn show_status(&mut self, shows: bool) {
        self.chrome.show_status(shows);
        self.fit();
        self.stale = true;
    }

    pub fn dress(&mut self, size: Option<f32>) {
        self.chrome.dress();
        self.panel.dress();
        self.painter.renew_font();
        self.font_size = size.unwrap_or(self.font_size);
        self.fit();
        for (pane, grid) in self.grids() {
            if let Some(view) = self.view_of(pane).filter(|view| view.notice().is_none()) {
                view.attach(grid); // this sends the new colors
            }
        }
    }

    fn set_font_size(&mut self, size: f32) {
        self.font_size = size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
        memory::keep_font_size(self.font_size);
        self.fit();
    }

    fn is_in_bar(&self) -> bool {
        !self.panel.is_typing() && (self.naming.is_some() || self.view().is_searching())
    }

    pub fn is_in_terminal(&self) -> bool {
        !self.is_in_bar() && !self.panel.is_typing()
    }

    /// Gives the keyboard to the bar, or back to the terminal. The text in the bar is selected. With both a name and a
    /// search open, it's the name, which hides the search.
    fn type_in_bar(&mut self, typing: bool) {
        if let Some(naming) = self.naming.as_mut().filter(|_| typing) {
            naming.select();
        } else {
            if !typing {
                self.leave_bar();
            }
            self.naming = None;
            self.view_mut().type_in_search(typing);
        }
        self.show_bar();
        self.window.request_redraw();
    }

    fn insert_in_bar(&mut self, text: &str) {
        if let Some(naming) = &mut self.naming {
            naming.insert(text);
        } else {
            self.view_mut().insert_in_search(text);
        }
        self.show_bar();
    }

    fn press_in_bar(&mut self, event: &KeyEvent) {
        let (key, typed) = (&event.logical_key, event.text.as_deref());
        let modifiers = keys::as_on_a_mac(self.modifiers);
        if let Some(naming) = &mut self.naming {
            match naming.press(key, typed, modifiers, &self.tabs[self.current], &self.list) {
                Fared::Typed => {}
                Fared::Given => {
                    self.naming = None;
                    self.catch_up();
                }
                Fared::Dropped => self.naming = None,
            }
        } else {
            self.view_mut().press_in_search(key, typed, modifiers);
        }
        if self.is_in_terminal() {
            self.stop_composing();
            self.window.request_redraw(); // its cursor shows that it has the keyboard again
        }
        self.show_bar();
    }

    fn leave_bar(&self) {
        if self.is_in_bar() {
            self.stop_composing();
        }
    }

    /// Drops an accent that waits for its letter in the bar or the panel, or it would go on the next letter in the
    /// terminal.
    fn stop_composing(&self) {
        if !self.composing.is_empty() {
            self.chrome.stop_composing();
        }
    }

    /// Shows the bar as it should be now, or none. A name comes before a search.
    fn show_bar(&mut self) {
        let view = self.view();
        let named = self.tab().group().first();
        let naming = self.naming.as_ref().map(|naming| naming.shown(&self.composing, named));
        let shown = naming.or_else(|| view.shown_search(&self.composing));
        self.chrome.show_search(shown);
        self.place_caret();
    }

    fn follow(&mut self) {
        for view in self.tabs[self.current].group().shown_views() {
            let (progress, scrolled) = {
                let frame = view.frame();
                (frame.progress, if view.is_past() { Scrolled::default() } else { frame.scrolled })
            };
            self.chrome.show_progress(view.pane.number, progress);
            self.chrome.show_scrolled(view.pane.number, scrolled);
        }
        self.show_notice();
        self.show_bar();
        self.seek_address(); // something else may be under the mouse now
        self.window.request_redraw();
    }

    /// Says why there's nothing to type in, or else what is on its way there.
    fn show_notice(&mut self) {
        let view = self.view();
        let pane = view.pane.number;
        let coming = || self.coming.note(pane, view.host());
        let notice = view.notice().or_else(|| self.sendings.note(pane)).or_else(coming).or_else(|| view.silence());
        let notice = notice.or_else(|| self.remark.as_ref().map(|(words, _)| words.clone()));
        let notice = notice.or_else(|| view.awaits.clone());
        self.chrome.show_notice(pane, notice);
        for view in self.tabs[self.current].group().shown_views().filter(|view| view.pane.number != pane) {
            let pane = view.pane.number;
            let notice = view.notice_beside().or_else(|| self.sendings.note(pane)).or_else(|| view.silence());
            self.chrome.show_notice(pane, notice.or_else(|| view.awaits.clone()));
        }
    }

    /// Whether the frame already shows what this leads to.
    fn point(&self, act: Act) -> bool {
        let (shift, ctrl, alt) = (self.modifiers.shift_key(), self.modifiers.control_key(), self.modifiers.alt_key());
        self.send_under(&Request::Pointer(Pointer { act, at: self.pointer, shift, ctrl, alt }))
    }

    fn click(&mut self, state: ElementState, button: MouseButton) {
        let button = match button {
            MouseButton::Left => Button::Left,
            MouseButton::Middle => Button::Middle,
            MouseButton::Right => Button::Right,
            _ => return,
        };
        let pressed = state == ElementState::Pressed;
        if pressed {
            self.type_in_bar(false);
            self.coming.leave(); // the user does something here, so they no longer wait
            self.show_notice();
        }
        if button == Button::Left {
            if let Some(link) = self.address.clone().filter(|_| pressed) {
                self.open_address(self.under, &link.address);
                self.opening = true;
                return;
            }
            if mem::take(&mut self.opening) {
                return;
            }
        }
        if pressed && self.held.is_empty() && self.under != self.view().pane.number {
            // As in Ghostty: with the left button it's only the way there, unless it also brought the window.
            let was_here = self.is_focused() && self.came.elapsed() > SAME;
            self.move_to(self.under, true);
            if button == Button::Left && was_here {
                return;
            }
        }
        if pressed {
            self.held.push(button);
        } else if let Some(index) = self.held.iter().position(|held| *held == button) {
            self.held.remove(index);
        } else {
            return; // it went down in another tab, which already heard that it's up
        }
        self.point(if pressed { Act::Press(button) } else { Act::Release(button) });
        self.follow_click(button, pressed);
    }

    /// While Command is down, asks the server whether the mouse is over an address.
    fn seek_address(&mut self) {
        match asks(self.modifiers, self.pointer, self.layout.cell) {
            Some(request) => {
                self.send_under(&request);
            }
            None => self.point_out(None),
        }
    }

    fn point_out(&mut self, address: Option<sofya_wire::Link>) {
        // Command may be up again when the answer comes.
        let address = address.filter(|_| keys::points(self.modifiers));
        self.chrome.show_address(self.under, address.as_ref().map(|link| link.address.as_str()));
        if address != self.address {
            self.window.set_cursor(if address.is_some() { CursorIcon::Pointer } else { CursorIcon::Text });
            self.address = address;
            self.window.request_redraw();
        }
    }

    fn fit(&mut self) {
        let scale = scale(&self.window);
        self.layout.cell = self.painter.set_font_size(self.font_size * scale);
        self.show_panel(); // it takes some of the width
        self.layout = self.layout_of(&self.tab().group().shown());
        self.chrome.surround(self.layout.clone(), self.font_size * scale);
        self.follow_carried();
        for (pane, grid) in self.grids() {
            if let Some(view) = self.view_of(pane) {
                view.fit(grid);
            }
        }
        self.aim();
        self.show_recent();
        self.place_caret();
        self.window.request_redraw();
    }

    /// Tells the system where text goes, so that emoji and the suggestions of an input method appear beside it. If the
    /// place is out of sight, the last one that was seen counts.
    fn place_caret(&mut self) {
        let caret = if let Some(caret) = self.panel.caret() {
            caret.map(|length| u32::try_from(length).unwrap_or(0))
        } else if self.is_in_bar() {
            self.chrome.search_area().map(|length| u32::try_from(length).unwrap_or(0))
        } else {
            let Some(at) = self.view().frame().caret else { return };
            caret(at, self.layout.cell, self.layout.front().origin)
        };
        if caret != self.caret {
            self.caret = caret;
            let [left, top, width, height] = caret;
            self.window.set_ime_cursor_area(PhysicalPosition::new(left, top), PhysicalSize::new(width, height));
        }
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let moved = match delta {
            MouseScrollDelta::LineDelta(across, notches) => [across.round(), whole_notches(notches) * LINES_PER_NOTCH],
            #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few hundred pixels at a time")]
            MouseScrollDelta::PixelDelta(PhysicalPosition { x, y }) => {
                let [width, height] = self.layout.cell.map(f32::from);
                [x as f32 / width, y as f32 / height]
            }
        };
        let acts: [fn(i32) -> Act; 2] = [Act::Sideways, Act::Wheel];
        let mut shows_already = false;
        for (axis, act) in acts.into_iter().enumerate() {
            self.wheel[axis] -= moved[axis];
            let whole = self.wheel[axis].trunc();
            self.wheel[axis] -= whole;
            if whole != 0.0 {
                #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few at a time")]
                let shows = self.point(act(whole as i32));
                shows_already |= shows;
            }
        }
        if shows_already {
            self.follow();
        }
    }

    fn paint(&mut self) {
        if self.hidden {
            return;
        }
        let started = Instant::now();
        let look = self.cursor_look();
        let composing = if self.is_in_terminal() { self.composing.as_str() } else { "" };
        let (group, front) = (self.tabs[self.current].group(), self.view().pane.number);
        let shown: Vec<_> = self
            .layout
            .places()
            .filter_map(|place| {
                let view = group.views.iter().find(|view| view.pane.number == place.pane)?;
                let frame = view.frame();
                let is_dim = view.is_past() || self.chrome.carried() == Some(place.pane);
                let faded = is_dim.then(|| fade(&frame));
                Some((place, frame, faded))
            })
            .collect();
        let several = shown.len() > 1;
        // Between several there's the color of the theme, and a program changes only its own.
        let of_front = || shown.first().map(|(_, frame, faded)| faded.as_ref().unwrap_or(frame).background);
        let of_theme = || settings::now().theme.colors.background;
        let background = of_front().filter(|_| !several).unwrap_or_else(of_theme);
        let of = |faded: &Option<Frame>, frame: &Frame| faded.as_ref().map_or(frame.background, |it| it.background);
        let differs = |(place, frame, faded): &(&Place, MutexGuard<'_, Frame>, Option<Frame>)| {
            self.chrome.behind(place, Some(of(faded, frame)).filter(|own| *own != background))
        };
        let behind: Vec<_> = shown.iter().map(differs).collect();
        let cards = shown.iter().zip(&behind).map(|((place, frame, faded), behind)| painter::Card {
            pane: place.pane,
            behind,
            frame: faded.as_ref().unwrap_or(frame),
            cursor: if place.pane == front { look } else { CursorLook::Idle },
            composing: if place.pane == front { composing } else { "" },
            link: self.address.as_ref().filter(|_| place.pane == self.under),
            origin: place.origin,
            area: place.block,
        });
        let cards: Vec<_> = cards.collect();
        let scene = Scene { background, cards: &cards };
        let mut turning = vec![];
        self.chrome.turn(&over(&mut self.panel, &mut self.card), &mut turning);
        self.panel.turn(self.card.marks(), &mut turning);
        self.card.turn(&mut turning);
        let over = over(&mut self.panel, &mut self.card);
        let fate = self.canvas.show(|sheet| {
            self.painter.paint(sheet, self.size, scene, [self.chrome.marks(), &over]);
        });
        let parsing = shown.iter().map(|(_, frame, _)| frame.parsing).max().unwrap_or_default();
        drop(shown);
        self.calm = Some(Instant::now() + CALM);
        self.painted = fate != Fate::Unpainted;
        if self.painted {
            self.turns = system::turn(&mut self.canvas, &turning);
        }
        self.expect(fate == Fate::Shown);
        self.look = look;
        if let Some(pace) = &mut self.pace {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let [at, parsing, painting] = [now, parsing, started.elapsed()].map(|time| time.as_secs_f64() * 1e3);
            let _ = writeln!(pace, "{at:.2} {parsing:.2} {painting:.2}");
        }
    }

    fn blinking(&self) -> bool {
        self.is_focused()
            && self.is_in_terminal()
            && !self.hidden
            && self.view().frame().cursor.is_some_and(|cursor| cursor.blinking)
    }

    fn cursor_look(&self) -> CursorLook {
        let still = self.last_key.elapsed();
        if !self.is_focused() || !self.is_in_terminal() {
            CursorLook::Idle
        } else if self.blinking() && still < RESTLESS && still.as_millis() / BLINK.as_millis() % 2 == 1 {
            CursorLook::Hidden
        } else {
            CursorLook::Active
        }
    }

    fn typed(&mut self) {
        self.chrome.hide_header();
        self.last_key = Instant::now();
        self.blink();
    }

    /// Paints only if the cursor changed. A frame at every wake would ask for the next one, forever.
    pub fn blink(&self) {
        if self.blinking() && self.cursor_look() != self.look {
            self.window.request_redraw();
        }
    }

    /// Asks for a frame with the rings of those who work a step further. That frame sets when the next step is.
    pub fn turn_rings(&mut self) {
        if !self.hidden && self.turns.take_if(|turns| *turns <= Instant::now()).is_some() {
            self.window.request_redraw();
        }
    }

    /// Sets when to try again, unless the last frame is on the screen.
    fn expect(&mut self, shown: bool) {
        self.refused = if shown { 0 } else { self.refused.saturating_add(1) };
        self.retry = (!shown).then(|| Instant::now() + RETRY * self.refused.min(10)); // it may never get there, so the pause grows
    }

    /// Shows the last frame, if it isn't on the screen yet. It's painted again only if it was never drawn: with a slow
    /// screen that would go on forever.
    pub fn retry(&mut self) {
        if self.retry.take_if(|retry| *retry <= Instant::now()).is_none() {
            return;
        }
        if self.painted {
            let shown = self.canvas.catch_up();
            self.expect(shown);
        } else {
            self.window.request_redraw();
        }
    }

    pub fn rest(&mut self) {
        if self.calm.take_if(|calm| *calm <= Instant::now()).is_some() {
            self.canvas.rest();
        }
    }

    /// When this window has something to do next, if nothing happens before.
    pub fn next_wake(&self) -> Option<Instant> {
        self.next_blink()
            .into_iter()
            .chain(self.entering.map(|(when, _)| when))
            .chain(self.calm)
            .chain(self.chrome.due())
            .chain(self.retry)
            .chain(self.turns.filter(|_| !self.hidden))
            .chain(self.answer)
            .chain(self.chrome.opens_at())
            .chain(self.remark.as_ref().map(|(_, until)| *until))
            .chain(self.glide.due())
            .chain(self.panel.due())
            .chain(self.card_due())
            .chain(self.panel_ticks())
            .chain(self.chrome.header_ticks().filter(|_| !self.hidden))
            .chain(self.sendings.due())
            .chain(self.coming.due())
            .min()
    }

    fn next_blink(&self) -> Option<Instant> {
        let still = self.last_key.elapsed();
        let blinks = u32::try_from(still.as_millis() / BLINK.as_millis()).ok()?;
        (self.blinking() && still < RESTLESS).then(|| self.last_key + BLINK * (blinks + 1))
    }
}

/// What tells a window of the app from all the others, also those that are closed.
fn new_birth() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    u64::try_from(now).unwrap_or(u64::MAX)
}

/// At least one line for each event. The system reports less than one for a wheel that turns slowly, and Ghostty
/// scrolls a line anyway.
fn whole_notches(notches: f32) -> f32 {
    if notches == 0.0 { 0.0 } else { notches.abs().max(1.0).copysign(notches) }
}

/// What to say over a pane whose server left before its shell began.
fn unbegun(complaint: &str) -> String {
    let why = complaint.lines().last().map(|line| line.strip_prefix("sofya-server: ").unwrap_or(line));
    format!(
        "its shell didn't start, and Enter here tries again{}",
        why.map_or_default(|why| format!(": {}", one_line(why)))
    )
}

/// The frame with paler colors, and without its pictures.
fn fade(frame: &Frame) -> Frame {
    let background = settings::now().theme.colors.background;
    let mut faded = frame.without_pictures();
    for cell in &mut faded.cells {
        cell.fg = mix(background, cell.fg, FADED);
        cell.bg = cell.bg.map(|color| mix(background, color, FADED));
    }
    faded
}

fn teller(proxy: &EventLoopProxy<AppEvent>) -> impl Fn(AppEvent) + Clone + Send + 'static {
    let proxy = proxy.clone();
    move |told| {
        let _ = proxy.send_event(told); // it fails when the app is gone
    }
}

/// Never zero, which nothing can be painted on.
fn pixels(size: PhysicalSize<u32>) -> [u32; 2] {
    [size.width.max(1), size.height.max(1)]
}

#[expect(clippy::cast_possible_truncation, reason = "a screen's scale is 1, 2 or something between")]
fn scale(window: &Window) -> f32 {
    window.scale_factor() as f32
}

/// Where the first cell is, in pixels, with this many tabs in the row.
pub fn origin(tabs: usize, scale: f32) -> [i16; 2] {
    #[expect(clippy::cast_possible_truncation, reason = "a few pixels")]
    let margin = (MARGIN * scale).round() as i16;
    [margin, margin + row::height(tabs, scale)]
}

fn caret(at: [u16; 2], cell: [u16; 2], origin: [i16; 2]) -> [u32; 4] {
    let along = |axis: usize| u32::from(at[axis]) * u32::from(cell[axis]) + u32::from(origin[axis].unsigned_abs());
    let [left, top] = [along(0), along(1)];
    let [width, height] = cell.map(u32::from);
    [left, top, width, height]
}

/// How many whole cells fit, at least one. The margins on the right and at the bottom are as large as the left one.
pub fn grid_size([width, height]: [u32; 2], origin: [i16; 2], cell: [u16; 2]) -> Size {
    let [left, top] = origin.map(|start| u32::from(start.unsigned_abs()));
    let fit = |length: u32, start: u32, step: u16| {
        let room = length.saturating_sub(start + left);
        u16::try_from(room / u32::from(step)).unwrap_or(u16::MAX).max(1)
    };
    Size { cols: fit(width, left, cell[0]), rows: fit(height, top, cell[1]), cell }
}

/// What to ask for the mouse here. Nothing without Command, since the server looks at the disk for this.
fn asks(modifiers: ModifiersState, pointer: [i32; 2], cell: [u16; 2]) -> Option<Request> {
    let [Ok(col), Ok(row)] = [0, 1].map(|axis| u16::try_from(pointer[axis] / i32::from(cell[axis]))) else {
        return None;
    };
    keys::points(modifiers).then_some(Request::FindAny([col, row]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_looks_for_a_path_unless_command_is_held() {
        let asked = |modifiers| asks(modifiers, [25, 45], [10, 20]);
        assert_eq!(asked(ModifiersState::SUPER | ModifiersState::CONTROL), Some(Request::FindAny([2, 2])));
        for others in [ModifiersState::empty(), ModifiersState::SHIFT, ModifiersState::ALT] {
            assert_eq!(asked(others), None, "{others:?}");
        }
        assert_eq!(asks(ModifiersState::SUPER | ModifiersState::CONTROL, [-25, 45], [10, 20]), None);
    }

    #[test]
    fn a_wheel_that_turns_slowly_turns_all_the_same() {
        assert_eq!([0.0, 0.1, -0.1, 1.0, -7.5].map(whole_notches), [0.0, 1.0, -1.0, 1.0, -7.5]);
    }

    #[test]
    fn the_grid_is_the_whole_cells_that_fit_inside_the_margin() {
        let grid = |width, height| {
            let Size { cols, rows, .. } = grid_size([width, height], [16, 16], [10, 20]);
            (cols, rows)
        };
        assert_eq!(grid(832, 512), (80, 24));
        assert_eq!(grid(831, 511), (79, 23));
        assert_eq!(grid(0, 0), (1, 1), "a window being minimized");
    }

    #[test]
    fn the_second_tab_costs_the_terminal_a_few_rows_and_the_others_nothing() {
        let rows = |tabs| grid_size([1920, 1280], origin(tabs, 2.0), [16, 32]).rows;
        assert_eq!([1, 2, 3, 20].map(rows), [39, 37, 37, 37]);
    }

    #[test]
    fn what_is_picked_goes_where_the_cursor_is() {
        assert_eq!(caret([0, 0], [10, 20], [16, 16]), [16, 16, 10, 20], "past the margin");
        assert_eq!(caret([79, 23], [10, 20], [16, 68]), [806, 528, 10, 20], "and below the tabs");
    }
}
