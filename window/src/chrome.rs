//! What surrounds the terminal: the title bar, the row of tabs, the row with the panes of a session, and the handle
//! that moves a window without a bar.

use std::{
    mem,
    sync::Arc,
    time::{Duration, Instant},
};

use sofya_wire::{Colors, Progress, Rgb, Scrolled, State};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, WindowEvent},
    window::{CursorIcon, Theme, Window, WindowAttributes},
};

use crate::{
    address, block,
    dots::{self, Said},
    header::{self, Button},
    keys::Shortcut,
    layout::{Floor, Layout, Line, Place},
    line,
    painter::Mark,
    panel::changes_in,
    row::{self, Look, Row, Slot, Wanted, rounded, tint},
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
/// From the top to its dots, which are above the first row, so that they never cover a letter. With several terminals
/// below it's a bit more.
const DROP: i16 = 3;
const ABOVE: i16 = 5;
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
/// The least width of a terminal where it has only the room of that.
const READABLE: f32 = 300.0;
/// A tab opens when something has been carried over it for this long.
const OPENS: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq)]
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
    /// A click on the header of this terminal, or on one of its buttons.
    Header(u32, Option<Button>),
    /// The line between these two terminals goes with the mouse: how much of the room the first part has now.
    Line([u32; 2], f64),
    /// The button is up, and the line stays there.
    LineStays([u32; 2], f64),
    /// This terminal goes with the mouse, which is here, in pixels.
    Carry(u32, [f64; 2]),
    /// The button is up there.
    Drop(u32, [f64; 2]),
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
    /// The header of this one, and the button there.
    Header(u32, Option<Button>),
    /// The line between two of them.
    Line(Line),
    Tabs,
    Windows,
    Search,
    /// The handle, also where it's over a tab.
    Handle,
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Dragged {
    /// The tab in front, and whether it's held yet. Not until the mouse moves, and only if it's still where it was
    /// pressed: the tabs may change while the button is down, and then another one is there.
    Tab(bool),
    /// A pane of the session, held this far from its left. None until the mouse moves: a press also shows an order that
    /// waited, which may have another one here.
    Window(u64, Option<f64>),
    /// The line between two terminals, and how much the first part has since it moved.
    Line([u32; 2], Option<f64>),
    /// A terminal, by its header.
    Pane(u32),
}

/// What the mouse has in its hand, far out of its own row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pulled {
    Tab,
    Window,
}

/// Where a terminal that is carried would land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    /// There, in pixels. True if the one that is there comes to its place.
    In([i32; 4], bool),
    /// In the tab with this id.
    Tab(u64),
    /// In a tab before the one that has this place now. True if that tab is a new one.
    Between(usize, bool),
    /// Nowhere, since there's no room for it under the mouse.
    Nowhere,
}

/// What is over a terminal.
#[derive(Debug, Default)]
struct Over {
    pane: u32,
    /// Why there's nothing to type in.
    notice: Option<String>,
    progress: Option<Progress>,
    scrolled: Scrolled,
}

/// The size of the window, its scale, and whether the handle shows.
type Pose = (PhysicalSize<u32>, f32, bool);

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Chrome {
    window: Arc<Window>,
    grip: Grip,
    bar: bool,
    /// Whether the button of the title bar is drawn for a panel that is beside the terminal.
    pinned: bool,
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
    /// One for each terminal that shows, in no order.
    over: Vec<Over>,
    dots: Vec<(u32, Said)>,
    /// What the header under the mouse says, and when a time in it changes.
    header: header::Said,
    changes: Option<Instant>,
    wanted: Wanted,
    /// Whether its user wants the status line, where there's one.
    status: bool,
    search: Option<Shown>,
    /// The address of the link under the mouse, whether it shows at the top, and the pane where it is.
    address: Option<(address::Shown, bool, u32)>,
    look: Option<Look>,
    block_look: Option<block::Look>,
    dots_look: Option<dots::Look>,
    header_look: Option<header::Look>,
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
    landing: Option<Landing>,
    /// The tabs where that one can't go.
    barred: Vec<u64>,
    /// The tab that opens soon, since something is carried over it, and when.
    opens: Option<(u64, Instant)>,
    /// The button that went down, and the terminal that it's of. It counts if it's still under the mouse when it's up.
    held: Option<(u32, Button)>,
    /// How many buttons went down on the terminal. It has the mouse until all are up.
    lent: u8,
}

