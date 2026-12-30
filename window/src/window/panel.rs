//! What the panel does to the window that it's in: when it opens, is pinned and leaves, who has the keyboard then,
//! how much room the terminal has left, and what comes of what its user picks there. The panel itself, with its keys
//! and its rows, is in `../panel.rs`, and knows of no window.

use std::time::Instant;

use sofya_panes::Pane;
use winit::{
    dpi::PhysicalPosition,
    event::{MouseButton, MouseScrollDelta, WindowEvent},
};

use super::{LINES_PER_NOTCH, TerminalWindow, scale, teller, whole_notches};
use crate::{
    app::Wish,
    keys, layout,
    panel::{self, Found},
    row,
    tab::AppEvent,
};

impl TerminalWindow {
    /// What there was no more of, if that's why something in its panel has no way to its server.
    pub fn shortage(&self) -> Option<&str> {
        self.panel.shortage()
    }

    /// Somebody types in its panel.
    pub fn is_choosing(&self) -> bool {
        self.is_focused() && self.panel.is_typing()
    }

    /// Opens the panel, or gives it the keyboard, or has it leave.
    pub(super) fn toggle_panel(&mut self) {
        if self.panel.is_typing() {
            return self.leave_panel();
        }
        self.type_in_bar(false);
        if self.panel.is_open() {
            self.catch_up(); // nobody may have told of the last change yet
            self.panel.begin_typing();
            self.show_panel();
        } else {
            self.open_panel([false, true]);
        }
        self.read_folders();
        self.window.request_redraw(); // the cursor of the terminal tells which has the keyboard
    }

    /// Opens the panel pinned, or pins the one that's open, or closes a pinned one. One that is out of sight, with no
    /// room beside the terminal, opens too: whoever presses the key sees no panel.
    pub(super) fn toggle_pin(&mut self) {
        if self.panel.is_pinned() && self.panel.area().is_some() {
            if self.panel.is_typing() {
                self.stop_composing();
            }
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

    /// What it's to show comes from the list, and from the links that there are. Nothing here waits.
    pub(super) fn open_panel(&mut self, how: [bool; 2]) {
        let panes = self.list.read().unwrap_or_else(|error| {
            eprintln!("the list can't be read: {error}");
            self.tabs.iter().flat_map(|tab| &tab.views).map(|view| view.pane.clone()).collect()
        });
        let tell = teller(&self.proxy);
        let hear = move |id, news| tell(AppEvent::Link(id, news));
        self.panel.open(how, panes, (&self.tabs, self.view().pane.number, &self.told), &self.list, hear);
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

    /// Gives the keyboard back to the terminal. A pinned one stays there. Only its user has it leave: when something
    /// else brings a tab to the front, the rest of what they type would go to a shell.
    pub fn leave_panel(&mut self) {
        if self.panel.is_typing() {
            self.stop_composing();
            self.panel.leave();
            self.show_panel();
            self.window.request_redraw();
        }
    }

    /// Fits it in the window as it is now, and has it painted if there's something new.
    pub(super) fn show_panel(&mut self) {
        let scale = scale(&self.window);
        let top = row::height(self.chrome.in_row(), scale);
        let foot = layout::foot(self.layout.grid.cell[1], scale);
        let aside = self.panel.fit(panel::Place { size: self.size, top, scale, foot });
        self.light_up();
        self.chrome.show_panel(self.panel.area().map(|area| (area, self.panel.floats())), aside);
        if self.panel.is_stale() {
            self.window.request_redraw();
        }
        self.place_caret();
    }

    /// Lights the block that has the keyboard, the panel or the terminal. In a window that hasn't it, none is.
    pub(super) fn light_up(&mut self) {
        let is_here = self.is_focused();
        self.panel.light(is_here);
        self.chrome.light(is_here && !self.panel.is_typing());
    }

    /// The mouse isn't over it, or was left there by who types in the terminal.
    pub(super) fn leave_rows(&mut self) {
        if self.panel.forget_mouse() {
            self.window.request_redraw();
        }
    }

    /// What the mouse does over the panel.
    pub(super) fn touch_panel(&mut self, event: &WindowEvent) -> Option<Wish> {
        let wish = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.panel.point((*position).into());
                panel::Wish::Nothing
            }
            WindowEvent::MouseInput { button: MouseButton::Left, .. } => {
                let was_typing = self.panel.is_typing();
                let wish = self.panel.click(keys::points(self.modifiers));
                if self.panel.is_typing() && !was_typing {
                    self.type_in_bar(false);
                    self.read_folders();
                }
                wish
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let down = match delta {
                    MouseScrollDelta::LineDelta(_, notches) => {
                        whole_notches(*notches) * LINES_PER_NOTCH * f32::from(self.layout.grid.cell[1])
                    }
                    #[expect(clippy::cast_possible_truncation, reason = "a wheel moves a few hundred pixels at a time")]
                    MouseScrollDelta::PixelDelta(PhysicalPosition { y, .. }) => *y as f32,
                };
                self.panel.scroll(-down);
                panel::Wish::Nothing
            }
            _ => panel::Wish::Nothing,
        };
        self.grant(wish)
    }

    /// Does what was asked for in the panel, and leaves the rest to the app.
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
            // Before anything else, or a window that takes long to begin would leave it there.
            panel::Wish::Go { pane, new_tab } => {
                self.leave_panel();
                Some(Wish::Go { pane, new_tab })
            }
            panel::Wish::Begin { folder, new_tab } => {
                self.leave_panel();
                Some(Wish::Begin { folder, new_tab })
            }
            panel::Wish::BeginAs(name) => {
                self.leave_panel();
                Some(Wish::BeginAs(name))
            }
        }
    }

    /// Has the panel follow the list too.
    pub(super) fn list_in_panel(&mut self, panes: &[Pane]) {
        if self.panel.is_open() {
            let tell = teller(&self.proxy);
            let hear = move |id, news| tell(AppEvent::Link(id, news));
            self.panel.take(panes.to_vec(), &self.tabs, &self.list, hear);
            self.tell_panel(true); // or a click could go to one that has ended
        }
    }

    /// Shows in the panel how the windows are: at once if it's `now`, or else when it's time.
    pub(super) fn tell_panel(&mut self, now: bool) {
        if (now || self.panel.is_time(Instant::now()))
            && self.panel.follow(&self.tabs, self.view().pane.number, &self.told)
        {
            self.show_panel();
        }
    }

    /// When the panel says another time. Never while nobody can see it: it does as soon as it's painted again.
    pub(super) fn panel_ticks(&self) -> Option<Instant> {
        self.panel.ticks().filter(|_| !self.hidden)
    }

    /// Shows in the panel what waited for its time.
    pub fn catch_up_panel(&mut self) {
        if !self.hidden && self.panel.tick(Instant::now()) {
            self.window.request_redraw();
        }
        if self.panel.due().is_some() {
            self.tell_panel(false);
        }
    }
}
