//! The window: takes the keyboard and the mouse, and paints the latest frame.
//!
//! It draws only when something changed. That matters beyond the CPU: a Metal driver keeps
//! hundreds of megabytes ready for an app that keeps drawing, and gives them back about a
//! second after it stops. So even the cursor stops blinking once nobody is typing.

mod panel;

use std::{
    collections::HashMap,
    fs::File,
    io::{self, LineWriter, Write},
    mem,
    ops::RangeInclusive,
    path::Path,
    slice,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sofya_panes::Pane;
use sofya_wire::{Act, Button, Frame, Notice, Pointer, Request, Size};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
    window::{CursorIcon, Fullscreen, UserAttentionType, Window, WindowId},
};

use crate::{
    Outcome,
    app::Wish,
    calls::Sign,
    chrome::{Chrome, Touch},
    coming::Coming,
    create,
    far::{self, Load},
    keys::{self, Shortcut, Side},
    link::News,
    memory,
    naming::{Fared, Naming},
    notice,
    open::open,
    painter::{CursorLook, Gpu, Painter, Scene},
    panel::Panel,
    prefix::{Command, Prefix, Press, Step},
    question::confirm_paste,
    quit::{self, end_one},
    row,
    saved::{Area, Closed, SavedTab, SavedWindow},
    sending::{self, Sendings, Way},
    sessions::{SpawnRequest, add_window, host},
    settings,
    shells::Shells,
    still::{Rows, Target},
    system::{self, Canvas, FORMAT, Fate, Piece},
    tab::{AppEvent, Tab, one_line},
    theme::mix,
    view::{NAME, View},
};

pub const SIZE: LogicalSize<f64> = LogicalSize::new(960.0, 640.0);
/// Of the letters, in logical pixels, when the settings don't say.
pub const FONT_SIZE: f32 = 13.0;
pub const FONT_SIZES: RangeInclusive<f32> = 4.0..=100.0;
/// Around the text, in logical pixels.
const MARGIN: f32 = 8.0;
/// How far a new window is from the last, in logical pixels.
const STEP: f64 = 30.0;
const BLINK: Duration = Duration::from_millis(600);
/// How long the cursor blinks after the last key.
const RESTLESS: Duration = Duration::from_secs(10);
const LINES_PER_NOTCH: f32 = 3.0;
/// After the last frame, until the memory for the next ones goes. Longer than a blink.
const CALM: Duration = Duration::from_secs(2);
/// Between a frame that couldn't be shown and the next try.
const RETRY: Duration = Duration::from_millis(10);
/// How long until the list may be free again.
const LATER: Duration = Duration::from_millis(100);
/// Longer than macOS takes to fill the screen with a window.
const ENTRY: Duration = Duration::from_secs(1);
/// Enough for a few windows, one after the other.
const ENTRIES: u32 = 20;
/// How much is left of the colors of a screen that another window has.
const FADED: f32 = 0.45;

/// Whether the window has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    /// It never did. Until then nobody is called: what rings as a window opens may be old news, as
    /// when tmux tells of the bells that it has.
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
    /// In nanoseconds since 1970: no other window has it, not even one of another day. One that
    /// takes up the tabs of another goes by its.
    pub born: u64,
    window: Arc<Window>,
    chrome: Chrome,
    canvas: Canvas,
    /// When the canvas may rest, if nothing is painted before.
    calm: Option<Instant>,
    /// When to try again to show the last change, and how many times in a row it couldn't be.
    retry: Option<Instant>,
    /// When to write down that somebody is here, if that's still to do.
    visit: Option<Instant>,
    refused: u32,
    /// The last change is at least on a sheet.
    painted: bool,
    /// The cursor's, in the last frame.
    look: CursorLook,
    /// Of the canvas, in pixels.
    size: [u32; 2],
    /// What all the tabs draw with.
    painter: Painter,
    proxy: EventLoopProxy<AppEvent>,
    list: Shells,
    /// The name of this Mac.
    host: String,
    /// Never empty, but when the last one closes: then the window goes too.
    tabs: Vec<Tab>,
    /// The one that shows, and has the keyboard and the mouse.
    current: usize,
    /// Of the terminal, without the line for the windows of a session if they have one.
    grid: Size,
    prefix: Prefix,
    coming: Coming,
    sendings: Sendings,
    /// This key did something here as it went down, and no program hears that it's up.
    spent: Option<PhysicalKey>,
    naming: Option<Naming>,
    panel: Panel,
    /// What's kept for the next time isn't how things are.
    pub stale: bool,
    font_size: f32,
    modifiers: ModifiersState,
    option: Side,
    focus: Focus,
    /// Nobody can see it, so nothing is drawn.
    hidden: bool,
    /// Where it was before it took the whole screen, or is.
    area: Option<Area>,
    /// While it goes back to full screen: when to see whether it did, and how often it tried.
    entering: Option<(Instant, u32)>,
    last_key: Instant,
    /// When its user last did something in it, or went to what it shows.
    touched: Instant,
    /// The windows that got an Enter from its user, until the app takes them.
    given: Vec<u32>,
    /// Those that they had in front of them, and left. The same.
    left: Vec<u32>,
    /// What programs have to say to its user. The same.
    notices: Vec<notice::Notice>,
    signs: HashMap<u32, Sign>,
    composing: String,
    pace: Option<LineWriter<File>>,
    /// The part of a column and of a line the wheel has moved so far.
    wheel: [f32; 2],
    /// Where the mouse is, in pixels from the first cell.
    pointer: [i32; 2],
    /// The buttons that went down in the tab that shows.
    held: Vec<Button>,
    /// The address under it, while Command is down.
    address: Option<sofya_wire::Link>,
    /// Where the system was told that text goes: its corner and its size, in pixels.
    caret: [u32; 4],
    /// The button that's down opened an address, and the server knows nothing of it.
    opening: bool,
}

impl TerminalWindow {
    /// Opens a window with these tabs, of which there's one at least, placed and sized as `saved` says.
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

        let gpu = match gpu {
            Some(gpu) => gpu,
            None => gpu.insert(Gpu::new()?),
        };
        let mut canvas = system::canvas(&window, gpu).ok_or("no way to draw here")?;
        let size = pixels(window.inner_size());
        canvas.resize(size);

