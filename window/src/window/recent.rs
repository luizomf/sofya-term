//! Control and the key above Tab in a window: see `../recent.rs`.

use std::time::Instant;

use winit::{
    event::{KeyEvent, WindowEvent},
    keyboard::{Key, NamedKey},
};

use super::TerminalWindow;
use crate::{app::Wish, keys, panel::Panel, prefix::is_modifier, recent::Recent, view::View, walk::Way};

pub const NOWHERE: &str = "no other window is awake";

impl TerminalWindow {
    /// Whether this key begins to go back.
    pub fn recalls(&self, event: &WindowEvent) -> bool {
        let WindowEvent::KeyboardInput { event, .. } = event else { return false };
        event.state.is_pressed() && self.recent.is_none() && keys::recalls(event.physical_key, self.modifiers).is_some()
    }

    /// Whether its user is choosing where to go back to.
    pub const fn goes_back(&self) -> bool {
        self.recent.is_some()
    }

    /// Takes the key that goes back, and until Control is up every other one too. A program hears of none of them.
    pub(super) fn press_recent(&mut self, event: &KeyEvent) -> bool {
        let way = keys::recalls(event.physical_key, self.modifiers);
        let is_ours = way.is_some() || self.recent.is_some();
        if !is_ours || !event.state.is_pressed() || is_modifier(&event.logical_key) {
            return false;
        }
        if event.repeat {
            return true; // one window for each press
        }
        self.panel.hold_key(event.physical_key); // for its release
        self.wait_for_key(false);
        self.window.reset_dead_keys(); // with some layouts this key is an accent, which waits for a letter
        match way {
            Some(way) => self.recall(way),
            None if event.logical_key == Key::Named(NamedKey::Escape) => self.forget_recent(),
            None => {}
        }
        true
    }

    fn recall(&mut self, way: Way) {
        let now = Instant::now();
        if let Some(mut recent) = self.recent.take() {
            recent.go_on(way, now, |pane| self.is_awake(pane));
            self.recent = Some(recent);
        } else {
            self.recent = self.begin_recent(way);
        }
        self.show_recent(self.panel.is_typing()); // an open panel doesn't come as a surprise
    }

    /// Without another one to go to, it says so.
    fn begin_recent(&mut self, way: Way) -> Option<Recent> {
        let panes = match self.list.read() {
            Ok(panes) => {
                self.list_in_panel(&panes); // or an open one would say what it knew before the last visits
                panes
            }
            Err(error) => {
                eprintln!("the list can't be read: {error}");
                vec![]
            }
        };
        let order = self.listed(panes, Panel::by_use);
        let recent = Recent::begin(&order, self.view().pane.number, way, Instant::now(), |pane| self.is_awake(pane));
        if recent.is_none() {
            self.remark(NOWHERE.into());
        }
        recent
    }

    /// What a tap does, for whoever chose it in a menu.
    pub(super) fn go_back(&mut self) -> Option<Wish> {
        let recent = self.begin_recent(Way::Down)?;
        Some(Wish::Go { pane: recent.lit(), new_tab: false })
    }

    /// Lists them in the panel, `now` or when it's time.
    pub(super) fn show_recent(&mut self, now: bool) {
        let Some(mut recent) = self.recent.take() else { return };
        if now || recent.is_time(Instant::now()) || recent.is_shown() {
            recent.show();
            if !self.panel.is_typing() {
                self.toggle_panel();
            }
            self.panel.list_recent(recent.order(), recent.lit());
            self.show_panel();
        }
        self.recent = Some(recent);
    }

    pub(super) fn forget_recent(&mut self) {
        if self.recent.take().is_some_and(|recent| recent.is_shown()) {
            self.leave_panel();
        }
    }

    /// Goes to the one that is lit, if its user has let go of Control.
    pub fn finish_recent(&mut self) -> Option<Wish> {
        let recent = self.recent.take_if(|recent| recent.is_let_go())?;
        self.leave_panel();
        let pane = recent.lit();
        if !self.is_awake(pane) {
            self.remark("that window isn't awake anymore".into());
            return None;
        }
        (pane != self.view().pane.number).then_some(Wish::Go { pane, new_tab: false })
    }

    /// A tab knows at once that a pane went to sleep.
    fn is_awake(&self, pane: u32) -> bool {
        let mut views = self.tabs.iter().flat_map(|tab| &tab.views);
        let view = views.find(|view| view.pane.number == pane);
        view.map_or_else(|| self.list.is_awake(pane), View::is_awake)
    }
}
