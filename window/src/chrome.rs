//! What surrounds the terminal: the title bar, the row of tabs, the row with the panes of a session, and the handle
//! that moves a window without a bar.

use std::{mem, sync::Arc, time::Instant};

use sofya_wire::{Colors, Progress, Rgb, Scrolled, State};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, WindowEvent},
    window::{CursorIcon, Theme, Window, WindowAttributes},
};

use crate::{
    address, block,
    layout::{Floor, Layout},
    painter::Mark,
    row::{self, Look, Row, Wanted, rounded},
    search::{self, Shown},
    settings, signs,
    still::{Rows, Still, Target},
    strip::{self, Lengths, Strip},
    system::{self, Grip, Piece},
    theme::mix,
};

/// The handle shows when the mouse is this close to the top, in logical pixels.
const NEAR: f64 = 150.0;
/// The handle, in the middle of the top.
const HANDLE: LogicalSize<f64> = LogicalSize::new(90.0, 14.0);
/// The three dots of the handle: their size, the distance between them, and to the top. They're above the first row, so
/// they never cover a letter.
const DOT: u16 = 3;
const STEP: i16 = 7;
const DROP: i16 = 3;
/// The height of the line that shows the progress of a program.
const LINE: u16 = 2;
/// The mark that shows how far the terminal is scrolled, in logical pixels: its width, the distance to the edge, and
/// the least height.
const THIN: f32 = 3.0;
const ASIDE: f32 = 2.0;
const SHORTEST: f32 = 28.0;
/// How far the mouse may move in a click on the handle, before that moves the window.
const SLIP: f64 = 3.0;
/// The box that says why there's nothing to type in: the space around its text, and its height, in logical pixels.
const PADDING: f32 = 14.0;
const TALL: f32 = 30.0;
/// The height of a line in it, and the most lines.
const STEP_DOWN: f32 = 18.0;
const LINES: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Touch {
    /// The terminal has it.
    Through,
    /// It's handled already.
    Taken,
    /// A click on this tab.
    Tab(u64),
    /// The tab in front was dragged to the right of these.
    Move(Vec<u64>),
    /// A click on this pane of the session.
    Window(u64),
    /// A pane was dragged to the right of these.
    MoveWindow { window: u64, left: Vec<u64> },
    /// A click on the search bar.
    Search,
    /// The panel has it.
    Panel,
    /// A click outside of a panel that was over the terminal, which closes it.
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Under {
    Terminal,
    Tabs,
    Windows,
    Search,
    /// The handle, also where it's over a tab.
    Handle,
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Dragged {
    Tab,
    /// A pane of the session, held this far from its left.
    Window(u64, f64),
}

/// The size of the window, its scale, and whether the handle shows.
type Pose = (PhysicalSize<u32>, f32, bool);

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Chrome {
    window: Arc<Window>,
    grip: Grip,
    bar: bool,
    rows: Still,
    /// What is under the mouse may have changed since it last moved, so a click does nothing.
    unsure: bool,
    /// The layout, and the font size of the terminal, in pixels.
    layout: Layout,
    font_size: f32,
    /// The terminal has the keyboard, or something that is over it.
    lit: bool,
    waits: bool,
    /// Where the panel is, and whether it's over the terminal.
    panel: Option<([i32; 4], bool)>,
    /// How much of the width only the panel has.
    aside: u32,
    /// Why there's nothing to type in.
    notice: Option<String>,
    wanted: Wanted,
    /// Whether its user wants the status line, where there's one.
    status: bool,
    progress: Option<Progress>,
    scrolled: Scrolled,
    search: Option<Shown>,
    /// The address of the link under the mouse, and whether it shows at the top.
    address: Option<(address::Shown, bool)>,
    look: Option<Look>,
    block_look: Option<block::Look>,
    /// Made for the font and the size of the terminal, when it's first needed.
    strip_look: Option<strip::Look>,
    lengths: Lengths,
    drawn: Option<(Pose, Vec<Mark>)>,
    near: bool,
    under: Under,
    mouse: LogicalPosition<f64>,
    inside: bool,
    /// Where a button went down on the handle, over a tab. It may still become a click on the tab.
    pressed: Option<LogicalPosition<f64>>,
    dragged: Option<Dragged>,
    /// How many buttons went down on the terminal. It has the mouse until all are up.
    lent: u8,
}

impl Chrome {
    pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
        system::attributes(attributes).with_theme(Some(shade()))
    }

    /// `take_drop` gets what is dropped into the window.
    pub fn new(window: Arc<Window>, take_drop: impl Fn(Vec<Piece>) + Send + 'static) -> Self {
        system::dress_new(&window, take_drop);
        Self {
            window,
            grip: Grip::default(),
            bar: system::BAR,
            rows: Still::default(),
            unsure: false,
            layout: Layout::default(),
            font_size: 0.0,
            lit: false,
            waits: false,
            panel: None,
            aside: 0,
            notice: None,
            wanted: Wanted::Shown,
            status: true,
            progress: None,
            scrolled: Scrolled::default(),
            search: None,
            address: None,
            look: None,
            block_look: None,
            strip_look: None,
            lengths: Lengths::default(),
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

    pub fn dress(&mut self) {
        self.drawn = None;
        self.strip_look = None; // the font may have changed too
        self.window.set_theme(Some(shade()));
        system::dress(&self.window);
    }

    pub fn stop_composing(&self) {
        system::stop_composing(&self.window);
    }

    /// Takes the names of the tabs and panes. `asked` tells whether the user did something that changed them. Returns
    /// whether the terminal has another size.
    pub fn name(&mut self, rows: Rows, asked: bool) -> bool {
        self.change(|still| still.set(rows, asked, Instant::now()))
    }

    /// Applies a change that waited for the mouse to be still, if it is.
    pub fn settle(&mut self) -> bool {
        self.change(|still| {
            still.settle(Instant::now());
        })
    }

    /// When such a change is due.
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
        self.lengths = strip::lengths(self.rows.shown());
        self.unsure |= self.target() != target;
        let shown = self.rows.shown();
        self.dragged = self.dragged.filter(|dragged| match dragged {
            // A tab came or went, so the one that was dragged may not be in front.
            Dragged::Tab => shown.tabs.len() == before.tabs.len(),
            Dragged::Window(id, _) => shown.windows.iter().any(|window| window.id == *id),
        });
        self.drawn = None;
        self.window.request_redraw();
        self.room() != room
    }

    /// Whether the row of tabs and the row of panes show.
    const fn room(&self) -> [bool; 2] {
        [self.in_row() > 1, self.has_strip()]
    }

    /// Whether the status line shows. The only pane of a session with no name has none.
    pub const fn has_strip(&self) -> bool {
        self.status && !self.rows.shown().windows.is_empty()
    }

    pub const fn wants_status(&self) -> bool {
        self.status
    }

    /// Shows or hides the status line, in every tab of this window.
    pub fn show_status(&mut self, shows: bool) {
        self.status = shows;
        self.dragged = None; // a window has nowhere to go now
        self.drawn = None;
        self.approach(self.inside.then_some(self.mouse)); // something else may be under the mouse now
    }

    /// Takes the new layout, and the font size of the terminal, in pixels.
    pub fn surround(&mut self, layout: Layout, font_size: f32) {
        if font_size.total_cmp(&self.font_size).is_ne() {
            self.font_size = font_size;
            self.strip_look = None;
            self.drawn = None;
        }
        if layout != self.layout {
            self.layout = layout;
            self.drawn = None;
        }
    }

    /// Tells it whether the terminal has the keyboard.
    pub fn light(&mut self, lit: bool) {
        if lit != self.lit {
            self.lit = lit;
            self.drawn = None; // the caller paints
        }
    }

    /// Where the panel is, if it shows, whether it's over the terminal, and how much of the width only the panel has.
    pub fn show_panel(&mut self, panel: Option<([i32; 4], bool)>, aside: u32) {
        if aside != self.aside {
            self.aside = aside;
            self.drawn = None;
        }
        if panel != self.panel {
            self.panel = panel;
            self.window.request_redraw();
            // Something else may be under the mouse now.
            self.approach(self.inside.then_some(self.mouse));
        }
    }

    fn width(&self) -> u32 {
        self.window.inner_size().width.saturating_sub(self.aside)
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
            self.drawn = None; // the caller paints
        }
    }

    /// At the end of the output each new line changes `above`, but there's nothing to draw.
    pub fn show_scrolled(&mut self, scrolled: Scrolled) {
        let before = self.thumb();
        self.scrolled = scrolled;
        if self.thumb() != before {
            self.drawn = None; // the caller paints
        }
    }

    fn thumb(&self) -> Option<Mark> {
        let Layout { inside: [left, _, width, _], origin: [_, top], grid, .. } = self.layout;
        let line = i32::from(grid.cell[1]);
        thumb(self.scrolled, [left + width, top.into()], [grid.rows.into(), line], self.scale())
    }

    pub fn show_search(&mut self, search: Option<Shown>) {
        if search != self.search {
            self.search = search;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// Shows the address of the link under the mouse, away from the mouse.
    pub fn show_address(&mut self, address: Option<&str>) {
        let [_, top, _, height] = self.layout.inside;
        let mouse = self.mouse.y * self.window.scale_factor();
        let is_under = address::is_under(mouse, top + height, self.scale());
        let address = address.map(|address| (address::readable(address), is_under));
        if address != self.address {
            self.address = address;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// Where the mouse is, in pixels from the corner of the window, if it's in there.
    pub fn mouse(&self) -> Option<[f64; 2]> {
        self.inside.then(|| self.mouse.to_physical::<f64>(self.window.scale_factor()).into())
    }

    /// Where the search bar goes: its corner and size, in pixels.
    pub fn search_area(&self) -> [i32; 4] {
        search::area(self.layout.inside, self.scale())
    }

    /// Shows or hides the title bar. The size of the window stays, so the terminal's changes.
    pub fn toggle_bar(&mut self) {
        // In full screen there's no bar, and its user would only see the change much later.
        if !self.is_full_screen() && system::set_bar(&self.window, !self.bar) {
            self.bar = !self.bar;
            self.approach(None);
        }
    }

    /// Whether its user has changed that.
    pub const fn has_other_bar(&self) -> bool {
        self.bar != system::BAR
    }

    pub fn toggle_row(&mut self) {
        self.wanted = self.wanted.toggled(self.rows.shown().tabs.len());
        self.dragged = None; // the tab has nowhere to go now
        self.drawn = None;
    }

    pub const fn in_row(&self) -> usize {
        self.wanted.in_row(self.rows.shown().tabs.len())
    }

    /// Looks at each event first, and says whom it's for.
    pub fn touch(&mut self, event: &WindowEvent) -> Touch {
        if self.grip.touch(&self.window, event, self.bar || self.is_full_screen()) {
            return Touch::Taken;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.inside = true;
                let mouse = position.to_logical(self.window.scale_factor());
                // winit also tells the place with each click.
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

    /// Where something that is dragged goes, with the mouse where it is now.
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
            return Touch::Taken; // it's there already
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
            return Touch::Taken; // it was meant for what was there before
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
            // It may still become a click on the tab.
            (Under::Handle, Some(_)) if !self.grip.is_double_click() => self.pressed = Some(self.mouse),
            (Under::Handle, _) => self.grab(),
        }
        Touch::Taken
    }

    fn row(&self) -> Row {
        Row { tabs: self.in_row(), width: self.width(), scale: self.scale() }
    }

    const fn strip(&self) -> Strip<'_> {
        let Floor { at, cell, columns, right } = self.layout.floor;
        Strip { lengths: &self.lengths, right, at, cell, columns }
    }

    /// What a click here would be, on a tab or a pane.
    fn target(&self) -> Option<Touch> {
        let at: [f64; 2] = self.mouse.to_physical::<f64>(self.window.scale_factor()).into();
        let Rows { tabs, windows, .. } = self.rows.shown();
        let id = |targets: &[Target], index: usize| targets.get(index).map(|target| target.id);
        let tab = self.row().find(at).and_then(|index| id(tabs, index)).map(Touch::Tab);
        let window = || self.strip().find(at).filter(|_| self.has_strip()).and_then(|index| id(windows, index));
        tab.or_else(|| window().map(Touch::Window))
    }

    /// Turns the signs of agents that work, which are added to `turning`. `above` goes over them.
    pub fn turn(&mut self, above: &[Mark], turning: &mut Vec<Mark>) {
        self.marks();
        let signs = [self.look.as_ref().map(|look| &look.signs), self.strip_look.as_ref().map(|look| &look.signs)];
        let Some((_, marks)) = &mut self.drawn else { return };
        signs.into_iter().flatten().for_each(|signs| signs.turn(marks, above, turning));
    }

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
                let (area, inside) = (self.search_area(), self.layout.inside);
                let look = self.look.insert(look);
                if has_row {
                    let Rows { tabs, tab, .. } = self.rows.shown();
                    marks.extend(row.marks(tabs, *tab, look));
                }
                if let Some(notice) = &self.notice {
                    marks.extend(announce(notice, self.layout.middle(), row.scale, look));
                }
                if let Some(search) = &self.search {
                    marks.extend(search.marks(area, row.scale, look));
                }
                if let Some((address, at_top)) = &self.address {
                    marks.extend(address::marks(address, inside, *at_top, row.scale, look));
                }
            }
            if let Some(area) = self.layout.block {
                let look = self.block_look.take().filter(|look| look.scale.total_cmp(&row.scale).is_eq());
                let look = self.block_look.insert(look.unwrap_or_else(|| block::Look::new(row.scale)));
                marks.extend(look.border(area, block::edge(self.lit)));
            }
            // It takes a moment to make, and a plain terminal doesn't need it before the first Control B.
            if (self.has_strip() || self.waits) && self.font_size > 0.0 {
                let look = self.strip_look.take();
                let mut look = look.unwrap_or_else(|| strip::Look::new(self.font_size));
                let hidden = Rows::default(); // only the light of Control B shows, as in a plain terminal
                let rows = if self.has_strip() { self.rows.shown() } else { &hidden };
                marks.extend(self.strip().marks(rows, self.waits, &mut look));
                self.strip_look = Some(look);
            }
            marks.extend(self.progress.map(|progress| line(progress, self.layout.top(row.scale), row.scale)));
            marks.extend(self.thumb());
            let calls = hides_a_call(self.rows.shown(), self.in_row(), self.status);
            if handle || calls {
                let middle = i16::try_from(row.width / 2).unwrap_or(i16::MAX);
                let scale = if row.scale < 1.5 { 1 } else { 2 };
                // Between the edge of the window and the tabs there's hardly any room.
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

    /// Takes the place of the mouse, if it's in the window.
    fn approach(&mut self, at: Option<LogicalPosition<f64>>) {
        let at = at.filter(|_| self.lent == 0);
        let target = at.and_then(|_| self.target());
        let on_panel = at.is_some_and(|at| self.is_on_panel(at));
        let on_search = at.is_some_and(|at| self.search.is_some() && self.is_on_search(at));
        let at = at.filter(|_| !self.bar && !self.is_full_screen());
        let width = f64::from(self.width()) / self.window.scale_factor();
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

    /// Moves the window, or does what a double click on a title bar does on this machine.
    fn grab(&self) {
        if self.grip.is_double_click() {
            system::double_click_bar(&self.window);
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

/// Whether somebody calls where no row says so: a tab, with this many in the row of tabs, or another window of the session
/// in front. The sign of a window is on its tab too, if that shows.
fn hides_a_call(rows: &Rows, in_row: usize, has_status: bool) -> bool {
    let calls = |target: &Target| target.state.is_some_and(signs::State::calls);
    let tabs = in_row == 0 && rows.tabs.iter().any(calls);
    let is_told = has_status || in_row > 1;
    tabs || !is_told && rows.windows.iter().any(|window| window.id != rows.window && calls(window))
}

fn is_in(area: [i32; 4], [x, y]: [f64; 2]) -> bool {
    let [left, top, width, height] = area.map(f64::from);
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

/// The shade behind a title, so that it can be read.
fn shade() -> Theme {
    if settings::now().theme.colors.is_light() { Theme::Light } else { Theme::Dark }
}

fn has_slipped(from: LogicalPosition<f64>, to: LogicalPosition<f64>) -> bool {
    (to.x - from.x).hypot(to.y - from.y) > SLIP
}

fn is_on_handle(at: LogicalPosition<f64>, width: f64) -> bool {
    (0.0..HANDLE.height).contains(&at.y) && (at.x - width / 2.0).abs() < HANDLE.width / 2.0
}

/// The progress of a program, along the top of the terminal, or a darker line all the way if the program doesn't know.
/// It never moves, since an animation would be drawn all the time, which costs more than most programs do.
fn line(Progress { state, percent }: Progress, [left, top, long]: [i32; 3], scale: f32) -> Mark {
    let Colors { palette: [_, red, _, yellow, blue, ..], background, .. } = settings::now().theme.colors;
    let color = match state {
        State::Going => blue,
        State::Failed => red,
        State::Paused => yellow,
    };
    let color = if percent.is_some() { color } else { mix(background, color, 0.5) };
    let width = long * i32::from(percent.unwrap_or(100).min(100)) / 100;
    let size = [u16::try_from(width).unwrap_or(0), if scale < 1.5 { 1 } else { 2 } * LINE];
    Mark { at: [left, top].map(|at| i16::try_from(at).unwrap_or(i16::MAX)), size, color, image: None }
}

/// Where the screen is in all that can be scrolled, to the right of the last column, or None at the end. It can't be
/// clicked. `right` and `top` are those of the terminal, which has this many rows of this height.
fn thumb(scrolled: Scrolled, [right, top]: [i32; 2], [rows, line]: [i32; 2], scale: f32) -> Option<Mark> {
    let whole = |length: f32| i64::from(row::whole(length * scale));
    let [top, rows, line] = [top, rows, line].map(i64::from);
    let (track, above, below) = (rows * line, i64::from(scrolled.above), i64::from(scrolled.below));
    let length = (track * rows / (above + rows + below).max(1)).max(whole(SHORTEST)).min(track);
    let at = [i64::from(right) - whole(ASIDE + THIN), top + (track - length) * above / (above + below).max(1)];
    let Colors { palette: [_, _, _, _, blue, ..], .. } = settings::now().theme.colors;
    (below > 0).then(|| Mark {
        at: at.map(|at| i16::try_from(at).unwrap_or(i16::MAX)),
        size: [whole(THIN), length].map(|length| u16::try_from(length).unwrap_or(0)),
        color: blue,
        image: None,
    })
}

/// Breaks the text into as few lines as `fits` allows. If there are too many, the last one has all the rest.
fn lines(text: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in text.split_whitespace() {
        let count = lines.len();
        match lines.last_mut() {
            Some(line) if count == LINES || fits(&format!("{line} {word}")) => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.into()),
        }
    }
    lines
}

/// A box with this text, in the middle of this area.
fn announce(text: &str, [left, top, room, high]: [i32; 4], scale: f32, look: &mut Look) -> Vec<Mark> {
    let [padding, tall, step] = [PADDING, TALL, STEP_DOWN].map(|length| i32::from(row::whole(length * scale)));
    let most = room - 2 * padding;
    let lines = lines(text, |line| look.labels.width(line) <= f64::from(most - 2 * padding));
    let widest = lines.iter().map(|line| look.labels.width(line)).fold(0.0, f64::max);
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    let width = (widest.ceil() as i32 + 2 * padding).min(most).max(0);
    let starts: Vec<_> = (0..).step_by(usize::try_from(step).unwrap_or(1).max(1)).take(lines.len()).collect();
    let height = tall + starts.last().copied().unwrap_or(0);
    let [left, top] = [left + (room - width) / 2, i32::midpoint(top, top + high) - height / 2];
    let mut marks = rounded([left, top], [width, height], &look.disc, row::tint(0.21));
    let room = [left + padding, left + width - padding].map(f64::from);
    for (line, start) in lines.iter().zip(starts) {
        let baseline = look.labels.baseline(top + start, tall);
        marks.extend(look.labels.center(line, room, baseline, row::tint(1.0)));
    }
    marks
}

/// Each dot is a square without its corners, which looks round at this size.
fn dots([middle, top]: [i16; 2], scale: i16, color: Rgb) -> [Mark; 6] {
    let size = DOT * scale.unsigned_abs();
    let corner = |step| [middle - size.cast_signed() / 2 + step * scale, top];
    let across = |[x, y]: [i16; 2]| Mark { at: [x, y + 1], size: [size, size - 2], color, image: None };
    let down = |[x, y]: [i16; 2]| Mark { at: [x + 1, y], size: [size - 2, size], color, image: None };
    let [left, center, right] = [-STEP, 0, STEP].map(corner);
    [across(left), down(left), across(center), down(center), across(right), down(right)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::origin;

    #[test]
    fn a_long_notice_has_lines_and_loses_no_word() {
        let of = |text: &str| lines(text, |line| line.len() <= 10);
        assert_eq!(of("not here"), ["not here"]);
        assert_eq!(of("This tab stays where it is"), ["This tab", "stays", "where it", "is"]);
        assert_eq!(of("a/very/long/folder there"), ["a/very/long/folder", "there"]);
        let long = "one two three ".repeat(20);
        assert_eq!((of(&long).len(), of(&long).join(" ")), (LINES, long.trim().into()));
    }

    #[test]
    fn a_notice_stays_inside_a_narrow_window() {
        let mut look = Look::new(1.0);
        let said = "This tab stays where it is. me@box: me can't write in /home/me/.local there, where Sofya goes";
        let mut high = |room| {
            let marks = announce(said, [0, 0, room, 400], 1.0, &mut look);
            let [left, right] = [
                marks.iter().map(|mark| mark.at[0]).min(),
                marks.iter().map(|mark| mark.at[0] + mark.size[0].cast_signed()).max(),
            ];
            assert!(left.unwrap() >= 0 && i32::from(right.unwrap()) <= room, "{left:?} {right:?}");
            let top = marks.iter().map(|mark| mark.at[1]).min().unwrap();
            marks.iter().map(|mark| mark.at[1] + mark.size[1].cast_signed()).max().unwrap() - top
        };
        let [wide, narrow] = [high(1200), high(300)];
        assert_eq!(wide, 30);
        assert!(narrow > 60, "{narrow}");
    }

    #[test]
    fn a_window_that_calls_is_told_by_the_dots_when_no_row_has_its_sign() {
        let target = |id, state| Target { id, state, ..Target::default() };
        let rows = |front: Option<signs::State>, other| Rows {
            tabs: vec![target(1, front.max(other))],
            tab: 1,
            windows: vec![target(1, front), target(2, other)],
            window: 1,
            ..Rows::default()
        };
        let calls = rows(None, Some(signs::State::Needs));
        assert!(hides_a_call(&calls, 1, false));
        assert!(!hides_a_call(&calls, 1, true), "the status line has it");
        assert!(!hides_a_call(&calls, 2, false), "its tab has it");
        assert!(hides_a_call(&calls, 0, true), "as without the row of tabs until now");
        assert!(!hides_a_call(&rows(Some(signs::State::Needs), None), 1, false), "one that its user sees");
        assert!(!hides_a_call(&rows(None, Some(signs::State::Works)), 1, false));
    }

    #[test]
    fn only_the_middle_of_the_top_moves_the_window() {
        let on = |x, y| is_on_handle(LogicalPosition::new(x, y), 960.0);
        assert!(on(480.0, 0.0) && on(436.0, 13.9) && on(524.0, 7.0));
        assert!(!on(434.0, 7.0) && !on(526.0, 7.0), "beside it");
        assert!(!on(480.0, 14.0), "below it");
    }

    #[test]
    fn progress_is_a_line_below_the_tabs_as_long_as_what_is_done() {
        let mark =
            |state, percent, tabs| line(Progress { state, percent }, [0, row::height(tabs, 2.0).into(), 1000], 2.0);
        assert_eq!(mark(State::Going, Some(25), 1).size, [250, 4]);
        let busy = mark(State::Going, None, 1);
        assert_eq!(busy.size, [1000, 4], "that's all it knows");
        assert_ne!(busy.color, mark(State::Going, Some(100), 1).color, "and it doesn't look done");
        assert_eq!(mark(State::Going, Some(255), 1).size, [1000, 4]);
        assert_eq!(mark(State::Paused, Some(25), 2).at, [0, row::height(2, 2.0)]);
        assert_ne!(mark(State::Failed, None, 1).color, mark(State::Going, None, 1).color);
    }

    #[test]
    fn a_screen_that_is_not_at_the_end_has_a_mark_beside_its_letters() {
        let at = |scrolled, tabs, rows| thumb(scrolled, [1920, origin(tabs, 2.0)[1].into()], [rows, 32], 2.0);
        let mark = |above, below, tabs| at(Scrolled { above, below }, tabs, 36).unwrap();
        for tabs in [1, 2] {
            let [left, top] = origin(tabs, 2.0);
            for (above, below) in [(0, 1), (1, 1), (0, 30_000), (15_000, 15_000), (30_000, 1), (u32::MAX, u32::MAX)] {
                let Mark { at: [x, y], size: [width, height], .. } = mark(above, below, tabs);
                assert!(x >= 1920 - left && x + width.cast_signed() < 1920, "{x} is under a letter, or out of sight");
                assert!(
                    y >= top && y + height.cast_signed() <= top + 36 * 32 && height >= 56,
                    "{y}, and {height} high"
                );
            }
        }
        let far = [(0, 90), (30, 60), (89, 1)].map(|(above, below)| mark(above, below, 1).at[1]);
        assert!(far[0] == 16 && far.is_sorted_by(|one, next| one < next), "{far:?}");
        assert!(mark(0, 40, 1).size[1] > mark(0, 400, 1).size[1], "the more there is, the shorter");
        let one_line = at(Scrolled { above: 5, below: 5 }, 1, 1).unwrap();
        assert_eq!((one_line.at[1], one_line.size[1]), (16, 32), "all that there is, in a window with one line");
        assert_eq!(at(Scrolled { above: 90, below: 0 }, 1, 36), None, "at the end there's none");
    }

    #[test]
    fn a_click_on_the_handle_may_shake_a_little() {
        let slips = |x, y| has_slipped(LogicalPosition::new(480.0, 7.0), LogicalPosition::new(x, y));
        assert!(!slips(480.0, 7.0) && !slips(482.0, 9.0));
        assert!(slips(484.0, 7.0) && slips(480.0, 11.0));
    }
}