        let scale = scale(&window);
        let painter = Painter::new(gpu, FORMAT, font_size * scale);
        let born = match saved.born {
            0 => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
                u64::try_from(now).unwrap_or(u64::MAX)
            }
            born => born,
        };
        let focused = window.has_focus();
        let now = Instant::now();
        let (tell, id) = (teller(proxy), window.id());
        let mut opened = Self {
            born,
            chrome: Chrome::new(Arc::clone(&window), move |pieces| tell(AppEvent::Dropped(id, pieces))),
            window,
            canvas,
            calm: None,
            retry: None,
            visit: None,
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
            grid: Size { cols: 1, rows: 1, cell: [1; 2] },
            prefix: Prefix::default(),
            coming: Coming::default(),
            sendings: Sendings::default(),
            spent: None,
            naming: None,
            panel: Panel::default(),
            stale: true,
            font_size,
            modifiers: ModifiersState::empty(),
            option: Side::Left,
            focus: if focused { Focus::Here } else { Focus::New },
            hidden: false,
            area: None,
            entering: saved.full_screen.then_some((now, 0)),
            last_key: now,
            touched: now,
            given: vec![],
            left: vec![],
            notices: vec![],
            signs: HashMap::new(),
            composing: String::new(),
            pace: None,
            wheel: [0.0; 2],
            pointer: [0; 2],
            held: vec![],
            address: None,
            caret: [0; 4],
            opening: false,
        };
        let tell = teller(proxy);
        opened.tabs.iter_mut().for_each(|tab| tab.listen(list, tell.clone()));
        if saved.pinned {
            // Without the keyboard: nobody has just asked for it.
            opened.open_panel([true, false]);
        }
        opened.enter(true);
        opened.area = opened.own_area();
        // Only now, or it would have no other size to go back to.
        opened.enter_full_screen();
        Ok(opened)
    }

    /// Logs each frame from now on.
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

    /// The one that shows.
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.current]
    }

    /// The window of its session that shows.
    pub fn view(&self) -> &View {
        self.tab().view()
    }

    fn view_mut(&mut self) -> &mut View {
        self.tabs[self.current].view_mut()
    }

    /// Where the first cell is.
    fn origin(&self) -> [i16; 2] {
        origin(self.chrome.in_row(), scale(&self.window))
    }

    fn send(&self, request: &Request) {
        self.view().send(request);
    }

    /// The same, for what is typed: a window that is about to begin on another machine gets it, or this one does after what
    /// is on its way there.
    fn give(&mut self, request: Request) {
        let pane = self.view().pane.number;
        if self.coming.takes(pane) {
            self.coming.hold(request);
        } else if let Some(request) = self.sendings.hold(pane, request) {
            self.note_enter(&request);
            self.send(&request);
            self.show_notice(); // what went wrong before was read
        }
    }

    /// Pastes these, which may have to go to another machine first: nothing there could open a file of this one.
    fn give_pieces(&mut self, pieces: Vec<Piece>) {
        match sending::loads(&pieces).filter(|_| far::machine_of(self.view().pane.number).is_some()) {
            Some(loads) => self.send_there(pieces, loads),
            None => self.give(Request::Paste(system::typed(&pieces))),
        }
    }

    /// Has the machine of the window that shows get these, and pastes there where they are once it has them.
    fn send_there(&mut self, pieces: Vec<Piece>, loads: Vec<Load>) {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        let view = self.view();
        if view.notice().is_some() {
            return; // as for what's typed
        }
        let (pane, host) = (view.pane.number, view.host().unwrap_or_default());
        let (id, tell) = (COUNT.fetch_add(1, Ordering::Relaxed), teller(&self.proxy));
        let names = [sending::name(&loads), host.to_owned()];
        if self.coming.takes(pane) {
            self.sendings.refuse(pane, &names, "the new window isn't there yet");
        } else {
            match self.list.send_files(pane, loads, move |how| tell(AppEvent::Sent(id, how))) {
                Ok(courier) => self.sendings.begin(id, pane, names, pieces, courier),
                Err(why) => self.sendings.refuse(pane, &names, &why.to_string()),
            }
        }
        self.show_notice();
    }

    /// Whether what has this number is on its way from here.
    pub fn waits_for(&self, id: u64) -> bool {
        self.sendings.has(id)
    }

    /// It's there, or it won't be.
    pub fn take_sent(&mut self, id: u64, how: Result<Vec<String>, String>) {
        self.sendings.end(id, how);
        self.follow_sendings();
    }

    fn view_of(&mut self, pane: u32) -> Option<&mut View> {
        self.tabs.iter_mut().flat_map(|tab| &mut tab.views).find(|view| view.pane.number == pane)
    }

    /// Does what's due for what is on its way: gives windows what they waited for, and shows how much has gone.
    pub fn follow_sendings(&mut self) {
        if self.sendings.is_empty() {
            return;
        }
        for pane in self.sendings.look() {
            if let Some(view) = self.view_of(pane) {
                view.ask();
            }
        }
        let views: Vec<_> = self.tabs.iter().flat_map(|tab| &tab.views).collect();
        let free = self
            .sendings
            .go_on(|pane| views.iter().find(|view| view.pane.number == pane).map_or(Way::Gone, |view| view.way()));
        for (view, requests) in free.iter().filter_map(|(pane, requests)| {
            views.iter().find(|view| view.pane.number == *pane).map(|view| (view, requests))
        }) {
            for request in requests {
                view.send(request);
                if keys::is_enter(request) {
                    self.given.push(view.pane.number); // it's theirs, though it waited
                }
            }
        }
        self.show_notice();
    }

    /// What comes of an Enter is for whoever pressed it: see `calls.rs`.
    fn note_enter(&mut self, request: &Request) {
        if keys::is_enter(request) {
            self.given.push(self.view().pane.number);
        }
    }

    pub fn take_given(&mut self) -> Vec<u32> {
        mem::take(&mut self.given)
    }

    pub fn take_notices(&mut self) -> Vec<notice::Notice> {
        mem::take(&mut self.notices)
    }

    pub fn take_left(&mut self) -> Vec<u32> {
        mem::take(&mut self.left)
    }

    fn note_leaving(&mut self) {
        self.left.extend(self.eyes().map(|(pane, _)| pane));
    }

    /// The window that somebody has in front of them, and when they last did something here. None if they're elsewhere.
    pub fn eyes(&self) -> Option<(u32, Instant)> {
        (self.is_focused() && !self.hidden && !self.is_empty()).then(|| (self.view().pane.number, self.touched))
    }

    /// Shows what agents do, in the windows where there's something to say of that.
    pub fn show_signs(&mut self, signs: &HashMap<u32, Sign>) {
        if self.signs != *signs && !self.is_empty() {
            self.signs.clone_from(signs);
            self.name(false);
        }
    }

    /// The window that shows needs no bell while its user is there.
    fn clear_bell(&mut self) {
        let focused = self.is_focused();
        let rang = focused && mem::take(&mut self.view_mut().rang);
        if rang || self.signs.contains_key(&self.view().pane.number) {
            self.name(false);
        }
    }

    /// The icon in the Dock jumps once, unless a window of ours has the keyboard.
    pub fn jump(&self) {
        self.window.request_user_attention(Some(UserAttentionType::Informational));
    }

    /// Its user asked another machine for a window, and types for it from now on.
    pub fn expect_window(&mut self, order: u64) {
        self.coming.expect(order, self.view().pane.number);
    }

    /// What was typed for the window of this order, if it was asked for here.
    pub fn end_wait(&mut self, order: u64) -> Option<Vec<Request>> {
        self.coming.end(order)
    }

    /// The window that shows is that one, and this is for it.
    pub fn take_typed(&mut self, typed: &[Request]) {
        self.coming.go_on(self.view().pane.number);
        for request in typed {
            self.note_enter(request);
            self.send(request);
        }
    }

    fn is_focused(&self) -> bool {
        self.focus == Focus::Here
    }

    pub fn tabs(&self) -> slice::Iter<'_, Tab> {
        self.tabs.iter()
    }

    pub fn tabs_mut(&mut self) -> slice::IterMut<'_, Tab> {
        self.tabs.iter_mut()
    }

    /// Its last tab was closed, and it should go too.
    pub const fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// What a new tab or window begins with: a shell in the folder of the one that shows.
    pub fn spawn_request(&self) -> SpawnRequest {
        SpawnRequest { folder: self.list.folder_in_sight(&self.view().pane), ..SpawnRequest::default() }
    }

    /// Where a new tab goes: beside the one that shows.
    pub const fn next(&self) -> usize {
        self.current + 1
    }

    /// Brings it to the front, and the app with it. False while it's on its way out of the Dock: it
    /// has to be asked again once it's there.
    pub fn raise(&self) -> bool {
        self.window.set_minimized(false);
        self.window.focus_window(); // winit does nothing while it's minimized
        self.window.is_minimized() != Some(true)
    }

    /// Where a tab goes that had these panes at its left: after the last of them that is here, whatever came
    /// or went meanwhile.
    pub fn after(&self, left: &[u32]) -> usize {
        let beside = self.tabs.iter().rposition(|tab| left.iter().any(|pane| tab.has(*pane)));
        beside.map_or(0, |index| index + 1)
    }

    /// Shows another tab, at this place.
    pub fn add(&mut self, mut tab: Tab, place: usize) {
        self.let_go();
        tab.listen(&self.list, teller(&self.proxy));
        self.current = place.min(self.tabs.len());
        self.tabs.insert(self.current, tab);
        self.enter(true);
    }

    /// Has the tab with this pane show the session of another, in its place. False if there's no such tab here.
    pub fn turn(&mut self, pane: u32, other: Tab) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.has(pane)) else { return false };
        self.let_go();
        self.current = index;
        self.tabs[index].turn_to(other);
        self.tabs[index].listen(&self.list, teller(&self.proxy));
        self.enter(true);
        true
    }

    /// Brings a tab to the front.
    fn show(&mut self, index: usize) {
        if index != self.current {
            self.let_go();
            self.current = index;
            self.enter(true);
        }
    }

    /// Brings a window of the session to the front.
    fn show_view(&mut self, index: usize) {
        if index != self.tab().front {
            self.let_go();
            self.tabs[self.current].front = index;
            self.enter(true);
        }
    }

    /// Shows this pane, if it's here.
    pub fn go_to(&mut self, pane: u32) -> bool {
        let Some(tab) = self.tabs.iter().position(|tab| tab.has(pane)) else { return false };
        self.show(tab);
        let view = self.tab().views.iter().position(|view| view.pane.number == pane);
        self.show_view(view.unwrap_or(0));
        true
    }

    /// Puts the tab that shows in another place of the row: after the last of these that is here.
    fn move_after(&mut self, left: &[u64]) {
        let tab = self.tabs.remove(self.current);
        let place = self.tabs.iter().rposition(|tab| left.contains(&tab.id)).map_or(0, |index| index + 1);
        self.tabs.insert(place, tab);
        self.current = place;
        self.name(true);
        self.stale = true;
    }

    /// Leaves what shows as if the window had lost the keyboard and the mouse.
    fn let_go(&mut self) {
        self.leave_bar();
        for button in mem::take(&mut self.held) {
            self.point(Act::Release(button));
        }
        self.note_leaving();
        if self.is_focused() {
            self.send(&Request::Focus(false));
        }
        self.view_mut().detach();
        self.naming = None;
    }

    /// What there is to do in a window of a session that begins to show. One that sleeps wakes when its user
    /// went there, and not when they only came to it because another ended.
    fn enter(&mut self, wakes: bool) {
        self.held.clear();
        self.name(true); // it may have another row of tabs, and so another room
        self.fit();
        let (list, tell, grid, focused) = (self.list.clone(), teller(&self.proxy), self.grid, self.is_focused());
        let view = self.view_mut();
        if wakes {
            view.wake(&list, move |id, news| tell(AppEvent::Link(id, news)));
        }
        view.attach(grid);
        view.learn(&list);
        if view.is_awake() && focused {
            view.send(&Request::Focus(true));
        }
        view.rang &= !focused;
        self.visit = Some(Instant::now());
        self.note_visit();
        self.wheel = [0.0; 2];
        self.last_key = Instant::now(); // so that the cursor shows at once
        self.touched = self.last_key;
        self.stale = true;
        self.point_out(None);
        self.follow();
        self.name(true);
    }

    /// Writes down that somebody is in the window that shows, if it's time. While another program changes the
    /// list there's another time: nobody waits for this one.
    pub fn note_visit(&mut self) {
        if self.visit.take_if(|visit| *visit <= Instant::now()).is_none() || !self.view().is_awake() {
            return;
        }
        match self.list.without_waiting().visit(self.view().pane.number) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => self.visit = Some(Instant::now() + LATER),
            Err(error) => eprintln!("that somebody was here is not written down: {error}"),
            Ok(()) => {}
        }
    }

    /// Shows the names, each where it belongs. `asked` tells whether its user did what changed them.
    fn name(&mut self, asked: bool) {
        let title = self.tab().label(&self.host);
        self.window.set_title(&if self.view().rang { format!("{title} 🔔") } else { title });
        let named = Some(self.tab()).filter(|tab| !tab.is_plain());
        let here = self.eyes().map(|(pane, _)| pane);
        let calls = |view: &View| {
            let pane = view.pane.number;
            Some(pane) != here && self.signs.get(&pane).is_some_and(|sign| sign.calls())
        };
        let tab = |tab: &Tab| {
            let target = tab.target(&self.host);
            Target { rang: target.rang || tab.views.iter().any(calls), ..target }
        };
        let window = |view: &View| {
            let target = view.target();
            Target { rang: target.rang || calls(view), ..target }
        };
        let rows = Rows {
            tabs: self.tabs.iter().map(tab).collect(),
            tab: self.tab().id,
            session: named.map_or_default(|tab| far::name(&tab.session).into()),
            windows: named.map_or_default(|tab| tab.views.iter().map(window).collect()),
            window: self.view().pane.number.into(),
        };
        if self.chrome.name(rows, asked) {
            self.fit();
        }
        self.tell_panel(asked);
    }

    /// Changes in the rows what waited for the mouse to be still.
    pub fn settle(&mut self) {
        if self.chrome.settle() {
            self.fit();
        }
    }

    /// Takes the list as it is by now: windows that began or ended, and other names. Those whose shell ended
    /// go. A tab with no window left shows what `back` says, or goes too.
    pub fn sync(&mut self, panes: &[Pane], asked: bool, mut back: impl FnMut(&Tab) -> Option<SavedTab>) {
        let front = self.tabs.get(self.current).map(|tab| tab.id);
        let saved = self.saved();
        let mut stays = true;
        for tab in &mut self.tabs {
            let same = tab.follow(panes, |pane| self.list.is_damaged(pane));
            if tab.views.is_empty()
                && let Some(other) = back(tab).and_then(|other| Tab::new(&other, panes))
            {
                tab.turn_to(other);
            }
            tab.listen(&self.list, teller(&self.proxy));
            stays &= same || Some(tab.id) != front;
        }
        let before = self.tabs[..self.current.min(self.tabs.len())].iter().filter(|tab| tab.views.is_empty()).count();
        self.tabs.retain(|tab| !tab.views.is_empty());
        self.current = (self.current - before).min(self.tabs.len().saturating_sub(1));
        self.stale |= self.saved() != saved;
        if self.tabs.is_empty() {
            return;
        }
        self.follow_sendings(); // one of them may be over
        self.list_in_panel(panes);
        if stays && front == Some(self.tab().id) {
            self.name(asked);
            self.follow(); // what it says over a window may be something else
        } else {
            self.naming = None;
            self.enter(false);
        }
    }

    /// Opens another window in the session that shows, in the same folder.
    pub fn open_window(&mut self) -> Outcome<()> {
        let folder = self.list.folder_in_sight(&self.view().pane);
        let pane = add_window(self.list.here(), &self.tab().session, folder)?;
        // Before the row takes a line. A shell that hears of it draws its prompt again, and out of sight that
        // is something new.
        self.let_go();
        self.sync(&self.list.read()?, true, |_| None);
        if !self.go_to(pane.number) && !self.is_empty() {
            self.enter(false); // somebody ended it already
        }
        Ok(())
    }

    /// Puts the window of the session that shows to sleep, or ends it, if its user doesn't mind. One that
    /// ended leaves with the next `sync`. True if it sleeps.
    pub fn end_window(&mut self, fate: quit::Fate) -> Outcome<bool> {
        let pane = self.view().pane.number;
        let tell = teller(&self.proxy);
        end_one(self.list.here(), pane, fate, move |process| tell(AppEvent::Sure { pane, process, fate }))?;
        let sleeps = fate == quit::Fate::Sleep && !self.list.is_awake(pane);
        if sleeps {
            self.view_mut().end(None);
            self.enter(false);
        }
        Ok(sleeps)
    }

    /// Shows what its user has just changed in the list.
    fn catch_up(&mut self) {
        match self.list.read() {
            // With nothing left here it's for the app, which lets go of the window too.
            Ok(panes) if panes.iter().any(|pane| self.tabs.iter().any(|tab| tab.has(pane.number))) => {
                self.sync(&panes, true, |_| None);
            }
            Ok(_) => {}
            Err(error) => eprintln!("the list can't be read: {error}"),
        }
    }

    /// Has the window that shows change places with this one of its session.
    fn swap(&mut self, other: Option<usize>) {
        let Some(other) = other.and_then(|index| self.tab().views.get(index)) else { return };
        let moved = self.list.swap(self.view().pane.number, other.pane.number);
        self.show_order(moved);
    }

    fn show_order(&mut self, moved: io::Result<()>) {
        match moved {
            Ok(()) => self.catch_up(),
            // A mouse that goes on asks again.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => eprintln!("the window stays in its place: {error}"),
        }
    }

    /// Closes the tab that shows, whose windows go on, and returns how to bring it back.
    pub fn close(&mut self) -> Closed {
        let window = SavedWindow { front: 0, tabs: vec![self.tab().closed(&self.list)], ..self.saved() };
        let left = self.tabs[..self.current].iter().flat_map(|tab| &tab.views).map(|view| view.pane.number).collect();
        self.let_go();
        self.tabs.remove(self.current);
        self.stale = true;
        if !self.tabs.is_empty() {
            self.current = self.current.min(self.tabs.len() - 1);
            self.enter(false);
        }
        Closed { window, left }
    }

    /// The same, with all of them.
    pub fn close_all(&mut self) -> Closed {
        let tabs = self.tabs.iter().map(|tab| tab.closed(&self.list)).collect();
        let window = SavedWindow { tabs, ..self.saved() };
        self.let_go();
        self.tabs.clear();
        Closed { window, left: vec![] }
    }

    /// How it is, for the next one that shows these tabs.
    pub fn saved(&self) -> SavedWindow {
        SavedWindow {
            born: self.born,
            area: self.area,
            full_screen: self.entering.is_some() || self.window.fullscreen().is_some(),
            pinned: self.panel.is_pinned(),
            front: self.current,
            tabs: self.tabs.iter().map(Tab::saved).collect(),
        }
    }

    /// None in full screen, where it's the screen's and not its own.
    fn own_area(&self) -> Option<Area> {
        let (position, size) = system::area(&self.window).filter(|_| self.window.fullscreen().is_none())?;
        Some(Area::new(position, size))
    }

    /// The same size and a little to the right and below, not to hide this one.
    pub fn area_beside(&self) -> Option<Area> {
        let area = self.own_area()?;
        let step = LogicalPosition::new(STEP, STEP).to_physical::<i32>(self.window.scale_factor());
        Some(Area { x: area.x + step.x, y: area.y + step.y, ..area })
    }

    /// macOS takes one window there at a time, and refuses the others: they ask again.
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

    /// What came through this link. Gives it back if it isn't of anything here.
    pub fn hear(&mut self, link: u64, news: News) -> Option<News> {
        let find = |tab: &Tab| tab.views.iter().position(|view| view.hears(link));
        let found = self.tabs.iter().enumerate().find_map(|(index, tab)| Some([index, find(tab)?]));
        let Some(at @ [tab, index]) = found else {
            let left = self.panel.hear(link, news);
            if left.is_none() {
                self.tell_panel(false);
            }
            return left;
        };
        let shows = tab == self.current && index == self.tab().front;
        let here = shows && self.is_focused();
        let view = &mut self.tabs[tab].views[index];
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
                self.name(false);
            }
            News::Alternate(alternate) => view.alternate = Some(alternate),
            News::Taken => {
                view.lose();
                self.follow();
            }
            News::Cut(said) => {
                view.lose_way(said);
                // Something else may be the matter than the way, and it's back at once.
                self.list.hurry(view.pane.number);
                self.name(false);
                self.follow();
            }
            News::Over(result) => {
                view.end(result.err().map(|error| one_line(&error)));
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
            News::Notice(notice) if !here => self.pass_on(at, &notice),
            News::Risky(text) => {
                let (tell, allowed) = (teller(&self.proxy), News::Allowed(text.clone()));
                if confirm_paste(&text, move || tell(AppEvent::Link(link, allowed))) {
                    view.send(&Request::PasteAnyway(text));
                }
            }
            News::Allowed(text) => view.send(&Request::PasteAnyway(text)),
            News::Selected(text) if shows => {
                view.search_for(&text);
                self.show_bar();
            }
            News::Found(link) if shows => self.point_out(link),
            News::Copied(text) => {
                if !system::copy(&text) {
                    eprintln!("the clipboard didn't take what was copied");
                }
            }
            // The last is for the app.
            News::Bell | News::Notice(_) | News::Selected(_) | News::Found(_) | News::Asks { .. } => {}
        }
        self.follow_sendings();
        None
    }

    /// Has the system tell the user what the program in this window of this tab says.
    fn pass_on(&mut self, [tab, index]: [usize; 2], notice: &Notice) {
        let [title, body] = [&notice.title, &notice.body].map(|text| one_line(text));
        let what = format!("{title}\n{body}");
        let is_plain = self.tabs[tab].is_plain();
        let Tab { session, views, .. } = &mut self.tabs[tab];
        let view = &mut views[index];
        if self.focus == Focus::New || !view.limiter.may_say(&what, Instant::now()) {
            return;
        }
        let place = if is_plain { view.place() } else { format!("{} · {}", far::name(session), view.label()) };
        let own = view.own_title().unwrap_or(&place);
        // Which window it was says more than nothing, and is said once.
        let (title, own) = if title.is_empty() || title == own { (own, "") } else { (title.as_str(), own) };
        let (title, subtitle) = (title.to_owned(), own.to_owned());
        self.notices.push(notice::Notice { pane: view.pane.number, title, subtitle, body, calls: false });
    }

    /// What was dragged into the window is for whoever has the keyboard.
    pub fn take_dropped(&mut self, pieces: Vec<Piece>) {
        if self.panel.is_typing() {
            self.panel.insert(&system::typed(&pieces));
            self.show_panel();
        } else {
            self.give_pieces(pieces);
        }
    }

    /// The same, for what's in the clipboard. A picture alone is of use only to another machine: here whoever wants it
    /// reads the same clipboard.
    fn paste(&mut self) {
        let pieces = system::copied();
        if pieces.is_empty() {
            let is_there = self.is_in_terminal() && far::machine_of(self.view().pane.number).is_some();
            if let Some(picture) = is_there.then(system::copied_picture).flatten() {
                self.send_there(vec![], vec![Load::Picture(picture)]);
            }
        } else if self.is_in_bar() {
            self.insert_in_bar(&system::typed(&pieces));
        } else {
            self.take_dropped(pieces);
        }
    }

    /// Whether this key is for what goes to another machine: Control V, where a program there would look for a picture in the
    /// clipboard of that machine, and Escape, as long as there's something to give up on. Control C gives up on all of it, and
    /// goes there as always.
    fn is_for_sending(&mut self, event: &KeyEvent) -> bool {
        let (pane, modifiers) = (self.view().pane.number, self.modifiers);
        if modifiers.is_empty() && event.logical_key == Key::Named(NamedKey::Escape) {
            let gave_up = self.sendings.give_up(pane);
            self.follow_sendings();
            return gave_up;
        }
        if modifiers != ModifiersState::CONTROL {
            return false;
        }
        match event.key_without_modifiers().as_ref() {
            Key::Character("c") => {
                self.sendings.forget(pane);
                false
            }
            Key::Character("v") if self.view().seeks_pictures_there() => {
                let pieces = system::copied();
                // A file that is no picture may come with one of its icon.
                let picture = || sending::loads(&pieces).is_none().then(system::copied_picture).flatten();
                if let Some(loads) = sending::pictures(&pieces) {
                    self.send_there(pieces, loads);
                } else if let Some(picture) = picture() {
                    self.send_there(vec![], vec![Load::Picture(picture)]);
                } else {
                    return false; // it says itself that there's none
                }
                true
            }
            _ => false,
        }
    }

    pub fn handle(&mut self, event: WindowEvent) -> Option<Wish> {
        self.touched = if is_by_hand(&event) { Instant::now() } else { self.touched };
        let touch = self.chrome.touch(&event);
        if matches!(event, WindowEvent::MouseInput { state: ElementState::Pressed, .. }) {
            self.begin_click(touch == Touch::Panel);
        }
        match touch {
            Touch::Through | Touch::Away => {}
            Touch::Taken => self.point_out(None),
            // One that has ended since it was painted is no other one.
            Touch::Tab(id) => {
                if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                    self.show(index);
                }
            }
            Touch::Move(ref left) => self.move_after(left),
            Touch::Window(pane) => {
                if let Ok(pane) = pane.try_into() {
                    self.go_to(pane);
                }
            }
            Touch::MoveWindow { window, ref left } => {
                let left: Vec<_> = left.iter().filter_map(|pane| u32::try_from(*pane).ok()).collect();
                if let Ok(pane) = window.try_into() {
                    let moved = self.list.without_waiting().move_after(pane, &left);
                    self.show_order(moved);
                }
            }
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
            // After a change of scale too, as when it moves to another display: winit says so first,
            // with the size still to come, and a program would be told of one that never was.
            WindowEvent::Resized(size) => {
                self.size = pixels(size);
                self.canvas.resize(self.size);
                self.fit();
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.note_leaving();
                    self.stale = true; // where it is, too: it may crash later
                    self.wait_for_key(false);
                }
                self.focus = if focused { Focus::Here } else { self.focus.lost() };
                self.clear_bell();
                self.last_key = Instant::now();
                self.send(&Request::Focus(focused));
                self.window.request_redraw();
            }
            WindowEvent::Occluded(hidden) => {
                self.hidden = hidden;
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.option = Side::of(modifiers);
                self.seek_address();
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => return self.press(&event),
            WindowEvent::Ime(Ime::Commit(text)) => self.type_text(text),
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                self.composing = text;
                if self.panel.is_typing() {
                    self.panel.compose(&self.composing);
                    self.place_caret();
                }
                self.show_bar();
                self.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            WindowEvent::CursorMoved { position: PhysicalPosition { x, y }, .. } => {
                self.leave_rows();
                let [left, top] = self.origin().map(f64::from);
                #[expect(clippy::cast_possible_truncation, reason = "a screen has a few thousand pixels")]
                let pointer = [x - left, y - top].map(|at| at.floor() as i32);
                self.window.set_cursor_visible(true);
                // winit says where it is with each click too.
                if mem::replace(&mut self.pointer, pointer) != pointer {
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

    /// A button went down, wherever it is.
    fn begin_click(&mut self, in_panel: bool) {
        self.wait_for_key(false);
        if !in_panel {
            self.leave_panel();
        }
    }

    /// From an input method, or from the list of emoji.
    fn type_text(&mut self, text: String) {
        self.composing.clear();
        self.typed();
        if self.panel.is_typing() {
            self.panel.compose("");
            self.panel.insert(&text);
            self.show_panel();
        } else if self.is_in_bar() {
            self.insert_in_bar(&text);
        } else if self.view().notice().is_none() {
            self.give(Request::Text(text));
        }
    }

    fn press(&mut self, event: &KeyEvent) -> Option<Wish> {
        let pressed = event.state == ElementState::Pressed;
        if !self.is_in_bar() {
            let key = event.key_without_modifiers();
            let press = Press {
                physical: event.physical_key,
                key: &key,
                text: event.text.as_deref(),
                modifiers: self.modifiers,
                state: event.state,
                repeat: event.repeat,
            };
            let in_panel = self.panel.is_typing();
            let is_through = self.view().takes_control_b() && !self.coming.takes(self.view().pane.number);
            let step = self.prefix.press(press, !in_panel && is_through);
            self.chrome.show_waiting(self.prefix.is_waiting());
            match step {
                Step::Through => {}
                Step::Taken => return None,
                // The others are for the window that shows, which its user may take for the one in the panel.
                Step::Do(command) if in_panel && command != Command::Panel => return None,
                Step::Do(command) => return self.command(command),
            }
        }
        if self.panel.swallows(event) {
            return None;
        }
        let shortcut = keys::shortcut(event, self.modifiers);
        if pressed && self.panel.is_typing() {
            let wish = self.panel.press(event, keys::as_on_a_mac(self.modifiers), shortcut);
            return self.grant(wish);
        }
        if pressed && matches!(shortcut, Some(Shortcut::Panel | Shortcut::Pin)) {
            self.panel.hold(event.physical_key);
        }
        // Those that type are for a shell.
        let shortcut = shortcut.filter(|one| !(self.is_in_bar() && matches!(one, Shortcut::Type(_))));
        if let Some(shortcut) = shortcut {
            // Held a little long, it would send the same file over and over.
            let is_again = event.repeat && shortcut == Shortcut::Paste && self.view().host().is_some();
            if pressed && !is_again {
                return self.obey(shortcut);
            }
        } else if self.is_in_bar() {
            if pressed {
                self.press_in_bar(event);
            }
        } else if self.view().notice().is_some() {
            if pressed && !event.repeat && event.logical_key == Key::Named(NamedKey::Enter) {
                self.enter(true);
            }
        } else if self.spent == Some(event.physical_key) && (!pressed || event.repeat) {
            self.spent = self.spent.filter(|_| pressed);
        } else if pressed && !event.repeat && self.is_for_sending(event) {
            self.spent = Some(event.physical_key);
        } else {
            self.spent.take_if(|spent| *spent == event.physical_key); // nobody said that it was up
            let request = keys::translate(event, self.modifiers, self.option);
            // Command is for the mouse too.
            if pressed && matches!(request, Request::Key(_)) {
                self.typed();
                self.window.set_cursor_visible(false); // until the mouse moves
            }
            self.give(request);
        }
        None
    }

    /// Gives up on the key after Control B, if it waits for one.
    fn wait_for_key(&mut self, waits: bool) {
        if !waits {
            self.prefix.give_up();
        }
        self.chrome.show_waiting(waits);
    }

    /// Does what a key after Control B is for.
    fn command(&mut self, command: Command) -> Option<Wish> {
        let Tab { views, front, .. } = self.tab();
        let (count, front) = (views.len(), *front);
        match command {
            Command::Open => return Some(Wish::OpenWindow),
            Command::Sleep => return Some(Wish::Sleep),
            Command::End => return Some(Wish::End),
            Command::Go(number) if number <= count => self.show_view(number - 1),
            Command::Go(_) => {}
            Command::Next => self.show_view((front + 1) % count),
            Command::Previous => self.show_view(front.checked_sub(1).unwrap_or(count - 1)),
            Command::Last => self.show_view(self.tab().last()),
            Command::LastSession => return Some(Wish::GoBack),
            Command::Leave => return Some(Wish::Leave),
            Command::MoveLeft => self.swap(front.checked_sub(1)),
            Command::MoveRight => self.swap(Some(front + 1)),
            Command::NameWindow => self.begin_naming(false),
            Command::NameSession => self.begin_naming(true),
            Command::Panel => self.toggle_panel(),
        }
        None
    }

    fn begin_naming(&mut self, session: bool) {
        self.naming = Some(Naming::begin(session, self.tab()));
        self.show_bar();
        self.window.request_redraw(); // the cursor of the terminal tells which has the keyboard
    }

    fn obey(&mut self, shortcut: Shortcut) -> Option<Wish> {
        match shortcut {
            Shortcut::Open => return Some(Wish::Open),
            Shortcut::OpenTab => return Some(Wish::OpenTab),
            Shortcut::Reopen => return Some(Wish::Reopen),
            Shortcut::Close => return Some(Wish::Close),
            Shortcut::CloseAll => return Some(Wish::CloseAll),
            Shortcut::End => return Some(Wish::End),
            Shortcut::Reload => return Some(Wish::Reload),
            Shortcut::Tab(index) => self.show(index.min(self.tabs.len() - 1)),
            Shortcut::NextTab => self.show((self.current + 1) % self.tabs.len()),
            Shortcut::PreviousTab => self.show(self.current.checked_sub(1).unwrap_or(self.tabs.len() - 1)),
            Shortcut::Copy => self.send(&Request::Copy),
            Shortcut::Paste => self.paste(),
            Shortcut::Search => {
                self.naming = None;
                self.view_mut().open_search();
                self.show_bar();
            }
            Shortcut::SearchSelected => self.send(&Request::Selected),
            Shortcut::Seek(to) => self.send(&Request::Seek(to)),
            Shortcut::EndSearch => {
                if self.naming.is_none() {
                    self.leave_bar();
                }
                self.view_mut().end_search();
                self.show_bar();
            }
            Shortcut::SelectAll if self.is_in_bar() => self.type_in_bar(true),
            Shortcut::SelectAll => self.send(&Request::SelectAll),
            Shortcut::Clear => self.send(&Request::Clear),
            Shortcut::Scroll(scroll) => self.send(&Request::Scroll(scroll)),
            Shortcut::Bigger => self.set_font_size(self.font_size + 1.0),
            Shortcut::Smaller => self.set_font_size(self.font_size - 1.0),
            Shortcut::OwnSize => self.set_font_size(settings::now().size),
            Shortcut::Bar => self.chrome.toggle_bar(),
            Shortcut::Row => {
                self.chrome.toggle_row();
                self.fit();
            }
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

    /// Shows the theme and the font that the settings have by now, and a size if it's a new one.
    pub fn dress(&mut self, size: Option<f32>) {
        self.chrome.dress();
        self.panel.dress();
        self.painter.renew_font();
        self.font_size = size.unwrap_or(self.font_size);
        self.fit();
        let grid = self.grid;
        let view = self.view_mut();
        if view.notice().is_none() {
            view.attach(grid); // with the new colors
        }
    }

    fn set_font_size(&mut self, size: f32) {
        self.font_size = size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
        memory::keep_font_size(self.font_size);
        self.fit();
    }

    /// The bar has the keyboard.
    fn is_in_bar(&self) -> bool {
        !self.panel.is_typing() && (self.naming.is_some() || self.view().is_searching())
    }

    /// The terminal has it.
    fn is_in_terminal(&self) -> bool {
        !self.is_in_bar() && !self.panel.is_typing()
    }

    /// Gives the keyboard to the bar, if there's one, or back to the terminal. What was in the bar is selected, and
    /// that's the name if it has one: the search under it isn't in sight.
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
        self.window.request_redraw(); // the cursor of the terminal tells which has it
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
            self.window.request_redraw(); // its cursor tells that it has the keyboard again
        }
        self.show_bar();
    }

    /// The bar is about to give the keyboard back, if it has it.
    fn leave_bar(&self) {
        if self.is_in_bar() {
            self.stop_composing();
        }
    }

    /// An accent that waits for its letter in the bar or in the panel is not for the letter that the terminal gets next.
    fn stop_composing(&self) {
        if !self.composing.is_empty() {
            self.chrome.stop_composing();
        }
    }

    /// Shows the bar as it is by now, or that there's none. A name has it before a search.
    fn show_bar(&mut self) {
        let view = self.view();
        let naming = self.naming.as_ref().map(|naming| naming.shown(&self.composing, view));
        let shown = naming.or_else(|| view.shown_search(&self.composing));
        self.chrome.show_search(shown);
        self.place_caret();
    }

    /// Shows what came from the server of the tab in front.
    fn follow(&mut self) {
        let progress = self.view().frame().progress;
        self.chrome.show_progress(progress);
        self.show_notice();
        self.show_bar();
        self.seek_address(); // what's under the mouse may be something else now
        self.window.request_redraw();
    }

    /// Why there's nothing to type in, or else what's on its way there.
    fn show_notice(&mut self) {
        let view = self.view();
        let notice = view.notice().or_else(|| self.sendings.note(view.pane.number));
        self.chrome.show_notice(notice);
    }

    fn point(&self, act: Act) {
        let (shift, ctrl, alt) = (self.modifiers.shift_key(), self.modifiers.control_key(), self.modifiers.alt_key());
        self.send(&Request::Pointer(Pointer { act, at: self.pointer, shift, ctrl, alt }));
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
        }
        if button == Button::Left {
            if let Some(link) = self.address.as_ref().filter(|_| pressed) {
                open(&link.address);
                self.opening = true;
                return;
            }
            if mem::take(&mut self.opening) {
                return;
            }
        }
        if pressed {
            self.held.push(button);
        } else if let Some(index) = self.held.iter().position(|held| *held == button) {
            self.held.remove(index);
        } else {
            return; // it went down in another tab, which was told that it's up
        }
        self.point(if pressed { Act::Press(button) } else { Act::Release(button) });
    }

    /// With Command down, asks the server whether the mouse is over an address.
    fn seek_address(&mut self) {
        if !keys::points(self.modifiers) {
            return self.point_out(None);
        }
        let at = [0, 1].map(|axis| u16::try_from(self.pointer[axis] / i32::from(self.grid.cell[axis])));
        if let [Ok(col), Ok(row)] = at {
            self.send(&Request::Find([col, row]));
        }
    }

    fn point_out(&mut self, address: Option<sofya_wire::Link>) {
        // Command may be up again by the time the answer comes.
        let address = address.filter(|_| keys::points(self.modifiers));
        self.chrome.show_address(address.as_ref().map(|link| link.address.as_str()));
        if address != self.address {
            self.window.set_cursor(if address.is_some() { CursorIcon::Pointer } else { CursorIcon::Text });
            self.address = address;
            self.window.request_redraw();
        }
    }

    /// Tells the program that shows how many cells the window has now.
    fn fit(&mut self) {
        let scale = scale(&self.window);
        let cell = self.painter.set_font_size(self.font_size * scale);
        let origin = self.origin();
        self.show_panel();
        let [width, high] = self.size;
        let mut grid = grid_size([width.saturating_sub(self.panel.room()), high], origin, cell);
        let height = i32::from(cell[1]);
        // The last line is for the windows of the session, even with one that has a name: a second one moves nothing,
        // and which one it is can always be read. A plain terminal has all of them.
        let above = (grid.rows - 1).max(1);
        if self.chrome.has_strip() {
            grid.rows = above;
        }
        self.chrome.set_floor([i32::from(origin[1]) + i32::from(above) * height, height]);
        self.grid = grid;
        self.view_mut().fit(grid);
        self.place_caret();
        self.window.request_redraw();
    }

    /// Tells the system where text goes, for what it shows beside it: emoji to pick, or what an
    /// input method suggests. When that's out of sight, it's where it was last seen.
    fn place_caret(&mut self) {
        let caret = if let Some(caret) = self.panel.caret() {
            caret.map(|length| u32::try_from(length).unwrap_or(0))
        } else if self.is_in_bar() {
            self.chrome.search_area().map(|length| u32::try_from(length).unwrap_or(0))
        } else {
            let Some(at) = self.view().frame().caret else { return };
            caret(at, self.grid.cell, self.origin())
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
                let [width, height] = self.grid.cell.map(f32::from);
                [x as f32 / width, y as f32 / height]
            }
        };
        let acts: [fn(i32) -> Act; 2] = [Act::Sideways, Act::Wheel];
        for (axis, act) in acts.into_iter().enumerate() {
            self.wheel[axis] -= moved[axis];
            let whole = self.wheel[axis].trunc();
            self.wheel[axis] -= whole;
            if whole != 0.0 {
                #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few at a time")]
                self.point(act(whole as i32));
            }
        }
    }

    fn paint(&mut self) {
        if self.hidden {
            return;
        }
        let started = Instant::now();
        let look = self.cursor_look();
        let view = self.tabs[self.current].view();
        let frame = view.frame();
        let faded = view.is_past().then(|| fade(&frame));
        let scene = Scene {
            frame: faded.as_ref().unwrap_or(&frame),
            cursor: look,
            composing: if self.is_in_terminal() { &self.composing } else { "" },
            link: self.address.as_ref(),
            origin: origin(self.chrome.in_row(), scale(&self.window)),
        };
        let fate = self.canvas.show(|sheet| {
            self.painter.paint(sheet, self.size, scene, [self.chrome.marks(), self.panel.marks()]);
        });
        let parsing = frame.parsing;
        drop(frame);
        self.calm = Some(Instant::now() + CALM);
        self.painted = fate != Fate::Unpainted;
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

    /// The cursor shows at once, and blinks again from the start.
    fn typed(&mut self) {
        self.last_key = Instant::now();
        self.blink();
    }

    /// Paints only a cursor that has changed. A frame for any other wake would bring the next one, for ever.
    pub fn blink(&self) {
        if self.blinking() && self.cursor_look() != self.look {
            self.window.request_redraw();
        }
    }

    /// Unless the last frame is on the screen, there's something to do about it soon.
    fn expect(&mut self, shown: bool) {
        self.refused = if shown { 0 } else { self.refused.saturating_add(1) };
        self.retry = (!shown).then(|| Instant::now() + RETRY * self.refused.min(10)); // it may never be
    }

    /// A frame that's only late isn't painted again: where they all are, that would go on for ever.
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

    /// Gives memory back if it has been still for long enough.
    pub fn rest(&mut self) {
        if self.calm.take_if(|calm| *calm <= Instant::now()).is_some() {
            self.canvas.rest();
        }
    }

    /// When there's something to do, if nothing happens before.
    pub fn next_wake(&self) -> Option<Instant> {
        self.next_blink()
            .into_iter()
            .chain(self.entering.map(|(when, _)| when))
            .chain(self.calm)
            .chain(self.chrome.due())
            .chain(self.retry)
            .chain(self.visit)
            .chain(self.panel.due())
            .chain(self.sendings.due())
            .min()
    }

    /// When the cursor has to be drawn again, if it does.
    fn next_blink(&self) -> Option<Instant> {
        let still = self.last_key.elapsed();
        let blinks = u32::try_from(still.as_millis() / BLINK.as_millis()).ok()?;
        (self.blinking() && still < RESTLESS).then(|| self.last_key + BLINK * (blinks + 1))
    }
}

/// The system says less than one of a wheel that turns slowly, and Ghostty goes by one all the same.
fn whole_notches(notches: f32) -> f32 {
    if notches == 0.0 { 0.0 } else { notches.abs().max(1.0).copysign(notches) }
}

/// The same, with less of its colors, and without its images.
fn fade(frame: &Frame) -> Frame {
    let background = settings::now().theme.colors.background;
    let mut faded = frame.clone();
    faded.placements.clear();
    for cell in &mut faded.cells {
        cell.fg = mix(background, cell.fg, FADED);
        cell.bg = cell.bg.map(|color| mix(background, color, FADED));
    }
    faded
}

fn teller(proxy: &EventLoopProxy<AppEvent>) -> impl Fn(AppEvent) + Clone + Send + 'static {
    let proxy = proxy.clone();
    move |told| {
        let _ = proxy.send_event(told); // it fails when the app is gone, and nobody is left to tell
    }
}

