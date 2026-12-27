//! The window: takes the keyboard and the mouse, and paints the latest frame.
//!
//! It draws only when something changed. That matters beyond the CPU: a Metal driver keeps
//! hundreds of megabytes ready for an app that keeps drawing, and gives them back about a
//! second after it stops. So even the cursor stops blinking once nobody is typing.

use std::{
    fmt,
    fs::File,
    io::{LineWriter, Write},
    mem,
    ops::RangeInclusive,
    path::Path,
    str::FromStr,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sofya_canvas::{Canvas, FORMAT, Fate};
use sofya_wire::{Act, Button, Notice, Pointer, Request, Size};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoopProxy},
    keyboard::ModifiersState,
    platform::macos::{OptionAsAlt, WindowAttributesExtMacOS},
    window::{CursorIcon, Fullscreen, UserAttentionType, Window, WindowId},
};

use crate::{
    Outcome,
    chrome::{self, Chrome, Touch, canvas, pick_emoji},
    create,
    keys::{self, Shortcut, Side},
    link::News,
    memory,
    note::push_apart,
    open::open,
    painter::{CursorLook, Gpu, Painter, Scene},
    question::confirm_paste,
    row,
    search::{Shown, Wanted},
    sessions::{Session, SpawnRequest, write_note},
    settings,
    tab::{AppEvent, NAME, Tab, one_line},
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
/// Longer than macOS takes to fill the screen with a window.
const ENTRY: Duration = Duration::from_secs(1);
/// Enough for a few windows, one after the other.
const ENTRIES: u32 = 20;
/// In a window's note.
const FULL_SCREEN: &str = "full";

/// What only the app can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Open,
    OpenTab,
    Reopen,
    /// The tab that shows.
    Close,
    /// The window, with all its tabs.
    CloseAll,
    /// The shell of the tab that shows.
    End,
    /// To read the settings again.
    Reload,
}

/// Where a window is, with its title bar if that shows: the next one has none, and the same size. In
/// physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
}

impl Area {
    pub fn has_middle_in(&self, corner: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> bool {
        let inside = |at: i32, length: u32, from: i32, room: u32| {
            (from..from.saturating_add_unsigned(room)).contains(&at.saturating_add_unsigned(length / 2))
        };
        inside(self.position.x, self.size.width, corner.x, size.width)
            && inside(self.position.y, self.size.height, corner.y, size.height)
    }
}

/// The state of a window that is kept for the next one that shows its session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SavedWindow {
    /// Its own, which in full screen is the one it goes back to. None for wherever the system likes.
    pub area: Option<Area>,
    pub full_screen: bool,
}

impl fmt::Display for SavedWindow {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(area) = self.area {
            write!(to, "{area}")?;
        }
        if self.full_screen { write!(to, " {FULL_SCREEN}") } else { Ok(()) }
    }
}

impl SavedWindow {
    /// What can't be read is as if it hadn't been written.
    pub fn read(note: &str) -> Self {
        let full = note.trim_end().strip_suffix(FULL_SCREEN);
        Self { area: full.unwrap_or(note).parse().ok(), full_screen: full.is_some() }
    }
}

impl fmt::Display for Area {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { position: PhysicalPosition { x, y }, size: PhysicalSize { width, height } } = self;
        write!(to, "{x} {y} {width} {height}")
    }
}

impl FromStr for Area {
    type Err = Box<dyn std::error::Error>;

    fn from_str(text: &str) -> Outcome<Self> {
        let words: Vec<_> = text.split_whitespace().collect();
        let [x, y, width, height] = words[..] else { return Err("an area has four numbers".into()) };
        let position = PhysicalPosition::new(x.parse()?, y.parse()?);
        Ok(Self { position, size: PhysicalSize::new(width.parse()?, height.parse()?) })
    }
}

/// What to show in a new window.
pub struct Tabs {
    /// One at least.
    pub sessions: Vec<Session>,
    /// Which of them is in front.
    pub shown: usize,
}

