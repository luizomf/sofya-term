//! The panel in its window: opening, pinning and closing it, who has the keyboard, how much room is left for the
//! terminal, and doing what its user asks for. `../panel.rs` has the panel itself.

use std::{collections::HashSet, time::Instant};

use winit::{
    dpi::PhysicalPosition,
    event::{MouseButton, MouseScrollDelta, WindowEvent},
};

use super::{LINES_PER_NOTCH, TerminalWindow, scale, teller, whole_notches};
use crate::{
    app::Wish,
    keys::{self, Shortcut},
    layout,
    panel::{self, Found},
    row,
    shells::Listed,
    tab::{AppEvent, Tab},
};

impl TerminalWindow {
    /// What the system has run out of, if that's why the panel can't connect to a pane.
    pub fn shortage(&self) -> Option<&str> {
        self.panel.shortage()
    }

    pub fn is_choosing(&self) -> bool {
        self.is_focused() && self.panel.is_typing()
    }

    /// Opens the panel, or gives it the keyboard, or closes it.
    pub(super) fn toggle_panel(&mut self) {
        if self.panel.is_typing() {
            return self.leave_panel();
        }
        self.type_in_bar(false);
        if self.panel.is_open() {
            self.catch_up(); // the last change may not be shown yet
            self.panel.begin_typing();
            self.show_panel();
        } else {
            self.open_panel([false, true]);
        }
        self.read_folders();
        self.window.request_redraw(); // its cursor shows whether it has the keyboard
    }

    /// Opens the panel pinned, or pins the one that's open, or closes a pinned one. If a pinned one is out of sight,
    /// since there's no room beside the terminal, it opens.
    pub(super) fn toggle_pin(&mut self) {
        if self.panel.is_pinned() && self.panel.area().is_some() {
            if self.panel.is_typing() {
                self.stop_composing();
            }
            self.let_go_of_ended();
            self.panel.close();
        } else {
            if !self.panel.is_typing() {
                self.toggle_panel();
            }
            self.panel.pin(true);
        }
        self.stale = true;
        self.fit();
    }

    /// Takes everything from the list and the links that there are, without waiting.
    pub(super) fn open_panel(&mut self, how: [bool; 2]) {
        let listed = self.list.read().unwrap_or_else(|error| {
            eprintln!("the list can't be read: {error}");
            self.tabs.iter().flat_map(Tab::views).map(|view| view.pane.clone()).collect::<Vec<_>>().into()
        });
        let tell = teller(&self.proxy);
        let hear = move |id, news| tell(AppEvent::Link(id, news));
        self.panel.open(how, listed, (&self.tabs, self.view().pane.number, &self.told), &self.list, hear);
        self.show_panel();
    }

    fn read_folders(&mut self) {
        let (tell, id) = (teller(&self.proxy), self.window.id());
        self.panel.read_folders(move |found| tell(AppEvent::Folders(id, found)));
    }

    pub fn take_folders(&mut self, found: Found) {
        self.panel.take_folders(found);
        self.show_panel();
    }

    /// Gives the keyboard back to the terminal. A pinned panel stays. Only its user may do this: if another tab came to
    /// the front by itself, the rest of what they type would go to a shell.
    pub fn leave_panel(&mut self) {
        self.forget_recent();
        if self.panel.is_typing() {
            self.stop_composing();
            self.let_go_of_ended();
            self.panel.leave();
            self.show_panel();
            self.window.request_redraw();
        }
    }

    /// A click on a button of the title bar: what its key does, wherever the keyboard is. The panel isn't asked first,
    /// as it is for a key. For its own button it would close its menu, which `pin` does, and forget the mark of a row
    /// that left by itself, which stays: an Enter right after the click is dropped once, the safe side. What the
    /// others open gets the keyboard, so the panel gives it back first, and one that isn't beside the terminal goes.
    pub fn click_bar(&mut self, does: Shortcut) -> Option<Wish> {
        self.end_remark(true);
        self.glide.stop();
        self.wait_for_key(false);
        if does != Shortcut::Pin {
            self.leave_panel();
        }
        self.obey(does)
    }

    /// Fits the panel in the window, and has it painted if something is new.
    pub(super) fn show_panel(&mut self) {
        let scale = scale(&self.window);
        let top = row::height(self.chrome.in_row(), scale);
        let foot = layout::foot(self.layout.cell[1], scale);
        let aside = self.panel.fit(panel::Place { size: self.size, top, scale, foot });
        self.chrome.show_pin(self.panel.shows_pinned());
        self.light_up();
        let card = self.card.area().map(|area| (area, true));
        self.chrome.show_panel(card.or_else(|| Some((self.panel.area()?, self.panel.floats()))), aside);
        if self.panel.is_stale() {
            self.window.request_redraw();
        }
        self.place_caret();
    }

    /// Lights the panel or the terminal, whichever has the keyboard, or neither if the window hasn't.
    pub(super) fn light_up(&mut self) {
        let is_here = self.is_focused();
        self.panel.light(is_here);
        self.chrome.light(is_here && !self.panel.is_typing());
    }

    /// The mouse left the panel, or its user types in the terminal.
    pub(super) fn leave_rows(&mut self) {
        if self.panel.forget_mouse() {
            self.window.request_redraw();
        }
    }

