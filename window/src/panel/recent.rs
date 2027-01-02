//! The card in the middle of the terminal with the windows by their last use, while somebody goes back to one: see
//! `../recent.rs`. Its rows look like those of the panel beside the terminal.
//!
//! The panel itself stays as it is. Its user may have it beside the terminal all the time, and knows each window by its
//! place there. So nothing here changes it.

use std::{
    borrow::Cow,
    collections::HashMap,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use super::{
    Panel,
    look::{Frame, Look, Plan, recent},
    rows::{Item, Rows},
    whole,
};
use crate::{
    calls::Told,
    link::News,
    painter::Mark,
    shells::{Listed, Shells},
    tab::Tab,
};

#[derive(Default)]
pub struct Card {
    /// A panel that never shows. It knows how each pane is, also those with no tab here.
    source: Panel,
    /// Kept, as in the panel.
    look: Option<Look>,
    shown: Option<Shown>,
    /// Where the mouse was last, if it's in the window.
    mouse: Option<[f64; 2]>,
}

struct Shown {
    rows: Rows,
    plan: Plan,
    frame: Frame,
    scroll: i32,
    /// The part of a pixel that the wheel has moved so far.
    wheel: f32,
    drawn: Option<Vec<Mark>>,
}

impl Card {
    /// Learns how the panes are, and returns those that are awake by their last use. Nothing shows yet.
    pub fn open(
        &mut self,
        listed: Listed,
        known: (&[Tab], u32, &HashMap<u32, Told>),
        list: &Shells,
        hear: impl Fn(u64, News) + Clone + Send + 'static,
    ) -> Vec<u32> {
        self.source.open([false; 2], listed, known, list, hear);
        self.source.open.as_ref().map_or_default(|open| open.rows.by_use())
    }

    pub fn close(&mut self) {
        self.source.close();
        self.shown = None;
    }

    pub const fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// Whether going to the window of this pane wakes nothing: see `Listed::is_all_awake`.
    pub fn is_all_awake(&self, pane: u32, is_awake: impl Fn(u32) -> bool) -> bool {
        match &self.source.open {
            Some(open) => open.listed.is_all_awake(pane, is_awake),
            None => is_awake(pane),
        }
    }

    /// As `Panel::hear`.
    pub fn hear(&mut self, link: u64, news: News) -> Option<News> {
        self.source.hear(link, news)
    }

    /// Takes how the panes are now: at once if `now`, or else when it's time. Returns whether anything changed.
    pub fn follow(&mut self, now: bool, tabs: &[Tab], here: u32, told: &HashMap<u32, Told>) -> bool {
        (now || self.source.is_time(Instant::now())) && self.source.follow(tabs, here, told)
    }

    /// When to do that again.
    pub fn due(&self) -> Option<Instant> {
        self.source.due()
    }

    /// Takes where the mouse is when the card is about to show. It chooses nothing until it moves from there.
    pub const fn rest(&mut self, at: Option<[f64; 2]>) {
        self.mouse = at;
    }

    /// Shows these in this order, in the middle of this part of the window, and scrolls to `lit` if that is another one.
    pub fn show(&mut self, panes: &[u32], lit: u32, middle: [i32; 4], scale: f32) {
        let Some(source) = self.source.open.as_ref() else { return };
        let look = self.look.take().filter(|look| look.scale.total_cmp(&scale).is_eq());
        let look = self.look.insert(look.unwrap_or_else(|| Look::new(scale)));
        let rows = source.rows.only(panes, lit);
        let (plan, frame) = recent::place(&rows, middle, look);
        let (view, before) = (frame.view(), self.shown.take());
        let has_moved = before.as_ref().is_none_or(|before| before.rows.cursor() != rows.cursor());
        let (scroll, wheel) = before.map_or((0, 0.0), |before| (before.scroll, before.wheel));
        let scroll = plan.limit(scroll, view, look);
        // A window with several shells is listed by its first one, whichever it's known by here.
        let lit = Item::Window(rows.window(lit).unwrap_or(lit));
        let scroll = if has_moved { plan.follow(&rows, &lit, scroll, view, look) } else { scroll };
        self.shown = Some(Shown { rows, plan, frame, scroll, wheel, drawn: None });
    }

    /// Its corner and its size, in pixels, if it shows.
    pub fn area(&self) -> Option<[i32; 4]> {
        self.shown.as_ref().map(|shown| shown.frame.area)
    }

    /// Where the window at this place of the card leads: see `Rows::stop_of`. Each of its lines is that window.
    pub fn find(&self, at: [f64; 2]) -> Option<u32> {
        let (Shown { rows, plan, frame, scroll, .. }, look) = (self.shown.as_ref()?, self.look.as_ref()?);
        let [x, y] = whole(at);
        let y = plan.under(y - frame.area[1], *scroll, frame.view(), look)?;
        match plan.find(rows, [x - frame.area[0], y])? {
            Item::Window(pane) | Item::Split(pane) => rows.stop_of(pane),
            _ => None,
        }
    }

    /// Takes where the mouse is. Returns the pane there if it has moved: a card that appears or scrolls under a mouse
    /// that lies still means nothing, and winit also tells the place without a move.
    pub fn point(&mut self, at: [f64; 2]) -> Option<u32> {
        let before = self.mouse.replace(at)?;
        #[expect(clippy::float_cmp, reason = "the same place gives the same numbers")]
        let is_still = before == at;
        if is_still { None } else { self.find(at) }
    }

    /// Lights this one, which is under the mouse. So nothing scrolls, or another one would be there.
    pub fn light(&mut self, pane: u32) {
        if let Some(shown) = &mut self.shown {
            shown.rows.light(pane);
            shown.drawn = None;
        }
    }

    pub fn scroll(&mut self, down: f32) {
        let (Some(shown), Some(look)) = (&mut self.shown, &self.look) else { return };
        shown.wheel += down;
        let whole = shown.wheel.trunc();
        shown.wheel -= whole;
        #[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels at a time")]
        let down = whole as i32;
        shown.scroll = shown.plan.limit(shown.scroll.saturating_add(down), shown.frame.view(), look);
        shown.drawn = None;
    }

    /// As `Panel::turn`, with nothing over it.
    pub fn turn(&mut self, turning: &mut Vec<Mark>) {
        self.marks();
        if let (Some(look), Some(marks)) = (&self.look, self.shown.as_mut().and_then(|shown| shown.drawn.as_mut())) {
            look.signs.turn(marks, &[], turning);
        }
    }

    pub fn marks(&mut self) -> &[Mark] {
        let (Some(shown), Some(look)) = (&mut self.shown, &mut self.look) else { return &[] };
        let Shown { rows, plan, frame, scroll, drawn, .. } = shown;
        drawn.get_or_insert_with(|| {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
            let now = u64::try_from(now).unwrap_or(u64::MAX);
            recent::marks(rows, (plan, frame), *scroll, now, look)
        })
    }
}

impl Panel {
    /// Whether its user ended this pane here, and may still have it back.
    pub fn has_ended(&self, pane: u32) -> bool {
        self.open.as_ref().is_some_and(|open| open.rows.is_ended(pane))
    }
}

/// What goes over the terminal and the tabs: the panel, and the card over it.
pub fn over<'a>(panel: &'a mut Panel, card: &'a mut Card) -> Cow<'a, [Mark]> {
    let (panel, card) = (panel.marks(), card.marks());
    if card.is_empty() { panel.into() } else { [panel, card].concat().into() }
}