impl Tabs {
    pub fn one(session: Session) -> Self {
        Self { sessions: vec![session], shown: 0 }
    }

    /// Those that were in one window, together again and in their order. The oldest window first.
    pub fn gather(mut found: Vec<Session>) -> Vec<Self> {
        found.sort_by_key(|session| (session.note.window, session.note.order));
        let mut windows: Vec<Self> = vec![];
        for session in found {
            match windows.last_mut() {
                Some(last) if session.note.window != 0 && last.window() == session.note.window => {
                    if session.note.shown {
                        last.shown = last.sessions.len();
                    }
                    last.sessions.push(session);
                }
                _ => windows.push(Self::one(session)),
            }
        }
        windows
    }

    fn window(&self) -> u128 {
        self.sessions.first().map_or(0, |session| session.note.window)
    }
}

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

pub struct TerminalWindow {
    /// In nanoseconds since 1970: no other window has it, not even one of another day. One that
    /// takes up the tabs of another goes by its.
    pub born: u128,
    window: Arc<Window>,
    chrome: Chrome,
    canvas: Canvas,
    /// When the canvas may rest, if nothing is painted before.
    calm: Option<Instant>,
    /// When to try again to show the last change, and how many times in a row it couldn't be.
    retry: Option<Instant>,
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
    /// Never empty, but when the last one closes: then the window goes too.
    tabs: Vec<Tab>,
    /// The one that shows, and has the keyboard and the mouse.
    current: usize,
    grid: Size,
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
    /// Opens a window with these tabs, placed and sized as `saved` says.
    pub fn open(
        events: &ActiveEventLoop,
        gpu: &mut Option<Gpu>,
        proxy: &EventLoopProxy<AppEvent>,
        mut tabs: Tabs,
        font_size: f32,
        saved: SavedWindow,
        pace: Option<&Path>,
    ) -> Outcome<Self> {
        let mut attributes = Window::default_attributes().with_title(NAME).with_inner_size(SIZE);
        // A click on a window that's behind only brings it forward.
        attributes = attributes.with_option_as_alt(OptionAsAlt::OnlyLeft).with_accepts_first_mouse(false);
        attributes = Chrome::attributes(attributes);
        if let Some(Area { position, size }) = saved.area {
            attributes = attributes.with_inner_size(size).with_position(position);
        }
        let window = Arc::new(events.create_window(attributes)?);
        if let Some(Area { position, .. }) = saved.area {
            // Again: macOS opens it on the main display, wherever it was asked for.
            window.set_outer_position(position);
        }
        // Without this a dead key loses its accent.
        window.set_ime_allowed(true);
        window.set_cursor(CursorIcon::Text);

        let gpu = match gpu {
            Some(gpu) => gpu,
            None => gpu.insert(Gpu::new()?),
        };
        let mut canvas = canvas(&window, &gpu.device).ok_or("no way to draw here")?;
        let size = pixels(window.inner_size());
        canvas.resize(size);

        let scale = scale(&window);
        let mut painter = Painter::new(gpu, FORMAT, font_size * scale);
        let origin = origin(tabs.sessions.len(), scale);
        let grid = grid_size(size, origin, painter.set_font_size(font_size * scale));
        let born = match tabs.window() {
            0 => SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos(),
            window => window,
        };
        push_apart(tabs.sessions.iter_mut().map(|session| &mut session.note));
        let Tabs { mut sessions, shown } = tabs;
        for (index, session) in sessions.iter_mut().enumerate() {
            (session.note.window, session.note.shown) = (born, index == shown);
        }
        let tabs =
            sessions.into_iter().map(|session| Tab::open(session, grid, teller(proxy))).collect::<Outcome<Vec<_>>>()?;
        let focused = window.has_focus();
        tabs.get(shown).ok_or("a window has a tab")?.link.send(&Request::Focus(focused));
        let now = Instant::now();
        let (tell, id) = (teller(proxy), window.id());
        let mut opened = Self {
            born,
            chrome: Chrome::new(Arc::clone(&window), move |text| tell(AppEvent::Dropped(id, text))),
            window,
            canvas,
            calm: None,
            retry: None,
            refused: 0,
            painted: false,
            look: CursorLook::Hidden,
            size,
            painter,
            proxy: proxy.clone(),
            tabs,
            current: shown,
            grid,
            font_size,
            modifiers: ModifiersState::empty(),
            option: Side::Left,
            focus: if focused { Focus::Here } else { Focus::New },
            hidden: false,
            area: None,
            entering: saved.full_screen.then_some((now, 0)),
            last_key: now,
            composing: String::new(),
            pace: pace.map(create).transpose()?.map(LineWriter::new),
            wheel: [0.0; 2],
            pointer: [0; 2],
            held: vec![],
            address: None,
            caret: [0; 4],
            opening: false,
        };
        for (index, tab) in opened.tabs.iter().enumerate() {
            tab.link.show(index == shown);
        }
        opened.name();
        opened.area = opened.own_area();
        // Only now, or it would have no other size to go back to.
        opened.enter_full_screen();
        Ok(opened)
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

    /// Where the first cell is.
    fn origin(&self) -> [i16; 2] {
        origin(self.chrome.in_row(self.tabs.len()), scale(&self.window))
    }

    fn send(&self, request: &Request) {
        self.tab().link.send(request);
    }

    fn is_focused(&self) -> bool {
        self.focus == Focus::Here
    }

    pub fn has(&self, tab: u64) -> bool {
        self.tabs.iter().any(|one| one.id == tab)
    }

    /// Its last tab was closed, and it should go too.
    pub const fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// What a new tab or window begins with: a shell in the folder of the one that shows.
    pub fn spawn_request(&self) -> SpawnRequest {
        SpawnRequest { folder: self.tab().folder_in_sight(), ..SpawnRequest::default() }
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

    /// Shows a session in a tab of its own, at this place or after the last.
    pub fn add(&mut self, mut session: Session, place: usize) -> Outcome<()> {
        let place = place.min(self.tabs.len());
        let grid = self.grid_with(self.tabs.len() + 1);
        session.note.window = self.born;
        self.tabs.insert(place, Tab::open(session, grid, teller(&self.proxy))?);
        self.fit();
        if place <= self.current {
            self.current += 1;
        }
        self.show(place);
        push_apart(self.tabs.iter_mut().map(|tab| &mut tab.note));
        self.note();
        Ok(())
    }

    /// Brings a tab to the front.
    fn show(&mut self, index: usize) {
        if index == self.current {
            return;
        }
        self.let_go();
        self.current = index;
        self.enter();
    }

    /// Puts the tab that shows in another place of the row.
    fn move_to(&mut self, place: usize) {
        let place = place.min(self.tabs.len() - 1);
        let mut orders: Vec<_> = self.tabs.iter().map(|tab| tab.note.order).collect();
        orders.sort_unstable();
        let tab = self.tabs.remove(self.current);
        self.tabs.insert(place, tab);
        self.tabs.iter_mut().zip(orders).for_each(|(tab, order)| tab.note.order = order);
        self.current = place;
        self.name();
        self.note();
    }

    /// Leaves the tab that shows as if the window had lost the keyboard and the mouse.
    fn let_go(&mut self) {
        for button in mem::take(&mut self.held) {
            self.point(Act::Release(button));
        }
        if self.is_focused() {
            self.send(&Request::Focus(false));
        }
        self.tab().link.show(false);
    }

    /// What there is to do in a tab that begins to show.
    fn enter(&mut self) {
        self.tab().link.show(true);
        if self.is_focused() {
            self.send(&Request::Focus(true));
        }
        self.wheel = [0.0; 2];
        self.last_key = Instant::now(); // so that the cursor shows at once
        self.point_out(None);
        if self.is_focused() {
            self.tabs[self.current].rang = false;
        }
        self.follow();
        self.name();
    }

    /// Shows the titles, each where it belongs.
    fn name(&mut self) {
        self.window.set_title(&self.tab().label());
        self.chrome.name(chrome::Tabs {
            titles: self.tabs.iter().map(Tab::label).collect(),
            front: self.current,
            rang: self.tabs.iter().any(|tab| tab.rang),
        });
    }

    /// Closes the tab that shows, and returns its session, which goes on, and where it was.
    pub fn close(&mut self) -> (String, usize) {
        self.note();
        self.let_go();
        let place = self.current;
        let mut tab = self.remove(place);
        tab.renew_note(false); // another one shows now
        (tab.session, place)
    }

    /// Closes them all, and returns their sessions, which go on, and which of them showed.
    pub fn close_all(&mut self) -> (Vec<String>, usize) {
        self.note();
        self.let_go();
        (self.tabs.drain(..).map(|tab| tab.session).collect(), self.current)
    }

    /// Closes one whose session is over, or is another window's now.
    pub fn lose(&mut self, tab: u64) {
        if let Some(index) = self.tabs.iter().position(|one| one.id == tab) {
            self.remove(index).forget_note();
        }
    }

    /// The next one takes its place, if it showed.
    fn remove(&mut self, index: usize) -> Tab {
        let tab = self.tabs.remove(index);
        if index < self.current {
            self.current -= 1;
        } else if index == self.current && !self.tabs.is_empty() {
            self.held.clear();
            self.current = index.min(self.tabs.len() - 1);
            self.enter();
        }
        if !self.tabs.is_empty() {
            self.name();
            self.fit();
        }
        tab
    }

    /// None in full screen, where it's the screen's and not its own.
    fn own_area(&self) -> Option<Area> {
        let position = self.window.outer_position().ok().filter(|_| self.window.fullscreen().is_none())?;
        Some(Area { position, size: self.window.outer_size() })
    }

    /// The same size and a little to the right and below, not to hide this one.
    pub fn area_beside(&self) -> Option<Area> {
        let Area { position: PhysicalPosition { x, y }, size } = self.own_area()?;
        let step = LogicalPosition::new(STEP, STEP).to_physical::<i32>(self.window.scale_factor());
        Some(Area { position: PhysicalPosition::new(x + step.x, y + step.y), size })
    }

    /// Writes down how the window is, for the next one that shows these sessions.
    pub fn note(&mut self) {
        let saved =
            SavedWindow { area: self.area, full_screen: self.entering.is_some() || self.window.fullscreen().is_some() };
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            write_note(&tab.place, &saved.to_string());
            tab.renew_note(index == self.current);
        }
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

    pub fn hear(&mut self, tab: u64, news: News) {
        let Some(index) = self.tabs.iter().position(|one| one.id == tab) else { return };
        let shows = index == self.current;
        match news {
            News::NewFrame => {
                if self.tabs[index].takes_title() {
                    self.name();
                }
                if shows {
                    self.follow();
                }
            }
            News::Bell if !(shows && self.is_focused()) => {
                self.tabs[index].rang = true;
                self.name();
                if self.focus != Focus::New && self.tabs[index].limiter.may_ring(Instant::now()) {
                    // The Dock's icon jumps once, unless another window of ours has the keyboard.
                    self.window.request_user_attention(Some(UserAttentionType::Informational));
                }
            }
            News::Notice(notice) if !(shows && self.is_focused()) => self.pass_on(index, &notice),
            News::Risky(text) => {
                if confirm_paste(&text) {
                    self.tabs[index].link.send(&Request::PasteAnyway(text));
                }
            }
            News::Selected(text) if shows => {
                self.tabs[index].search.get_or_insert_default().set(&text);
                self.search();
            }
            News::Found(link) if shows => self.point_out(link),
            News::Copied(text) => {
                if !sofya_insert::copy(&text) {
                    eprintln!("the clipboard didn't take what was copied");
                }
            }
            News::Bell | News::Notice(_) | News::Selected(_) | News::Found(_) | News::Over(_) => {}
        }
    }

    /// Has the system tell the user what a program in this tab says.
    fn pass_on(&mut self, index: usize, notice: &Notice) {
        let [title, body] = [&notice.title, &notice.body].map(|text| one_line(text));
        let what = format!("{title}\n{body}");
        if self.focus == Focus::New || !self.tabs[index].limiter.may_say(&what, Instant::now()) {
            return;
        }
        let Tab { session, .. } = &self.tabs[index];
        let own = self.tabs[index].title();
        // Which tab it was says more than nothing, and is said once.
        let (title, tab) = if title.is_empty() || title == own { (own, "") } else { (title.as_str(), own) };
        sofya_notify::notify(session, title, tab, &body);
    }

    /// Shows the tab of this session, if it's here.
    pub fn answer(&mut self, session: &str) -> bool {
        let index = self.tabs.iter().position(|tab| tab.session == session);
        if let Some(index) = index {
            self.show(index);
        }
        index.is_some()
    }

    pub fn paste(&self, text: String) {
        self.send(&Request::Paste(text));
    }

    pub fn handle(&mut self, event: WindowEvent) -> Option<Wish> {
        let touch = self.chrome.touch(&event);
        match touch {
            Touch::Through => {}
            Touch::Taken => self.point_out(None),
            Touch::Tab(index) => self.show(index),
            Touch::Move(place) => self.move_to(place),
            Touch::Search => self.type_in_search(true),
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
                    self.note(); // it may crash later
                }
                self.focus = if focused { Focus::Here } else { self.focus.lost() };
                if focused && mem::take(&mut self.tabs[self.current].rang) {
                    self.name();
                }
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
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                let pressed = event.state == ElementState::Pressed;
                let shortcut = keys::shortcut(&event, self.modifiers);
                // Those that type are for a shell.
                let shortcut = shortcut.filter(|one| !(self.is_searching() && matches!(one, Shortcut::Type(_))));
                if let Some(shortcut) = shortcut {
                    if pressed {
                        return self.obey(shortcut);
                    }
                } else if self.is_searching() {
                    if pressed {
                        self.press_in_search(&event);
                    }
                } else {
                    let request = keys::translate(&event, self.modifiers, self.option);
                    // Command is for the mouse too.
                    if pressed && matches!(request, Request::Key(_)) {
                        self.typed();
                        self.window.set_cursor_visible(false); // until the mouse moves
                    }
                    self.send(&request);
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.composing.clear();
                self.typed();
                if self.is_searching() {
                    self.insert_in_search(&text);
                } else {
                    self.send(&Request::Text(text));
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                self.composing = text;
                self.show_search();
                self.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            WindowEvent::CursorMoved { position: PhysicalPosition { x, y }, .. } => {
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
            WindowEvent::CursorLeft { .. } => self.point_out(None),
            _ => {}
        }
        None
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
            Shortcut::Paste => {
                if let Some(text) = sofya_insert::copied() {
                    if self.is_searching() { self.insert_in_search(&text) } else { self.paste(text) }
                }
            }
            Shortcut::Search => {
                self.tabs[self.current].search.get_or_insert_default();
                self.type_in_search(true);
            }
            Shortcut::SearchSelected => self.send(&Request::Selected),
            Shortcut::Seek(to) => self.send(&Request::Seek(to)),
            Shortcut::EndSearch => self.end_search(),
            Shortcut::SelectAll if self.is_searching() => self.type_in_search(true),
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
            Shortcut::Emoji => pick_emoji(),
            Shortcut::Minimize => self.window.set_minimized(true),
            Shortcut::FullScreen => {
                self.toggle_full_screen();
                self.note(); // Command Q doesn't wait for it
            }
            Shortcut::Type(text) => {
                self.typed();
                self.send(&Request::Text(text.into()));
            }
        }
        None
    }

    /// Shows the theme and the font that the settings have by now, and a size if it's a new one.
    pub fn dress(&mut self, size: Option<f32>) {
        self.chrome.dress();
        self.painter.renew_font();
        self.font_size = size.unwrap_or(self.font_size);
        self.tabs.iter().for_each(Tab::dress);
        self.fit();
    }

    fn set_font_size(&mut self, size: f32) {
        self.font_size = size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
        memory::keep_font_size(self.font_size);
        self.fit();
    }

    /// The bar has the keyboard.
    fn is_searching(&self) -> bool {
        self.tab().search.as_ref().is_some_and(|search| search.typing)
    }

    /// Gives the keyboard to the bar, if there's one, or back to the terminal.
    fn type_in_search(&mut self, typing: bool) {
        if let Some(search) = &mut self.tabs[self.current].search {
            if typing {
                search.focus();
            } else {
                search.typing = false;
            }
            self.show_search();
            self.window.request_redraw(); // the cursor of the terminal tells which has it
        }
    }

    fn insert_in_search(&mut self, text: &str) {
        if let Some(search) = &mut self.tabs[self.current].search {
            search.insert(text);
            self.search();
        }
    }

    fn press_in_search(&mut self, event: &KeyEvent) {
        let Some(search) = &mut self.tabs[self.current].search else { return };
        match search.press(&event.logical_key, event.text.as_deref(), self.modifiers) {
            Wanted::Nothing => self.show_search(),
            Wanted::Search => self.search(),
            Wanted::Seek(to) => self.send(&Request::Seek(to)),
            Wanted::Close => self.end_search(),
        }
    }

    /// Has the server look for what's in the bar.
    fn search(&mut self) {
        if let Some(search) = &self.tab().search {
            self.send(&Request::Search(search.text().into()));
            self.show_search();
        }
    }

    fn end_search(&mut self) {
        if self.tabs[self.current].search.take().is_some() {
            self.send(&Request::Search(String::new()));
            self.show_search();
            self.window.request_redraw();
        }
    }

    fn show_search(&mut self) {
        let Tab { search, link, .. } = self.tab();
        let shown = search.as_ref().map(|search| {
            let composing = if search.typing { self.composing.as_str() } else { "" };
            Shown::new(search, composing, &link.frame(), !link.searches())
        });
        self.chrome.show_search(shown);
        self.place_caret();
    }

    /// Shows what came from the server of the tab in front.
    fn follow(&mut self) {
        let progress = self.tab().link.frame().extras.progress;
        self.chrome.show_progress(progress);
        self.show_search();
        self.seek_address(); // what's under the mouse may be something else now
        self.window.request_redraw();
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
            self.type_in_search(false);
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
        if !self.modifiers.super_key() {
            return self.point_out(None);
        }
        let at = [0, 1].map(|axis| u16::try_from(self.pointer[axis] / i32::from(self.grid.cell[axis])));
        if let [Ok(col), Ok(row)] = at {
            self.send(&Request::Find([col, row]));
        }
    }

    fn point_out(&mut self, address: Option<sofya_wire::Link>) {
        // Command may be up again by the time the answer comes.
        let address = address.filter(|_| self.modifiers.super_key());
        self.chrome.show_address(address.as_ref().map(|link| link.address.as_str()));
        if address != self.address {
            self.window.set_cursor(if address.is_some() { CursorIcon::Pointer } else { CursorIcon::Text });
            self.address = address;
            self.window.request_redraw();
        }
    }

    /// How many cells the window has, with so many tabs.
    fn grid_with(&mut self, tabs: usize) -> Size {
        let scale = scale(&self.window);
        let cell = self.painter.set_font_size(self.font_size * scale);
        grid_size(self.size, origin(self.chrome.in_row(tabs), scale), cell)
    }

    /// Tells the sessions how many cells the window has now.
    fn fit(&mut self) {
        let grid = self.grid_with(self.tabs.len());
        self.grid = grid;
        // Those that don't show too, or their programs would draw again each time that they do.
        self.tabs.iter_mut().for_each(|tab| tab.fit(grid));
        self.place_caret();
        self.window.request_redraw();
    }

    /// Tells the system where text goes, for what it shows beside it: emoji to pick, or what an
    /// input method suggests. When that's out of sight, it's where it was last seen.
    fn place_caret(&mut self) {
        let caret = if self.is_searching() {
            self.chrome.search_area().map(|length| u32::try_from(length).unwrap_or(0))
        } else {
            let Some(at) = self.tab().link.frame().extras.caret else { return };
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
        let frame = self.tabs[self.current].link.frame();
        let scene = Scene {
            frame: &frame,
            cursor: look,
            composing: if self.is_searching() { "" } else { &self.composing },
            link: self.address.as_ref(),
            origin: self.origin(),
        };
        let fate = self.canvas.show(|sheet| self.painter.paint(sheet, self.size, scene, self.chrome.marks()));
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
            && !self.is_searching()
            && !self.hidden
            && self.tab().link.frame().cursor.is_some_and(|cursor| cursor.blinking)
    }

    fn cursor_look(&self) -> CursorLook {
        let still = self.last_key.elapsed();
        if !self.is_focused() || self.is_searching() {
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
            .chain(self.retry)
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

fn teller(proxy: &EventLoopProxy<AppEvent>) -> impl Fn(AppEvent) + Send + 'static {
    let proxy = proxy.clone();
    move |told| {
        let _ = proxy.send_event(told); // it fails when the app is gone, and nobody is left to tell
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
    use std::os::unix::net::UnixStream;

    use sofya_wire::Place;

    use super::*;
    use crate::{folder::Folder, note::Note, sessions::WindowLock};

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

    #[test]
    fn full_screen_is_remembered_with_the_size_to_go_back_to() {
        let area = "-100 40 960 640".parse().ok();
        for saved in [
            SavedWindow { area, full_screen: true },
            SavedWindow { area, full_screen: false },
            SavedWindow { area: None, full_screen: true },
            SavedWindow::default(),
        ] {
            assert_eq!(SavedWindow::read(&saved.to_string()), saved);
        }
        assert_eq!(SavedWindow::read("-100 40 960 640").area, area, "what the first versions wrote");
        assert_eq!(SavedWindow::read("nonsense"), SavedWindow::default());
    }

    #[test]
    fn a_window_comes_back_only_where_it_can_be_seen() {
        let area: Area = "-100 40 960 640".parse().unwrap();
        assert_eq!(area.to_string(), "-100 40 960 640");
        let screen = PhysicalSize::new(1920, 1080);
        assert!(area.has_middle_in(PhysicalPosition::new(0, 0), screen));
        assert!(!area.has_middle_in(PhysicalPosition::new(1920, 0), screen), "that one is on the right");
        assert!("".parse::<Area>().is_err() && "1 2 3".parse::<Area>().is_err());
    }

    #[test]
    fn tabs_come_back_together_and_in_their_order() {
        let directory = Folder::new();
        let session = |(name, window, order, shown): (&str, u128, u32, bool)| {
            let place = Place::inside(&directory, name).unwrap();
            let window_lock = WindowLock::new(&place).unwrap();
            let note = Note { window, order, shown, ..Note::default() };
            Session { name: name.into(), stream: UnixStream::pair().unwrap().0, window_lock, place, note }
        };
        let gather = |found: &[(&str, u128, u32, bool)]| {
            let windows = Tabs::gather(found.iter().copied().map(session).collect());
            let names = |tabs: Tabs| {
                let names: Vec<_> = tabs.sessions.into_iter().map(|session| session.name).collect();
                format!("{} {}", names.join(" "), tabs.shown)
            };
            windows.into_iter().map(names).collect::<Vec<_>>()
        };
        let found =
            [("main", 9, 4, false), ("2", 7, 1, true), ("3", 9, 0, false), ("4", 9, 1, true), ("5", 7, 0, false)];
        assert_eq!(gather(&found), ["5 2 1", "3 4 main 1"]);
        let unknown = [("main", 0, 0, false), ("2", 0, 0, false)];
        assert_eq!(gather(&unknown), ["main 0", "2 0"], "one window for each, as an older Sofya left them");
    }
}