/// Whether somebody is there, to do this.
const fn is_by_hand(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::KeyboardInput { is_synthetic: false, .. }
            | WindowEvent::Ime(Ime::Commit(_) | Ime::Preedit(..))
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::Focused(true)
    )
}

/// Never zero, which nothing can be painted on.
fn pixels(size: PhysicalSize<u32>) -> [u32; 2] {
    [size.width.max(1), size.height.max(1)]
}

#[expect(clippy::cast_possible_truncation, reason = "a screen's scale is 1, 2 or something between")]
fn scale(window: &Window) -> f32 {
    window.scale_factor() as f32
}

/// Where the first cell is, in pixels, with so many tabs in the row: past the margin, and below it.
pub fn origin(tabs: usize, scale: f32) -> [i16; 2] {
    #[expect(clippy::cast_possible_truncation, reason = "a few pixels")]
    let margin = (MARGIN * scale).round() as i16;
    [margin, margin + row::height(tabs, scale)]
}

/// The cell at this column and row: its corner and its size, in pixels.
fn caret(at: [u16; 2], cell: [u16; 2], origin: [i16; 2]) -> [u32; 4] {
    let along = |axis: usize| u32::from(at[axis]) * u32::from(cell[axis]) + u32::from(origin[axis].unsigned_abs());
    let [left, top] = [along(0), along(1)];
    let [width, height] = cell.map(u32::from);
    [left, top, width, height]
}

/// How many whole cells fit, never less than one. On the right and at the bottom there's as much
/// room as on the left.
pub fn grid_size([width, height]: [u32; 2], origin: [i16; 2], cell: [u16; 2]) -> Size {
    let [left, top] = origin.map(|start| u32::from(start.unsigned_abs()));
    let fit = |length: u32, start: u32, step: u16| {
        let room = length.saturating_sub(start + left);
        u16::try_from(room / u32::from(step)).unwrap_or(u16::MAX).max(1)
    };
    Size { cols: fit(width, left, cell[0]), rows: fit(height, top, cell[1]), cell }
}

#[cfg(test)]
mod tests {
    use super::*;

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
