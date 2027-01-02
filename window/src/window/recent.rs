//! Control and the key above Tab in a window: see `../recent.rs`.

use std::time::Instant;

use winit::{
    event::{ElementState, KeyEvent, WindowEvent},
    keyboard::{Key, NamedKey},
};

use super::{TerminalWindow, scale, teller};
use crate::{
    app::Wish,
    chrome::Touch,
    keys,
    prefix::is_modifier,
    recent::Recent,
    tab::{AppEvent, Tab},
    view::View,
    walk::Way,
};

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
        self.show_recent();
    }

    /// Without another one to go to, it says so.
    fn begin_recent(&mut self, way: Way) -> Option<Recent> {
        let listed = match self.list.read() {
            Ok(listed) => listed,
            Err(error) => {
                self.remark(format!("the list can't be read: {error}"));
                return None;
            }
        };
        let tell = teller(&self.proxy);
        let hear = move |id, news| tell(AppEvent::Link(id, news));
        let here = self.view().pane.number;
        let mut order = self.card.open(listed, (&self.tabs, here, &self.told), &self.list, hear);
        order.retain(|pane| !self.panel.has_ended(*pane));
        let recent = Recent::begin(&order, here, way, Instant::now(), |pane| self.is_awake(pane));
        if recent.is_none() {
            self.card.close();
            self.remark(NOWHERE.into());
        }
        recent
    }

    /// What a tap does, for whoever chose it in a menu.
    pub(super) fn go_back(&mut self) -> Option<Wish> {
        let pane = self.begin_recent(Way::Down)?.lit();
        self.card.close();
        Some(Wish::Go { pane, new_tab: false })
    }

    /// Shows the card as it is now, or not before its time.
    pub(super) fn show_recent(&mut self) {
        let Some(recent) = &mut self.recent else { return };
        if recent.shows(Instant::now()) {
            if !self.card.is_shown() {
                self.card.rest(self.chrome.mouse());
            }
            self.card.show(recent.order(), recent.lit(), self.layout.middle_of_all(), scale(&self.window));
            self.show_panel(); // the card is in front of it
            self.window.request_redraw();
        }
    }

    /// Its user stays where they are, and so does all that was there before the card.
    pub(super) fn forget_recent(&mut self) {
        if self.recent.take().is_some() {
            self.card.close();
            self.show_panel();
            self.window.request_redraw();
        }
    }

    /// Goes to the one that is lit, if its user has let go of Control.
    pub fn finish_recent(&mut self) -> Option<Wish> {
        let pane = self.recent.as_ref().filter(|recent| recent.is_let_go())?.lit();
        self.choose_recent(pane)
    }

    fn choose_recent(&mut self, pane: u32) -> Option<Wish> {
        self.forget_recent();
        if !self.is_awake(pane) {
            self.remark("that window isn't awake anymore".into());
            return None;
        }
        if pane == self.view().pane.number {
            return None;
        }
        self.leave_panel(); // as with any other key that goes to another window
        Some(Wish::Go { pane, new_tab: false })
    }

    /// Whether the card takes this from the mouse. While it shows, nothing else does.
    pub(super) const fn is_for_card(&self, event: &WindowEvent) -> bool {
        let is_of_mouse = matches!(
            event,
            WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::MouseInput { state: ElementState::Pressed, .. }
        );
        is_of_mouse && self.card.is_shown()
    }

    /// `touch` is what the window makes of it. A click beside the card only takes the card away.
    pub(super) fn touch_card(&mut self, event: &WindowEvent, touch: &Touch) -> Option<Wish> {
        let (at, is_in_it) = (self.chrome.mouse(), *touch == Touch::Panel);
        match event {
            WindowEvent::MouseInput { .. } if is_in_it => {
                return self.card.find(at?).and_then(|pane| self.choose_recent(pane));
            }
            WindowEvent::MouseInput { .. } => self.forget_recent(),
            WindowEvent::MouseWheel { delta, .. } if is_in_it => {
                self.card.scroll(-self.rows_down(*delta));
                self.window.request_redraw();
            }
            WindowEvent::CursorMoved { .. } => self.point_in_card(at?),
            _ => {}
        }
        None
    }

    /// Lights the row that the mouse moves over, as a tap would. Between two rows or beside the card the last one stays.
    fn point_in_card(&mut self, at: [f64; 2]) {
        let Some(pane) = self.card.point(at).filter(|pane| self.is_awake(*pane)) else { return };
        if let Some(recent) = self.recent.as_mut().filter(|recent| recent.lit() != pane) {
            recent.light(pane);
            self.card.light(pane);
            self.window.request_redraw();
        }
    }

    /// Shows how the panes are in the card too: see `tell_panel`.
    pub(super) fn tell_card(&mut self, now: bool) {
        if self.recent.is_some() && self.card.follow(now, &self.tabs, self.view().pane.number, &self.told) {
            self.show_recent();
        }
    }

    /// When the card has something to show.
    pub(super) fn card_due(&self) -> Option<Instant> {
        self.recent.as_ref()?.due().into_iter().chain(self.card.due()).min()
    }

    /// Shows what waited for its time.
    pub(super) fn catch_up_card(&mut self) {
        if self.recent.as_ref().is_some_and(|recent| recent.due().is_some()) {
            self.show_recent();
        }
        if self.card.due().is_some() {
            self.tell_card(false);
        }
    }

    /// Whether a tap may go there: see `Shells::is_awake_for_a_visit`. Where it shares a window, all its shells count:
    /// going there wakes those that sleep.
    fn is_awake(&self, pane: u32) -> bool {
        let is_awake = |pane| {
            let mut views = self.tabs.iter().flat_map(Tab::views);
            let view = views.find(|view| view.pane.number == pane);
            self.list.is_awake_for_a_visit(pane, view.map(View::is_awake))
        };
        self.card.is_all_awake(pane, is_awake)
    }
}