    pub(super) fn touch_panel(&mut self, event: &WindowEvent) -> Option<Wish> {
        let wish = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.panel.point((*position).into());
                panel::Wish::Nothing
            }
            WindowEvent::MouseInput { button: MouseButton::Left, .. } => {
                let new_tab = keys::points(self.modifiers);
                self.press_in_panel(|panel| panel.click(new_tab))
            }
            WindowEvent::MouseInput { button: MouseButton::Right, .. } => self.press_in_panel(|panel| {
                panel.open_menu();
                panel::Wish::Nothing
            }),
            WindowEvent::MouseWheel { delta, .. } => {
                self.panel.scroll(-self.rows_down(*delta));
                panel::Wish::Nothing
            }
            _ => panel::Wish::Nothing,
        };
        self.grant(wish)
    }

    /// How far the wheel moves a list of rows, in pixels.
    pub(super) fn rows_down(&self, delta: MouseScrollDelta) -> f32 {
        match delta {
            MouseScrollDelta::LineDelta(_, notches) => {
                whole_notches(notches) * LINES_PER_NOTCH * f32::from(self.layout.cell[1])
            }
            #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few hundred pixels at a time")]
            MouseScrollDelta::PixelDelta(PhysicalPosition { y, .. }) => y as f32,
        }
    }

    /// A click may give the keyboard to the panel.
    fn press_in_panel(&mut self, press: impl FnOnce(&mut panel::Panel) -> panel::Wish) -> panel::Wish {
        let was_typing = self.panel.is_typing();
        let wish = press(&mut self.panel);
        if self.panel.is_typing() && !was_typing {
            self.type_in_bar(false);
            self.read_folders();
        }
        wish
    }

    /// Does what was asked for in the panel, or returns it for the app to do.
    pub(super) fn grant(&mut self, wish: panel::Wish) -> Option<Wish> {
        match wish {
            panel::Wish::Nothing => {
                self.show_panel();
                None
            }
            panel::Wish::Keep => {
                self.stale = true;
                self.show_panel();
                None
            }
            panel::Wish::Leave => {
                self.leave_panel();
                None
            }
            panel::Wish::Obey(shortcut) => {
                if panel::goes_elsewhere(shortcut) {
                    self.leave_panel();
                }
                self.obey(shortcut)
            }
            // First, or the panel would stay open while a pane takes long to start.
            panel::Wish::Go { pane, new_tab } => {
                self.leave_panel();
                Some(Wish::Go { pane, new_tab })
            }
            panel::Wish::Begin { folder, new_tab } => {
                self.leave_panel();
                Some(Wish::Begin { folder, new_tab })
            }
            panel::Wish::End(ending) => {
                self.show_panel();
                if keys::MAC {
                    self.paint(); // the app stops for a question, which is about what lights up
                }
                Some(Wish::Finish(ending))
            }
            panel::Wish::Mark(pane, name) => {
                self.show_panel();
                Some(Wish::Mark(pane, Some(name)))
            }
            panel::Wish::Say(what) => {
                self.remark(what);
                self.show_panel();
                None
            }
            panel::Wish::BeginAs(name) => {
                self.leave_panel();
                Some(Wish::BeginAs(name))
            }
        }
    }

    /// Takes the panes that a tab shows, in this window of the app or in another: see `Panel::note_tabs`.
    pub fn note_tabs(&mut self, with_tab: &HashSet<u32>) {
        self.panel.note_tabs(with_tab);
    }

    pub(super) fn list_in_panel(&mut self, listed: &Listed) {
        if self.panel.is_open() {
            let tell = teller(&self.proxy);
            let hear = move |id, news| tell(AppEvent::Link(id, news));
            self.panel.take(listed.clone(), &self.tabs, &self.list, hear);
            self.tell_panel(true); // or a click could go to a pane that has ended
        }
    }

    /// The panes that are awake, as the panel lists them with nothing typed, and the one of them in front. A closed
    /// panel opens for a moment, out of sight, so that there's only one order.
    pub fn order(&self, listed: Listed) -> (Vec<u32>, Option<u32>) {
        self.panel.on_top().unwrap_or_else(|| {
            let mut unseen = panel::Panel::default();
            unseen.open([false; 2], listed, (&self.tabs, self.view().pane.number, &self.told), &self.list, |_, _| ());
            unseen.on_top().unwrap_or_default()
        })
    }

    /// Keeps the rows of the panel in their places, or no longer.
    pub fn hold_rows(&mut self, holds: bool) {
        if self.panel.hold(holds) {
            self.show_panel();
        }
    }

    /// Shows how the panes are: at once if `now`, or else when it's time.
    pub(super) fn tell_panel(&mut self, now: bool) {
        if (now || self.panel.is_time(Instant::now()))
            && self.panel.follow(&self.tabs, self.view().pane.number, &self.told)
        {
            self.show_panel();
        }
        self.tell_card(now);
    }

    /// When a time that the panel shows changes. None while nobody can see it, since it's painted again before it
    /// shows.
    pub(super) fn panel_ticks(&self) -> Option<Instant> {
        self.panel.ticks().filter(|_| !self.hidden)
    }

    /// Shows what waited for its time.
    pub fn catch_up_panel(&mut self) {
        let now = Instant::now();
        if !self.hidden && (self.panel.tick(now) | self.chrome.tick(now)) {
            self.window.request_redraw();
        }
        if self.panel.due().is_some() {
            self.tell_panel(false);
        }
        self.catch_up_card();
    }
}