impl Chrome {
    pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
        system::attributes(attributes).with_theme(Some(shade()))
    }

    /// `take_drop` gets what is dropped into the window, and where: in points, from the corner at the top left.
    pub fn new(
        window: Arc<Window>,
        take_drop: impl Fn(Vec<Piece>, [f64; 2]) + Send + 'static,
        click: impl Fn(Shortcut) + 'static,
    ) -> Self {
        system::dress_new(&window, take_drop, click);
        Self {
            window,
            pinned: false,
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
            over: vec![],
            dots: vec![],
            header: header::Said::default(),
            changes: None,
            wanted: Wanted::Shown,
            status: true,
            search: None,
            address: None,
            look: None,
            block_look: None,
            dots_look: None,
            header_look: None,
            strip_look: None,
            lengths: Lengths::default(),
            drawn: None,
            near: false,
            under: Under::Terminal,
            mouse: LogicalPosition::new(0.0, 0.0),
            inside: false,
            pressed: None,
            dragged: None,
            landing: None,
            barred: vec![],
            opens: None,
            held: None,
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
            Dragged::Tab(_) => shown.tabs.len() == before.tabs.len(),
            Dragged::Window(id, _) => shown.windows.iter().any(|window| window.id == *id),
            Dragged::Line(..) | Dragged::Pane(_) => true, // the layout knows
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

    /// Whether the session in front has what a status line lists.
    #[cfg(target_os = "macos")]
    pub const fn lists_windows(&self) -> bool {
        !self.rows.shown().windows.is_empty()
    }

    pub const fn wants_status(&self) -> bool {
        self.status
    }

    /// Shows or hides the status line, in every tab of this window.
    pub fn show_status(&mut self, shows: bool) {
        self.status = shows;
        if matches!(self.dragged, Some(Dragged::Window(..))) {
            self.dragged = None; // it has nowhere to go now
        }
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
            self.over.retain(|over| self.layout.places().any(|place| place.pane == over.pane));
            self.drawn = None;
            self.follow_layout();
        }
    }

    /// What was under the mouse may be elsewhere now, and something else there, as the button of another terminal. A
    /// click would be meant for what was there before.
    fn follow_layout(&mut self) {
        if let Some(Dragged::Line(between, _)) = self.dragged
            && self.line(between).is_none()
        {
            self.dragged = None; // one of them ended
        }
        if matches!(self.under, Under::Header(..) | Under::Line(_)) && self.dragged.is_none() {
            self.unsure = true;
            self.held = None;
            self.approach(self.inside.then_some(self.mouse));
            // The same header may now be of a terminal with nowhere to go, or of one that has again.
            self.window.set_cursor(cursor(self.under, self.has_several()));
        }
    }

    fn has_several(&self) -> bool {
        self.layout.places().nth(1).is_some()
    }

    /// The terminal that goes with the mouse.
    pub const fn carried(&self) -> Option<u32> {
        if let Some(Dragged::Pane(pane)) = self.dragged { Some(pane) } else { None }
    }

    /// The tab or the window that goes with the mouse, once that is farther from its row than the row is high.
    pub fn pulled(&self) -> Option<Pulled> {
        let [_, y] = self.at();
        match self.dragged? {
            Dragged::Tab(_) => (y > f64::from(2 * self.row().depth())).then_some(Pulled::Tab),
            Dragged::Window(..) => {
                let Floor { at: [_, top], cell: [_, height], .. } = self.layout.floor;
                (y < f64::from(top - height)).then_some(Pulled::Window)
            }
            Dragged::Line(..) | Dragged::Pane(_) => None,
        }
    }

    /// From now on the mouse carries this terminal, and no tab or window. `said` is what goes with the mouse.
    pub fn lift(&mut self, pane: u32, said: header::Said) {
        (self.dragged, self.header, self.drawn) = (Some(Dragged::Pane(pane)), said, None);
        self.window.set_cursor(CursorIcon::Grabbing);
        self.window.request_redraw();
    }

    /// The line that goes with the mouse, and how much of the room it gives to what is before it.
    pub const fn moved_line(&self) -> Option<([u32; 2], f64)> {
        if let Some(Dragged::Line(between, Some(share))) = self.dragged { Some((between, share)) } else { None }
    }

    /// Takes where that one would land, the tabs where it can't, and the one under it that opens if the mouse stays.
    pub fn show_landing(&mut self, landing: Option<Landing>, barred: Vec<u64>, opens: Option<u64>) {
        (self.landing, self.barred) = (landing, barred);
        let before = self.opens.filter(|(tab, _)| Some(*tab) == opens);
        self.opens = before.or_else(|| Some((opens?, Instant::now() + OPENS)));
        self.drawn = None;
        self.window.request_redraw();
    }

    pub fn opens_at(&self) -> Option<Instant> {
        self.opens.map(|(_, when)| when)
    }

    /// The tab that it's time to open. It's told once.
    pub fn opened(&mut self, now: Instant) -> Option<u64> {
        self.opens.take_if(|(_, when)| *when <= now).map(|(tab, _)| tab)
    }

    /// Ends what the mouse does with a terminal or a line, as its user gives up. False if it does none of that.
    pub fn give_up(&mut self) -> bool {
        let gives_up = matches!(self.dragged, Some(Dragged::Pane(_) | Dragged::Line(..)));
        if gives_up {
            self.put_down();
        }
        gives_up
    }

    fn put_down(&mut self) {
        (self.dragged, self.landing, self.opens, self.drawn) = (None, None, None, None);
        self.approach(self.inside.then_some(self.mouse));
        self.window.set_cursor(cursor(self.under, self.has_several()));
        self.window.request_redraw();
    }

    fn line(&self, between: [u32; 2]) -> Option<&Line> {
        self.layout.lines().iter().find(|line| line.between == between)
    }

    /// The terminal whose header shows.
    pub const fn headed(&self) -> Option<u32> {
        if let Under::Header(pane, _) = self.under { Some(pane) } else { None }
    }

    /// Takes what the header that shows says.
    pub fn say_in_header(&mut self, said: header::Said) {
        if said != self.header {
            self.header = said;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// Takes the header away until the mouse moves, since it's over a row that its user wants to see.
    pub fn hide_header(&mut self) {
        if matches!(self.under, Under::Header(..)) {
            self.under = Under::Terminal;
            self.window.set_cursor(CursorIcon::Text);
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// When a time in the header changes, if it shows one.
    pub fn header_ticks(&self) -> Option<Instant> {
        self.changes.filter(|_| self.headed().is_some())
    }

    /// Whether that time has come, and the header has to be painted again. It's true once for each change.
    pub fn tick(&mut self, now: Instant) -> bool {
        let is_time = self.changes.take_if(|changes| *changes <= now).is_some() && self.headed().is_some();
        if is_time {
            self.drawn = None;
        }
        is_time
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

    fn over(&mut self, pane: u32) -> &mut Over {
        let at = self.over.iter().position(|over| over.pane == pane).unwrap_or_else(|| {
            self.over.push(Over { pane, ..Over::default() });
            self.over.len() - 1
        });
        &mut self.over[at]
    }

    /// What is behind a terminal whose background isn't that of the window. Where one that is carried would land
    /// has nothing here: a program that paints its own cells would cover it, and the light would be there over some
    /// terminals and not over others.
    pub fn behind(&mut self, place: &Place, color: Option<Rgb>) -> Vec<Mark> {
        let look = self.block_look();
        place.block.zip(color).map_or_default(|(area, color)| look.fill(area, color))
    }

    fn block_look(&mut self) -> &block::Look {
        let scale = self.scale();
        let look = self.block_look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        self.block_look.insert(look.unwrap_or_else(|| block::Look::new(scale)))
    }

    pub fn show_notice(&mut self, pane: u32, notice: Option<String>) {
        let over = self.over(pane);
        if notice != over.notice {
            over.notice = notice;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    pub fn show_progress(&mut self, pane: u32, progress: Option<Progress>) {
        let over = self.over(pane);
        if progress != over.progress {
            over.progress = progress;
            self.drawn = None; // the caller paints
        }
    }

    /// Takes what the dots of each terminal say, where there are several. None has any if it's the only one.
    pub fn show_dots(&mut self, dots: Vec<(u32, Said)>) {
        if dots != self.dots {
            self.dots = dots;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// At the end of the output each new line changes `above`, but there's nothing to draw.
    pub fn show_scrolled(&mut self, pane: u32, scrolled: Scrolled) {
        let before = mem::replace(&mut self.over(pane).scrolled, scrolled);
        if self.thumb(pane, scrolled) != self.thumb(pane, before) {
            self.drawn = None; // the caller paints
        }
    }

    fn thumb(&self, pane: u32, scrolled: Scrolled) -> Option<Mark> {
        let &Place { inside: [left, _, width, _], origin: [_, top], grid, .. } = self.layout.place(pane);
        let line = i32::from(grid.cell[1]);
        thumb(scrolled, [left + width, top.into()], [grid.rows.into(), line], self.scale())
    }

    pub fn show_search(&mut self, search: Option<Shown>) {
        if search != self.search {
            self.search = search;
            self.drawn = None;
            self.window.request_redraw();
        }
    }

    /// Shows the address of the link under the mouse, which is over this pane, away from the mouse.
    pub fn show_address(&mut self, pane: u32, address: Option<&str>) {
        let [_, top, _, height] = self.layout.place(pane).inside;
        let mouse = self.mouse.y * self.window.scale_factor();
        let is_under = address::is_under(mouse, top + height, self.scale());
        let address = address.map(|address| (address::readable(address), is_under, pane));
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
        search::area(self.layout.front().inside, self.scale())
    }

    /// Tells the button of the title bar whether a click would hide the panel beside the terminal, or show it.
    pub fn show_pin(&mut self, is_open: bool) {
        if self.pinned != is_open {
            self.pinned = is_open;
            system::show_pin(&self.window, is_open);
        }
    }

    /// Shows or hides the title bar. The size of the window stays, so the terminal's changes.
    pub fn toggle_bar(&mut self) {
        // In full screen there's no bar, and its user would only see the change much later.
        if !self.is_full_screen() && system::set_bar(&self.window, !self.bar) {
            self.bar = !self.bar;
            self.approach(None);
        }
    }

    #[cfg(target_os = "macos")]
    pub const fn has_bar(&self) -> bool {
        self.bar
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
                let is_moved = mouse != self.mouse;
                if is_moved {
                    self.take_hold();
                    self.unsure = false;
                    self.mouse = mouse;
                    self.rows.moved(self.target().is_some(), Instant::now());
                }
                if self.pressed.is_some_and(|from| has_slipped(from, self.mouse)) {
                    self.pressed = None;
                    match self.under {
                        Under::Header(pane, _) if self.has_several() => {
                            self.dragged = Some(Dragged::Pane(pane));
                            self.window.set_cursor(CursorIcon::Grabbing);
                        }
                        Under::Header(..) => {}
                        _ => self.drag(),
                    }
                }
                if let Some(dragged) = self.dragged {
                    if matches!(dragged, Dragged::Line(..)) && !is_moved {
                        return Touch::Taken;
                    }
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
                if self.carried().is_none() {
                    self.approach(None);
                }
                Touch::Through
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => self.press(*button),
            WindowEvent::MouseInput { state: ElementState::Released, .. } => {
                if let Some(pane) = self.carried() {
                    self.put_down();
                    return Touch::Drop(pane, self.at());
                }
                if let Some(Dragged::Line(between, share)) = self.dragged.take() {
                    self.drawn = None; // without how much each side has
                    self.window.request_redraw();
                    self.approach(self.inside.then_some(self.mouse));
                    return share.map_or(Touch::Taken, |share| Touch::LineStays(between, share));
                }
                if self.lent > 0 {
                    self.lent -= 1;
                    return Touch::Through;
                }
                if let Some((pane, button)) = self.held.take() {
                    let is_there = self.under == Under::Header(pane, Some(button));
                    return if is_there { Touch::Header(pane, Some(button)) } else { Touch::Taken };
                }
                let clicked = self.pressed.take().and_then(|_| self.target());
                clicked.unwrap_or(Touch::Taken)
            }
            _ => Touch::Through,
        }
    }

    /// A click becomes a drag, from where the mouse still is. A tab that is no longer there is let go: the one in
    /// front would jump to the mouse.
    fn take_hold(&mut self) {
        let x = self.mouse.x * self.window.scale_factor();
        let Rows { tabs, tab, windows, .. } = self.rows.shown();
        match self.dragged {
            Some(Dragged::Tab(false)) => {
                let is_there = tabs.get(self.row().nearest(x)).is_some_and(|under| under.id == *tab);
                self.dragged = is_there.then_some(Dragged::Tab(true));
            }
            Some(Dragged::Window(id, None)) => {
                let index = windows.iter().position(|window| window.id == id).unwrap_or(0);
                self.dragged = Some(Dragged::Window(id, Some(self.strip().hold(index, x))));
            }
            _ => {}
        }
    }

    /// Where something that is dragged goes, with the mouse where it is now.
    fn pull(&mut self, dragged: Dragged) -> Touch {
        if let Dragged::Pane(pane) = dragged {
            return Touch::Carry(pane, self.at());
        }
        if let Dragged::Line(between, before) = dragged {
            let at = self.at();
            let share = self.line(between).and_then(|line| line.share(at));
            self.dragged = Some(Dragged::Line(between, share.or(before)));
            self.drawn = None; // what it says is beside the mouse
            self.window.request_redraw();
            return share.map_or(Touch::Taken, |share| Touch::Line(between, share));
        }
        let x = self.mouse.x * self.window.scale_factor();
        let Rows { tabs, tab, windows, .. } = self.rows.shown();
        let (targets, own, place) = match dragged {
            Dragged::Tab(true) => (tabs, *tab, self.row().nearest(x)),
            Dragged::Window(id, Some(held)) => {
                let index = windows.iter().position(|window| window.id == id).unwrap_or(0);
                (windows, id, self.strip().place(index, x - held))
            }
            Dragged::Tab(false) | Dragged::Window(_, None) | Dragged::Line(..) | Dragged::Pane(_) => {
                return Touch::Taken;
            }
        };
        if targets.get(place).is_none_or(|target| target.id == own) {
            return Touch::Taken; // it's there already
        }
        let left = targets.iter().map(|target| target.id).filter(|id| *id != own).take(place).collect();
        if matches!(dragged, Dragged::Tab(_)) { Touch::Move(left) } else { Touch::MoveWindow { window: own, left } }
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
                self.dragged = Some(Dragged::Tab(false));
                return tab;
            }
            (Under::Windows, Some(Touch::Window(id))) => {
                self.dragged = Some(Dragged::Window(id, None));
                return Touch::Window(id);
            }
            (Under::Header(..) | Under::Line(_), _) if button != MouseButton::Left => {}
            (Under::Header(pane, Some(button)), _) => self.held = Some((pane, button)),
            (Under::Header(pane, None), _) => {
                self.pressed = Some(self.mouse); // it may still be to carry it
                return Touch::Header(pane, None);
            }
            (Under::Line(line), _) => {
                let share = self.grip.is_double_click().then_some(0.5);
                self.dragged = Some(Dragged::Line(line.between, share));
                self.drawn = None;
                self.window.request_redraw();
                return share.map_or(Touch::Taken, |share| Touch::Line(line.between, share));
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
        let header = self.header_marks(); // first, since what it says may have changed
        // With several terminals it has a place of its own, where it always shows.
        let is_above = !self.bar && self.row().tabs < 2 && !self.dots.is_empty();
        // What is carried brings the tabs to where these dots are.
        let handle = (self.near || is_above) && !self.is_full_screen() && self.carried().is_none();
        let size = self.window.inner_size();
        let key = (size, row.scale, handle);
        if self.drawn.as_ref().is_none_or(|(old, _)| *old != key) {
            let mut marks = vec![];
            let has_row = row::height(row.tabs, row.scale) > 0;
            let has_notice = self.over.iter().any(|over| over.notice.is_some());
            if has_row || self.search.is_some() || self.address.is_some() || has_notice {
                let look = self.look.take().filter(|look| look.scale.total_cmp(&row.scale).is_eq());
                let look = look.unwrap_or_else(|| Look::new(row.scale));
                let area = self.search_area();
                let room = [self.width(), size.height].map(|length| i32::try_from(length).unwrap_or(i32::MAX));
                let look = self.look.insert(look);
                if has_row {
                    let Rows { tabs, tab, .. } = self.rows.shown();
                    marks.extend(row.marks(tabs, *tab, look));
                }
                for Over { pane, notice, .. } in &self.over {
                    let area = self.layout.middle(self.layout.place(*pane));
                    marks.extend(notice.iter().flat_map(|notice| announce(notice, area, room, row.scale, look)));
                }
                if let Some(search) = &self.search {
                    marks.extend(search.marks(area, row.scale, look));
                }
                if let Some((address, at_top, pane)) = &self.address {
                    let inside = self.layout.place(*pane).inside;
                    marks.extend(address::marks(address, inside, *at_top, row.scale, look));
                }
            }
            let mut borders = vec![];
            for (_, area, lit) in self.layout.clone().lit_blocks(self.lit) {
                borders.extend(self.block_look().border(area, block::edge(lit)));
            }
            let (dots, lines, carried) = (self.dots_of_terminals(), self.line_marks(), self.carried_marks());
            let mut status = vec![];
            // It takes a moment to make, and a plain terminal doesn't need it before the first Control B.
            if (self.has_strip() || self.waits) && self.font_size > 0.0 {
                let look = self.strip_look.take();
                let mut look = look.unwrap_or_else(|| strip::Look::new(self.font_size));
                let hidden = Rows::default(); // only the light of Control B shows, as in a plain terminal
                let rows = if self.has_strip() { self.rows.shown() } else { &hidden };
                status = self.strip().marks(rows, self.waits, &mut look);
                self.strip_look = Some(look);
            }
            marks.extend(among(header, borders, dots, lines, status, carried));
            for over in &self.over {
                let top = self.layout.place(over.pane).top(row.scale);
                marks.extend(over.progress.map(|progress| line(progress, top, row.scale)));
                marks.extend(self.thumb(over.pane, over.scrolled));
            }
            let calls = hides_a_call(self.rows.shown(), self.in_row(), self.status);
            if handle || calls {
                let middle = i16::try_from(row.width / 2).unwrap_or(i16::MAX);
                let scale = dots::step(row.scale);
                // Between the edge of the window and the tabs there's hardly any room.
                let drop = match (row.tabs > 1, is_above) {
                    (true, _) => scale / 2,
                    (false, true) => ABOVE * scale,
                    (false, false) => DROP * scale,
                };
                marks.extend(dots::of_window([middle, drop], row.scale, calls, is_above));
            }
            self.drawn = Some((key, marks));
        }
        self.drawn.as_ref().map_or(&[], |(_, marks)| marks)
    }

    fn dots_of_terminals(&mut self) -> Vec<Mark> {
        if self.dots.is_empty() {
            return vec![];
        }
        let (scale, headed) = (self.scale(), self.headed().filter(|_| self.carried().is_none()));
        let look = self.dots_look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        let look = self.dots_look.insert(look.unwrap_or_else(|| dots::Look::new(scale)));
        // Also over a header, where they say that it can be held.
        let said = |its: u32| said_of(&self.dots, headed, its);
        let blocks = self.layout.lit_blocks(self.lit).filter_map(|(pane, area, lit)| Some((area, said(pane)?, lit)));
        blocks.flat_map(|(area, said, lit)| look.marks(area, said, lit)).collect()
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
        let among = at.and_then(|_| self.among_terminals());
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
            among.unwrap_or(Under::Terminal)
        };
        let ours = under != Under::Terminal;
        let several = self.has_several();
        if cursor(under, several) != cursor(self.under, several) {
            self.window.set_cursor(cursor(under, several));
        }
        if under != self.under {
            if [under, self.under].iter().any(|one| matches!(one, Under::Header(..) | Under::Line(_))) {
                self.drawn = None;
                self.window.request_redraw();
            }
            self.under = under;
        }
        if ours {
            self.window.set_cursor_visible(true); // a key may have hidden it
        }
        if near != self.near {
            self.near = near;
            self.window.request_redraw();
        }
    }

    /// The header or the line under the mouse, where there are several terminals. Once a header shows, the mouse keeps
    /// it anywhere on it.
    fn among_terminals(&self) -> Option<Under> {
        if self.dots.is_empty() {
            return None;
        }
        let at: [f64; 2] = self.mouse.to_physical::<f64>(self.window.scale_factor()).into();
        if let Some(line) = self.layout.lines().iter().find(|line| is_in(line.area, at)) {
            return Some(Under::Line(*line));
        }
        let scale = self.scale();
        self.layout.places().find_map(|place| {
            if self.search.is_some() && place.pane == self.layout.front().pane {
                return None; // its bar is there
            }
            let area = header::area(place, scale)?;
            let reach = if self.headed() == Some(place.pane) { area } else { header::door(place, scale)? };
            is_in(reach, at).then(|| Under::Header(place.pane, header::find(area, at[0], scale)))
        })
    }

    /// Where the mouse is, in pixels.
    pub fn at(&self) -> [f64; 2] {
        self.mouse.to_physical::<f64>(self.window.scale_factor()).into()
    }

    /// What goes with the mouse in the place of the terminal that it carries, and the border of where that would land.
    fn carried_marks(&mut self) -> Vec<Mark> {
        if self.carried().is_none() {
            return vec![];
        }
        let (at, scale) = (self.at(), self.scale());
        let to = match self.landing {
            Some(Landing::In(_, true)) => "\u{2192} swap places".into(),
            Some(Landing::Tab(id)) => {
                let tab = self.rows.shown().tabs.iter().find(|tab| tab.id == id);
                tab.map_or_default(|tab| format!("\u{2192} {}", tab.text))
            }
            Some(Landing::Between(_, true)) => "\u{2192} new tab".into(),
            Some(Landing::Nowhere) => "no room there".into(),
            _ => String::new(),
        };
        let mut marks = vec![];
        if let Some(Landing::In(zone, _)) = self.landing {
            let tabs = self.carried_row().depth();
            marks.extend(lands(self.block_look(), zone, tabs, &settings::now().theme.colors));
        }
        marks.extend(self.tabs_marks());
        let room = [self.width(), self.window.inner_size().height];
        let look = self.header_look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        let look = self.header_look.insert(look.unwrap_or_else(|| header::Look::new(scale)));
        marks.extend(look.carried(at, room, &self.header, &to));
        marks
    }

    /// The tabs while something is carried, which also come over a window that shows none.
    fn tabs_marks(&mut self) -> Vec<Mark> {
        let (row, scale) = (self.carried_row(), self.scale());
        let look = self.look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        let look = self.look.insert(look.unwrap_or_else(|| Look::new(scale)));
        let Rows { tabs, tab, .. } = self.rows.shown();
        let on = if let Some(Landing::Tab(id)) = self.landing { id } else { *tab };
        let wide = i32::try_from(row.width).unwrap_or(i32::MAX);
        let mut marks = vec![block::solid([0, 0, wide, row.depth()], settings::now().theme.colors.background)];
        marks.extend(row.marks_for(tabs, [*tab, on], &self.barred, look));
        if let Some(Landing::Between(index, _)) = self.landing {
            marks.push(block::solid(row.line(index), tint(1.0)));
        }
        marks
    }

    fn carried_row(&self) -> Row {
        Row { tabs: self.rows.shown().tabs.len(), ..self.row() }
    }

    /// Where what is carried is over the tabs, and the ids of these. The first number is how much of the top they take.
    pub fn slot(&self) -> (i32, Option<Slot>, Vec<u64>) {
        let row = self.carried_row();
        (row.depth(), row.slot(self.at()), self.rows.shown().tabs.iter().map(|tab| tab.id).collect())
    }

    /// The header under the mouse.
    fn header_marks(&mut self) -> Vec<Mark> {
        self.changes = None;
        let Under::Header(pane, button) = self.under else { return vec![] };
        if self.carried().is_some() {
            return vec![];
        }
        let scale = self.scale();
        let Some(area) = header::area(self.layout.place(pane), scale) else { return vec![] };
        let now = header::now();
        self.changes = self.header.since.map(|since| Instant::now() + changes_in(since, now));
        let look = self.header_look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        let look = self.header_look.insert(look.unwrap_or_else(|| header::Look::new(scale)));
        look.marks(area, &self.header, button, now)
    }

    /// The line under the mouse, and how much each side has while it's dragged.
    fn line_marks(&mut self) -> Vec<Mark> {
        let dragged =
            if let Some(Dragged::Line(between, _)) = self.dragged { self.line(between).copied() } else { None };
        let under = if let Under::Line(line) = self.under { Some(line) } else { None };
        let Some(line) = dragged.or(under) else { return vec![] };
        let scale = self.scale();
        let mut marks = vec![line::mark(&line, scale)];
        if dragged.is_some() {
            let grids = line.between.map(|pane| self.layout.place(pane).grid);
            let at = self.mouse.to_physical::<f64>(self.window.scale_factor()).into();
            let look = self.look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
            let look = self.look.insert(look.unwrap_or_else(|| Look::new(scale)));
            marks.extend(line::counts(&line, grids, at, look));
        }
        marks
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

/// How the mouse looks over this. A header is what a terminal is carried by, so a hand says that it can be held: not
/// over its buttons, which are clicked, and not where the terminal has `several` no more and nowhere to go.
const fn cursor(under: Under, several: bool) -> CursorIcon {
    match under {
        Under::Terminal => CursorIcon::Text,
        Under::Line(Line { down: false, .. }) => CursorIcon::ColResize,
        Under::Line(_) => CursorIcon::RowResize,
        Under::Header(_, None) if several => CursorIcon::Grab,
        _ => CursorIcon::Default,
    }
}

/// What is among several terminals and under them, the later over the earlier. A header is under the border, whose
/// corners are round, and under the dots, which say that it can be held. What is carried is over them all, and over
/// the status line too: its name goes with the mouse as far down as that.
fn among(
    header: Vec<Mark>,
    borders: Vec<Mark>,
    dots: Vec<Mark>,
    lines: Vec<Mark>,
    status: Vec<Mark>,
    carried: Vec<Mark>,
) -> Vec<Mark> {
    [header, borders, dots, lines, status, carried].concat()
}

/// What the dots of this terminal say, if it has them. Over its header they say nothing of those that it hides.
fn said_of(dots: &[(u32, Said)], headed: Option<u32>, pane: u32) -> Option<Said> {
    let (_, said) = dots.iter().find(|(its, _)| *its == pane)?;
    Some(if headed == Some(pane) { said.over_header() } else { *said })
}

/// What shows where a terminal that is carried would land, with the tabs this deep over the top of the window. It's
/// over everything: under the letters, a program that paints its own cells covered it, and it was there over some
/// terminals and not over others.
fn lands(look: &block::Look, zone: [i32; 4], tabs: i32, colors: &Colors) -> Vec<Mark> {
    look.lands(below(zone, tabs), block::lands(colors))
}

/// What of this area is below the tabs, which are over the top of the window while something is carried: the border
/// of where that lands has its top there, and isn't cut by them.
fn below([left, top, width, height]: [i32; 4], tabs: i32) -> [i32; 4] {
    let under = (tabs - top).clamp(0, height);
    [left, top + under, width, height - under]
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

/// A box with this text, in the middle of this area. Over a narrow terminal it takes some of what is beside that, and
/// it's never out of the window, whose size is `all`.
fn announce(text: &str, [left, top, room, high]: [i32; 4], all: [i32; 2], scale: f32, look: &mut Look) -> Vec<Mark> {
    let [padding, tall, step, readable] =
        [PADDING, TALL, STEP_DOWN, READABLE].map(|length| i32::from(row::whole(length * scale)));
    let wide = room.max(readable.min(all[0]));
    let left = (left + (room - wide) / 2).clamp(0, (all[0] - wide).max(0));
    let room = wide;
    let most = room - 2 * padding;
    let lines = lines(text, |line| look.labels.width(line) <= f64::from(most - 2 * padding));
    let widest = lines.iter().map(|line| look.labels.width(line)).fold(0.0, f64::max);
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    let width = (widest.ceil() as i32 + 2 * padding).min(most).max(0);
    let starts: Vec<_> = (0..).step_by(usize::try_from(step).unwrap_or(1).max(1)).take(lines.len()).collect();
    let height = tall + starts.last().copied().unwrap_or(0);
    let top = (i32::midpoint(top, top + high) - height / 2).clamp(0, (all[1] - height).max(0));
    let left = left + (room - width) / 2;
    let mut marks = rounded([left, top], [width, height], &look.disc, tint(0.21));
    let room = [left + padding, left + width - padding].map(f64::from);
    for (line, start) in lines.iter().zip(starts) {
        let baseline = look.labels.baseline(top + start, tall);
        marks.extend(look.labels.center(line, room, baseline, tint(1.0)));
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::origin;

    #[test]
    fn where_a_terminal_would_land_has_a_border_that_is_seen_and_a_little_of_its_color_inside() {
        let colors = settings::now().theme.colors.clone();
        let marks = lands(&block::Look::new(2.0), [16, 16, 900, 600], 60, &colors);
        let edge = |axis: usize, far: bool| {
            let ends =
                marks.iter().map(|mark| i32::from(mark.at[axis]) + if far { i32::from(mark.size[axis]) } else { 0 });
            if far { ends.max() } else { ends.min() }
        };
        let around = [edge(0, false), edge(1, false), edge(0, true), edge(1, true)].map(Option::unwrap);
        assert_eq!(around, [16, 60, 916, 616], "all of it, from below the tabs");
        let color = block::lands(&colors);
        assert!(marks.iter().all(|mark| mark.color == color) && color != block::edge(true), "not a border at rest");
        let sides = marks.iter().filter(|mark| mark.image.is_none() && mark.at == [16, 76]);
        assert_eq!(sides.map(|mark| mark.size[0]).collect::<Vec<_>>(), [4], "two points wide, on this screen");
        let faint = |mark: &&Mark| mark.image.as_ref().is_some_and(|part| !part.image.pixels.contains(&255));
        let over = |mark: &Mark, [x, y]: [i16; 2]| {
            let [left, top] = mark.at;
            let [right, bottom] = [0, 1].map(|axis| mark.at[axis].saturating_add_unsigned(mark.size[axis]));
            (left..right).contains(&x) && (top..bottom).contains(&y)
        };
        for point in [[466, 338], [22, 80], [910, 590], [466, 66]] {
            let covers = marks.iter().filter(faint).filter(|mark| over(mark, point)).count();
            assert_eq!(covers, 1, "a little of that color is over {point:?}, once");
        }
    }

    #[test]
    fn the_dots_are_over_the_header_and_what_is_carried_is_over_everything_and_the_status_line_too() {
        let one = |shade: u8| vec![Mark { at: [0, 0], size: [1, 1], color: [shade; 3], image: None }];
        let marks = among(one(1), one(2), one(3), one(4), one(5), one(6));
        let order: Vec<_> = marks.iter().map(|mark| mark.color[0]).collect();
        assert_eq!(order, [1, 2, 3, 4, 5, 6], "header, borders, dots, lines, the status line, and what is carried");
    }

    #[test]
    fn the_dots_over_a_header_keep_their_call_and_lose_the_count_of_those_that_are_hidden() {
        let said = Said { calls: true, hides: 2, hidden_call: true };
        let dots = [(4, said), (7, said)];
        assert_eq!(said_of(&dots, Some(7), 4), Some(said), "another has the header");
        assert_eq!(said_of(&dots, None, 7), Some(said));
        assert_eq!(said_of(&dots, Some(7), 7), Some(Said { calls: true, hides: 0, hidden_call: false }));
        assert_eq!(said_of(&dots, Some(9), 9), None, "it has none");
    }

    #[test]
    fn where_a_terminal_would_land_begins_below_the_tabs_that_are_over_it() {
        assert_eq!(below([16, 16, 900, 600], 60), [16, 60, 900, 556], "at the top of the window");
        assert_eq!(below([16, 640, 900, 600], 60), [16, 640, 900, 600], "lower, it's whole");
        assert_eq!(below([16, 16, 900, 30], 60), [16, 46, 900, 0], "never more than itself");
    }

    #[test]
    fn a_hand_over_a_header_says_that_it_can_be_held_and_an_arrow_that_a_button_is_clicked() {
        assert_eq!(cursor(Under::Header(2, None), true), CursorIcon::Grab);
        for button in [Button::Split(sofya_panes::Side::Right), Button::Zoom, Button::Close] {
            assert_eq!(cursor(Under::Header(2, Some(button)), true), CursorIcon::Default, "{button:?}");
        }
        assert_eq!(cursor(Under::Header(2, None), false), CursorIcon::Default, "one with all the room goes nowhere");
        assert_eq!(cursor(Under::Terminal, true), CursorIcon::Text);
        assert_eq!(cursor(Under::Tabs, true), CursorIcon::Default);
    }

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
            let marks = announce(said, [0, 0, room, 400], [room, 400], 1.0, &mut look);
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
    fn over_a_narrow_terminal_in_a_corner_it_is_wider_than_that_and_not_cut() {
        let mut look = Look::new(1.0);
        let mut size = |said, area| {
            let marks = announce(said, area, [960, 640], 1.0, &mut look);
            let edge = |axis: usize| {
                let ends = marks.iter().map(move |mark| (mark.at[axis], mark.at[axis] + mark.size[axis].cast_signed()));
                let (starts, ends): (Vec<_>, Vec<_>) = ends.unzip();
                [starts.into_iter().min().unwrap(), ends.into_iter().max().unwrap()]
            };
            [edge(0), edge(1)]
        };
        let [across, down] = size("there's no room here for another split", [850, 580, 100, 50]);
        assert!(across[0] >= 660 && across[1] <= 960 && across[1] - across[0] > 100, "{across:?}");
        assert!(down[1] - down[0] == 30 && down[1] <= 640, "in one line: {down:?}");
        let long = "a notice with many words, which takes several lines also there ".repeat(4);
        for area in [[850, 620, 100, 20], [0, 0, 100, 20]] {
            let [across, down] = size(&long, area);
            assert!(across[0] >= 0 && across[1] <= 960 && down[0] >= 0 && down[1] <= 640, "{across:?} {down:?}");
        }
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
