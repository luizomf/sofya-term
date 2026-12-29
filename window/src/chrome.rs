//! What surrounds the terminal: the bar with the title, the row of tabs under it, the row of a session's
//! windows below, and the handle that moves a window without a bar. The terminal has all the rest, and knows
//! nothing of these.

use std::{mem, sync::Arc, time::Instant};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSColor, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility};
use objc2_foundation::{NSUserDefaults, ns_string};
use sofya_canvas::Canvas;
use sofya_insert::Piece;
use sofya_wire::{Colors, Progress, Rgb, State};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, WindowEvent},
    platform::macos::WindowAttributesExtMacOS,
    window::{CursorIcon, Theme, Window, WindowAttributes},
};

use crate::{
    address,
    painter::Mark,
    row::{self, Look, Row, Wanted, rounded},
    search::{self, Shown},
    settings,
    still::{Rows, Still, Target},
    strip::{self, Strip},
    theme::mix,
};

/// How far from the top the mouse makes the handle show, in logical pixels.
const NEAR: f64 = 150.0;
/// The handle, at the middle of the top: the only part that moves the window.
const HANDLE: LogicalSize<f64> = LogicalSize::new(90.0, 14.0);
/// How wide each of its three dots is, how far apart they are, and how far from the top: above
/// the first row, so they never cover a letter.
const DOT: u16 = 3;
const STEP: i16 = 7;
const DROP: i16 = 3;
/// How thick the line is that shows the progress of a program.
const LINE: u16 = 2;
/// How far the mouse may slip in a click on the handle, before it moves the window.
const SLIP: f64 = 3.0;
/// The box that says why there's nothing to type in: around its text, and how high, in logical pixels.
const PADDING: f32 = 14.0;
const TALL: f32 = 30.0;

/// Whose something that the mouse did is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Touch {
    /// The terminal's.
    Through,
    /// Ours, and it's done.
    Taken,
    /// A click on this tab.
    Tab(u64),
    /// The tab in front was dragged to the right of these.
    Move(Vec<u64>),
    /// A click on this window of the session.
    Window(u64),
    /// One of them was dragged to the right of these.
    MoveWindow { window: u64, left: Vec<u64> },
    /// A click on the bar that looks for something.
    Search,
    /// The panel's.
    Panel,
    /// A click that isn't on the panel, which was over the terminal and closes.
    Away,
}

/// What the mouse is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Under {
    Terminal,
    Tabs,
    Windows,
    /// The bar that looks for something.
    Search,
    /// Over a tab too, when there are any.
    Handle,
    Panel,
}

/// What goes where the mouse does while the button is down.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dragged {
    /// The tab in front.
    Tab,
    /// A window of the session, held so far from its left.
    Window(u64, f64),
}

/// The size of the window, its scale, and whether the handle shows.
type Pose = (PhysicalSize<u32>, f32, bool);

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Chrome {
    window: Arc<Window>,
    bar: bool,
    rows: Still,
    /// What a click is on may be something else since the mouse was last moved, so it takes none.
    unsure: bool,
    /// Where the last line of the terminal is, and how high.
    floor: [i32; 2],
    /// Control B waits for its next key.
    waits: bool,
    /// Where the panel is, and whether it's over the terminal.
    panel: Option<([i32; 4], bool)>,
    /// How much of the width is only the panel's.
    aside: u32,
    /// Why there's nothing to type in.
    notice: Option<String>,
    wanted: Wanted,
    /// Of the program in front.
    progress: Option<Progress>,
    /// What its bar says, if it's open.
    search: Option<Shown>,
    /// Where the link under the mouse goes, and whether that's shown at the top.
    address: Option<(address::Shown, bool)>,
    /// For a screen of its scale.
    look: Option<Look>,
    /// For lines of their height.
    strip_look: Option<strip::Look>,
    /// How much room each window of the session takes in its row.
    lengths: Vec<i32>,
    /// What to paint, until something changes.
    drawn: Option<(Pose, Vec<Mark>)>,
    /// The handle shows.
    near: bool,
    under: Under,
    /// Where it is, and whether it's still in the window.
    mouse: LogicalPosition<f64>,
    inside: bool,
    /// Where a button went down on the handle, over a tab. Nobody knows yet whether that's a click
    /// for the tab.
    pressed: Option<LogicalPosition<f64>>,
    dragged: Option<Dragged>,
    /// How many of its buttons went down on the terminal, which has the mouse until they're up.
    lent: u8,
}

impl Chrome {
    /// For a window that opens with no bar.
    pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
        attributes
            .with_fullsize_content_view(true)
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_titlebar_buttons_hidden(true)
            .with_theme(Some(shade()))
    }

    /// `take_drop` gets what is dragged into the window.
    pub fn new(window: Arc<Window>, take_drop: impl Fn(Vec<Piece>) + 'static) -> Self {
        if let Some(native) = native(&window) {
            native.setBackgroundColor(Some(&background()));
            // Or the system goes on dragging it by where the bar would be: the first rows of text.
            native.setMovable(false);
            if let Some(view) = native.contentView() {
                if !sofya_insert::take_text(&view) {
                    eprintln!("an emoji picked from the system's list won't be typed");
                }
                if !sofya_insert::take_drops(&view, take_drop) {
                    eprintln!("what is dragged into the window won't be typed");
                }
            }
        }
        Self {
            window,
            bar: false,
            rows: Still::default(),
            unsure: false,
            floor: [0; 2],
            waits: false,
            panel: None,
            aside: 0,
            notice: None,
            wanted: Wanted::Shown,
            progress: None,
            search: None,
            address: None,
            look: None,
            strip_look: None,
            lengths: vec![],
            drawn: None,
            near: false,
            under: Under::Terminal,
            mouse: LogicalPosition::new(0.0, 0.0),
            inside: false,
            pressed: None,
            dragged: None,
            lent: 0,
        }
    }

    /// Takes the colors that the settings have by now.
    pub fn dress(&mut self) {
        self.drawn = None;
        self.window.set_theme(Some(shade()));
        if let Some(native) = native(&self.window) {
            native.setBackgroundColor(Some(&background()));
        }
    }

    /// Has the system forget what an input method was composing.
    pub fn stop_composing(&self) {
        if let Some(view) = native(&self.window).and_then(|native| native.contentView()) {
            sofya_insert::stop_composing(&view);
        }
    }

    /// `asked` tells whether its user did what changed them. Returns whether the terminal has another room.
    pub fn name(&mut self, rows: Rows, asked: bool) -> bool {
        self.change(|still| still.set(rows, asked, Instant::now()))
    }

    /// Changes what waited for the mouse to be still, if it is.
    pub fn settle(&mut self) -> bool {
        self.change(|still| {
            still.settle(Instant::now());
        })
    }

    /// When there's something like that to change.
    pub fn due(&self) -> Option<Instant> {
        self.rows.due()
    }

    fn change(&mut self, change: impl FnOnce(&mut Still)) -> bool {
        let before = self.rows.shown().clone();
        let (target, room) = (self.target(), self.room());
        change(&mut self.rows);
        if *self.rows.shown() == before {
            return false;
        }
        if self.rows.shown().windows != before.windows {
            self.measure();
        }
        self.unsure |= self.target() != target;
        let shown = self.rows.shown();
        self.dragged = self.dragged.filter(|dragged| match dragged {
            // One of them came or went, so the one that was being dragged may not be in front.
            Dragged::Tab => shown.tabs.len() == before.tabs.len(),
            Dragged::Window(id, _) => shown.windows.iter().any(|window| window.id == *id),
        });
        self.drawn = None;
        self.window.request_redraw();
        self.room() != room
    }

    /// Whether each of the two rows shows, which takes some from the terminal.
    const fn room(&self) -> [bool; 2] {
        [self.in_row() > 1, self.has_strip()]
    }

    /// Whether the windows of the session have a row. The only one of a session that nobody named has none.
    pub const fn has_strip(&self) -> bool {
        !self.rows.shown().windows.is_empty()
    }

    /// Where the line for the windows of the session is, or would be, and how high.
    pub fn set_floor(&mut self, floor: [i32; 2]) {
        if floor != self.floor {
            self.floor = floor;
            self.measure();
            self.drawn = None;
        }
    }

    /// Where the panel is, if it shows, whether it floats over the terminal, and how much of the width is only its.
    pub fn show_panel(&mut self, panel: Option<([i32; 4], bool)>, aside: u32) {
        if aside != self.aside {
            self.aside = aside;
            self.drawn = None;
        }
        if panel != self.panel {
            self.panel = panel;
            self.window.request_redraw();
            // The mouse may be over something else now, without having moved.
            self.approach(self.inside.then_some(self.mouse));
        }
    }

    /// The width without the panel's part.
    fn width(&self) -> u32 {
        self.window.inner_size().width.saturating_sub(self.aside)
    }

    /// Finds how much room each window of the session takes.
    fn measure(&mut self) {
        let height = self.floor[1];
        let look = self.strip_look.take().filter(|look| look.is_for(height));
        let look = self.strip_look.insert(look.unwrap_or_else(|| strip::Look::new(height)));
        self.lengths = look.lengths(self.rows.shown());
    }

    pub fn show_waiting(&mut self, waits: bool) {
        if waits != self.waits {
            self.waits = waits;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    pub fn show_notice(&mut self, notice: Option<String>) {
        if notice != self.notice {
            self.notice = notice;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    pub fn show_progress(&mut self, progress: Option<Progress>) {
        if progress != self.progress {
            self.progress = progress;
            self.drawn = None; // whoever says so paints too
        }
    }

    pub fn show_search(&mut self, search: Option<Shown>) {
        if search != self.search {
            self.search = search;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// Of the link under the mouse, if there's one. Never where the mouse is.
    pub fn show_address(&mut self, address: Option<&str>) {
        let (height, scale) = (self.window.inner_size().height, self.window.scale_factor());
        let address = address
            .map(|address| (address::readable(address), address::is_under(self.mouse.y * scale, height, self.scale())));
        if address != self.address {
            self.address = address;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// Where the bar that looks for something goes: its corner and its size, in pixels.
    pub fn search_area(&self) -> [i32; 4] {
        let Row { tabs, scale, .. } = self.row();
        search::area(self.width(), row::height(tabs, scale), scale)
    }

    /// Shows the bar, or hides it. The window stays as large as it was, so the terminal changes.
    pub fn toggle_bar(&mut self) {
        // Full screen has no bar, and changing one that nobody sees would be a surprise later.
        let Some(native) = native(&self.window).filter(|_| !self.is_full_screen()) else { return };
        self.bar = !self.bar;
        let frame = native.frame();
        let mut style = native.styleMask();
        style.set(NSWindowStyleMask::FullSizeContentView, !self.bar);
        native.setStyleMask(style);
        native.setMovable(self.bar);
        native.setFrame_display(frame, true); // the new style kept the size of the contents instead
        let title = if self.bar { NSWindowTitleVisibility::Visible } else { NSWindowTitleVisibility::Hidden };
        native.setTitleVisibility(title);
        for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            if let Some(button) = native.standardWindowButton(button) {
                button.setHidden(!self.bar);
            }
        }
        // A new style takes the keyboard from the contents.
        native.makeFirstResponder(native.contentView().as_deref().map(|view| &**view));
        self.approach(None);
    }

    /// Shows the row of tabs, or hides it. The terminal has its room then.
    pub fn toggle_row(&mut self) {
        self.wanted = self.wanted.toggled(self.rows.shown().tabs.len());
        self.dragged = None; // the tab has nowhere to go now
        self.drawn = None;
    }

    /// How many tabs the row has.
    pub const fn in_row(&self) -> usize {
        self.wanted.in_row(self.rows.shown().tabs.len())
    }

    /// Looks at each event first, for what the mouse does to the handle and to the tabs.
    pub fn touch(&mut self, event: &WindowEvent) -> Touch {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.inside = true;
                let mouse = position.to_logical(self.window.scale_factor());
                // winit says where it is with each click too.
                if mouse != self.mouse {
                    self.unsure = false;
                    self.mouse = mouse;
                    self.rows.moved(self.target().is_some(), Instant::now());
                }
                if self.pressed.is_some_and(|from| has_slipped(from, self.mouse)) {
                    self.pressed = None;
                    self.drag();
                }
                if let Some(dragged) = self.dragged {
                    return self.pull(dragged);
                }
                self.approach(Some(self.mouse));
                match self.under {
                    Under::Terminal => Touch::Through,
                    Under::Panel => Touch::Panel,
                    _ => Touch::Taken,
                }
            }
            WindowEvent::MouseWheel { .. } if self.under == Under::Panel => Touch::Panel,
            WindowEvent::CursorLeft { .. } => {
                self.inside = false;
                self.approach(None);
                Touch::Through
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => self.press(*button),
            WindowEvent::MouseInput { state: ElementState::Released, .. } => {
                self.dragged = None;
                if self.lent > 0 {
                    self.lent -= 1;
                    return Touch::Through;
                }
                let clicked = self.pressed.take().and_then(|_| self.target());
                clicked.unwrap_or(Touch::Taken)
            }
            _ => Touch::Through,
        }
    }

    /// Where something that's dragged goes, now that the mouse is there.
    fn pull(&self, dragged: Dragged) -> Touch {
        let x = self.mouse.x * self.window.scale_factor();
        let Rows { tabs, tab, windows, .. } = self.rows.shown();
        let (targets, own, place) = match dragged {
            Dragged::Tab => (tabs, *tab, self.row().nearest(x)),
            Dragged::Window(id, held) => {
                let index = windows.iter().position(|window| window.id == id).unwrap_or(0);
                (windows, id, self.strip().place(index, x - held))
            }
        };
        if targets.get(place).is_none_or(|target| target.id == own) {
            return Touch::Taken; // it's there
        }
        let left = targets.iter().map(|target| target.id).filter(|id| *id != own).take(place).collect();
        if dragged == Dragged::Tab { Touch::Move(left) } else { Touch::MoveWindow { window: own, left } }
    }

    fn press(&mut self, button: MouseButton) -> Touch {
        if self.under == Under::Panel {
            return Touch::Panel;
        }
        if self.panel.is_some_and(|(_, floats)| floats) {
            return Touch::Away;
        }
        let target = self.target().filter(|_| button == MouseButton::Left);
        if mem::take(&mut self.unsure) {
            return Touch::Taken; // it was aimed at what was there before
        }
        match (self.under, target) {
            (Under::Terminal, _) => {
                self.lent += 1;
                return Touch::Through;
            }
            (Under::Tabs, Some(tab)) => {
                self.dragged = Some(Dragged::Tab);
                return tab;
            }
            (Under::Windows, Some(Touch::Window(id))) => {
                let index = self.rows.shown().windows.iter().position(|window| window.id == id).unwrap_or(0);
                let held = self.strip().hold(index, self.mouse.x * self.window.scale_factor());
                self.dragged = Some(Dragged::Window(id, held));
                return Touch::Window(id);
            }
            (Under::Search, _) => return Touch::Search,
            (Under::Tabs, None) | (Under::Windows | Under::Panel, _) => {}
            // It may be a click for the tab.
            (Under::Handle, Some(_)) if !is_double_click() => self.pressed = Some(self.mouse),
            (Under::Handle, _) => self.grab(),
        }
        Touch::Taken
    }

    fn row(&self) -> Row {
        Row { tabs: self.in_row(), width: self.window.inner_size().width, scale: self.scale() }
    }

    fn strip(&self) -> Strip<'_> {
        let [top, height] = self.floor;
        Strip { lengths: &self.lengths, width: self.width(), scale: self.scale(), top, height }
    }

    /// The tab or the window under the mouse, as what a click there is.
    fn target(&self) -> Option<Touch> {
        let at: [f64; 2] = self.mouse.to_physical::<f64>(self.window.scale_factor()).into();
        let Rows { tabs, windows, .. } = self.rows.shown();
        let id = |targets: &[Target], index: usize| targets.get(index).map(|target| target.id);
        let tab = self.row().find(at).and_then(|index| id(tabs, index)).map(Touch::Tab);
        tab.or_else(|| self.strip().find(at).and_then(|index| id(windows, index)).map(Touch::Window))
    }

    /// What to paint over the terminal.
    pub fn marks(&mut self) -> &[Mark] {
        let row = self.row();
        let handle = self.near && !self.is_full_screen();
        let size = self.window.inner_size();
        let key = (size, row.scale, handle);
        if self.drawn.as_ref().is_none_or(|(old, _)| *old != key) {
            let mut marks = vec![];
            let has_row = row::height(row.tabs, row.scale) > 0;
            if has_row || self.search.is_some() || self.address.is_some() || self.notice.is_some() {
                let look = self.look.take().filter(|look| look.scale.total_cmp(&row.scale).is_eq());
                let look = look.unwrap_or_else(|| Look::new(row.scale));
                let (area, room) = (self.search_area(), self.width());
                let look = self.look.insert(look);
                if has_row {
                    let Rows { tabs, tab, .. } = self.rows.shown();
                    marks.extend(row.marks(tabs, *tab, look));
                }
                if let Some(notice) = &self.notice {
                    let top = i32::from(row::height(row.tabs, row.scale));
                    let row = Row { width: room, ..row };
                    marks.extend(announce(notice, [top, self.floor[0]], &row, look));
                }
                if let Some(search) = &self.search {
                    marks.extend(search.marks(area, row.scale, look));
                }
                if let Some((address, at_top)) = &self.address {
                    let top = at_top.then(|| row::height(row.tabs, row.scale));
                    marks.extend(address::marks(address, [room, size.height], top, row.scale, look));
                }
            }
            // There's one from the first time that the window knew its size.
            if let Some(mut look) = self.strip_look.take() {
                marks.extend(self.strip().marks(self.rows.shown(), self.waits, &mut look));
                self.strip_look = Some(look);
            }
            marks.extend(self.progress.map(|progress| line(progress, &row)));
            // Without the row nobody would see its bell.
            let calls = self.wanted == Wanted::Hidden && self.rows.shown().tabs.iter().any(|tab| tab.rang);
            if handle || calls {
                let middle = i16::try_from(row.width / 2).unwrap_or(i16::MAX);
                let scale = if row.scale < 1.5 { 1 } else { 2 };
                // Between the edge of the window and the tabs there's just the room for them.
                let drop = if row.tabs > 1 { scale / 2 } else { DROP * scale };
                let color = if calls { settings::now().theme.colors.palette[3] } else { row::tint(0.7) };
                marks.extend(dots([middle, drop], scale, color));
            }
            self.drawn = Some((key, marks));
        }
        self.drawn.as_ref().map_or(&[], |(_, marks)| marks)
    }

    #[expect(clippy::cast_possible_truncation, reason = "a screen's scale is 1, 2 or something between")]
    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    fn is_full_screen(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    /// `at` is where the mouse is, if it's in the window.
    fn approach(&mut self, at: Option<LogicalPosition<f64>>) {
        let at = at.filter(|_| self.lent == 0);
        let target = at.and_then(|_| self.target());
        let on_panel = at.is_some_and(|at| self.is_on_panel(at));
        let on_search = at.is_some_and(|at| self.search.is_some() && self.is_on_search(at));
        let at = at.filter(|_| !self.bar && !self.is_full_screen());
        let width = self.window.inner_size().to_logical::<f64>(self.window.scale_factor()).width;
        let near = at.is_some_and(|at| at.y < NEAR);
        let under = if on_panel {
            Under::Panel
        } else if at.is_some_and(|at| is_on_handle(at, width)) {
            Under::Handle
        } else if matches!(target, Some(Touch::Tab(_))) {
            Under::Tabs
        } else if target.is_some() {
            Under::Windows
        } else if on_search {
            Under::Search
        } else {
            Under::Terminal
        };
        let ours = under != Under::Terminal;
        if ours != (self.under != Under::Terminal) {
            self.window.set_cursor(if ours { CursorIcon::Default } else { CursorIcon::Text });
        }
        self.under = under;
        if ours {
            self.window.set_cursor_visible(true); // a key may have hidden it
        }
        if near != self.near {
            self.near = near;
            self.window.request_redraw();
        }
    }

    fn is_on_search(&self, at: LogicalPosition<f64>) -> bool {
        is_in(self.search_area(), at.to_physical::<f64>(self.window.scale_factor()).into())
    }

    fn is_on_panel(&self, at: LogicalPosition<f64>) -> bool {
        self.panel.is_some_and(|(area, _)| is_in(area, at.to_physical::<f64>(self.window.scale_factor()).into()))
    }

    /// Moves the window, or does what a double click on a bar does on this Mac.
    fn grab(&self) {
        if is_double_click() {
            let wish = NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleActionOnDoubleClick"));
            match wish.map(|wish| wish.to_string()).as_deref() {
                Some("None") => {}
                Some("Minimize") => self.window.set_minimized(true),
                _ => self.window.set_maximized(!self.window.is_maximized()),
            }
        } else {
            self.drag();
        }
    }

    fn drag(&self) {
        if let Err(error) = self.window.drag_window() {
            eprintln!("the window can't be moved: {error}");
        }
    }
}

/// `area` is a corner and a size.
fn is_in(area: [i32; 4], [x, y]: [f64; 2]) -> bool {
    let [left, top, width, height] = area.map(f64::from);
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

/// For a title that can be read.
fn shade() -> Theme {
    if settings::now().theme.colors.is_light() { Theme::Light } else { Theme::Dark }
}

/// The window's own, which shows through the bar.
fn background() -> Retained<NSColor> {
    let [red, green, blue] = settings::now().theme.colors.background.map(|level| f64::from(level) / 255.0);
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0)
}

/// Whether what the mouse does now is the second click of two.
fn is_double_click() -> bool {
    let click = MainThreadMarker::new().and_then(|main| NSApplication::sharedApplication(main).currentEvent());
    click.is_some_and(|click| click.clickCount() == 2)
}

fn has_slipped(from: LogicalPosition<f64>, to: LogicalPosition<f64>) -> bool {
    (to.x - from.x).hypot(to.y - from.y) > SLIP
}

/// Opens the system's list of emoji and symbols, which it does by itself only for an app with an
/// Edit menu.
pub fn pick_emoji() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).orderFrontCharacterPalette(None);
    }
}

fn is_on_handle(at: LogicalPosition<f64>, width: f64) -> bool {
    (0.0..HANDLE.height).contains(&at.y) && (at.x - width / 2.0).abs() < HANDLE.width / 2.0
}

/// Along the top of the terminal, as far as the program is, or a darker one all the way when it
/// doesn't know. It stands still: one that moved would be drawn all the time that a program works, which costs more
/// than most programs do.
fn line(Progress { state, percent }: Progress, row: &Row) -> Mark {
    let Colors { palette: [_, red, _, yellow, blue, ..], background, .. } = settings::now().theme.colors;
    let color = match state {
        State::Going => blue,
        State::Failed => red,
        State::Paused => yellow,
    };
    let color = if percent.is_some() { color } else { mix(background, color, 0.5) };
    let width = row.width * u32::from(percent.unwrap_or(100).min(100)) / 100;
    let size = [u16::try_from(width).unwrap_or(u16::MAX), if row.scale < 1.5 { 1 } else { 2 } * LINE];
    Mark { at: [0, row::height(row.tabs, row.scale)], size, color, image: None }
}

/// A box with this text, in the middle of the terminal, which is between these two.
fn announce(text: &str, [top, bottom]: [i32; 2], row: &Row, look: &mut Look) -> Vec<Mark> {
    let [padding, height] = [PADDING, TALL].map(|length| i32::from(row::whole(length * row.scale)));
    let window = i32::try_from(row.width).unwrap_or(i32::MAX);
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    let width = (look.labels.width(text).ceil() as i32 + 2 * padding).min(window - 2 * padding).max(0);
    let [left, top] = [(window - width) / 2, i32::midpoint(top, bottom) - height / 2];
    let mut marks = rounded([left, top], [width, height], &look.disc, row::tint(0.21));
    let baseline = look.labels.baseline(top, height);
    let room = [left + padding, left + width - padding].map(f64::from);
    marks.extend(look.labels.center(text, room, baseline, row::tint(1.0)));
    marks
}

/// Each is a square without its corners: at this size, a circle.
fn dots([middle, top]: [i16; 2], scale: i16, color: Rgb) -> [Mark; 6] {
    let size = DOT * scale.unsigned_abs();
    let corner = |step| [middle - size.cast_signed() / 2 + step * scale, top];
    let across = |[x, y]: [i16; 2]| Mark { at: [x, y + 1], size: [size, size - 2], color, image: None };
    let down = |[x, y]: [i16; 2]| Mark { at: [x + 1, y], size: [size - 2, size], color, image: None };
    let [left, center, right] = [-STEP, 0, STEP].map(corner);
    [across(left), down(left), across(center), down(center), across(right), down(right)]
}

/// What to paint on, all over the window.
pub fn canvas(window: &Window, device: &wgpu::Device) -> Option<Canvas> {
    Canvas::new(&*native(window)?.contentView()?, device)
}

/// The window as the system knows it.
fn native(window: &Window) -> Option<Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(MainThreadMarker::new()?).windows();
    // winit names a window by where it is in memory.
    windows.iter().find(|native| Retained::as_ptr(native).addr() as u64 == u64::from(window.id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_middle_of_the_top_moves_the_window() {
        let on = |x, y| is_on_handle(LogicalPosition::new(x, y), 960.0);
        assert!(on(480.0, 0.0) && on(436.0, 13.9) && on(524.0, 7.0));
        assert!(!on(434.0, 7.0) && !on(526.0, 7.0), "beside it");
        assert!(!on(480.0, 14.0), "below it");
    }

    #[test]
    fn progress_is_a_line_below_the_tabs_as_long_as_what_is_done() {
        let row = |tabs| Row { tabs, width: 1000, scale: 2.0 };
        let mark = |state, percent, tabs| line(Progress { state, percent }, &row(tabs));
        assert_eq!(mark(State::Going, Some(25), 1).size, [250, 4]);
        let busy = mark(State::Going, None, 1);
        assert_eq!(busy.size, [1000, 4], "that's all it knows");
        assert_ne!(busy.color, mark(State::Going, Some(100), 1).color, "and it doesn't look done");
        assert_eq!(mark(State::Going, Some(255), 1).size, [1000, 4]);
        assert_eq!(mark(State::Paused, Some(25), 2).at, [0, row::height(2, 2.0)]);
        assert_ne!(mark(State::Failed, None, 1).color, mark(State::Going, None, 1).color);
    }

    #[test]
    fn a_click_on_the_handle_may_shake_a_little() {
        let slips = |x, y| has_slipped(LogicalPosition::new(480.0, 7.0), LogicalPosition::new(x, y));
        assert!(!slips(480.0, 7.0) && !slips(482.0, 9.0));
        assert!(slips(484.0, 7.0) && slips(480.0, 11.0));
    }
}
