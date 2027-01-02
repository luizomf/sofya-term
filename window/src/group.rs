//! A window of a session, as a tab has it: the shells that show together, and which of them has the keyboard.

use std::cmp::Reverse;

use sofya_panes::{Pane, Shape, Window};

use crate::{signs::State, still::Target, view::View};

pub struct Group {
    /// In the order of the shape: from the left and from the top.
    pub views: Vec<View>,
    /// The one that has the keyboard when this window shows. Only what its user does here moves it, or its end.
    front: usize,
    shape: Shape,
    /// The one in front has all the room, and the others don't show.
    zoomed: bool,
}

impl Group {
    /// Shows a window of the list, with the views that `take` gives for its panes. The keyboard is for the pane in
    /// `front`. If that isn't here, it's for the last one where somebody was, and one that is awake comes first.
    pub fn new(window: &Window<'_>, take: impl FnMut(&Pane) -> View, front: Option<u32>, zoomed: bool) -> Self {
        let views: Vec<_> = window.panes().map(take).collect();
        let found = front.and_then(|front| views.iter().position(|view| view.pane.number == front));
        let zoomed = zoomed && found.is_some() && views.len() > 1;
        Self { front: found.unwrap_or_else(|| last_used(&views)), shape: window.shape.clone(), zoomed, views }
    }

    pub fn has(&self, pane: u32) -> bool {
        self.place(pane).is_some()
    }

    fn place(&self, pane: u32) -> Option<usize> {
        self.views.iter().position(|view| view.pane.number == pane)
    }

    pub fn view(&self) -> &View {
        &self.views[self.front]
    }

    pub fn view_mut(&mut self) -> &mut View {
        &mut self.views[self.front]
    }

    /// The number of the pane in front.
    pub fn front(&self) -> u32 {
        self.view().pane.number
    }

    /// Gives the keyboard to this pane, if it's here. One that is behind another that has all the room ends that.
    pub fn turn_to(&mut self, pane: u32) {
        if let Some(place) = self.place(pane).filter(|place| *place != self.front) {
            (self.front, self.zoomed) = (place, false);
        }
    }

    pub const fn is_split(&self) -> bool {
        self.views.len() > 1
    }

    pub const fn is_zoomed(&self) -> bool {
        self.zoomed && self.is_split()
    }

    pub const fn zoom(&mut self, zoomed: bool) {
        self.zoomed = zoomed;
    }

    /// Where the shells are that show.
    pub fn shown(&self) -> Shape {
        if self.is_zoomed() { Shape::One(self.front()) } else { self.shape.clone() }
    }

    pub fn shows(&self, pane: u32) -> bool {
        self.has(pane) && (!self.is_zoomed() || pane == self.front())
    }

    /// Those that show, in their order.
    pub fn shown_views(&self) -> impl Iterator<Item = &View> {
        let front = self.is_zoomed().then(|| self.front());
        self.views.iter().filter(move |view| front.is_none_or(|front| view.pane.number == front))
    }

    /// Where all of them are, also those that don't show.
    pub const fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Moves the line between two of them, until the list says something else. False if there's none.
    pub fn move_line(&mut self, [one, other]: [u32; 2], share: f64) -> bool {
        self.shape.move_line(one, other, share)
    }

    /// The one that a window is known by, and named after while it has no name.
    pub fn first(&self) -> &View {
        &self.views[0]
    }

    /// The name that the list has for it, or else what runs in its first shell.
    pub fn label(&self) -> String {
        self.views.first().map_or_default(View::label)
    }

    pub fn state(&self) -> Option<State> {
        self.views.iter().filter_map(View::state).max()
    }

    /// How it looks in the row of its session. It's known there by its first pane.
    pub fn target(&self) -> Target {
        Target {
            id: self.views[0].pane.number.into(),
            text: self.label(),
            known: String::new(),
            state: self.state(),
            asleep: self.views.iter().all(|view| view.target().asleep),
            inside: vec![],
        }
    }
}

/// Which of these to show when the one in front ended.
pub fn last_used(views: &[View]) -> usize {
    let used = |(place, view): &(usize, &View)| (view.is_awake(), view.pane.visited, Reverse(*place));
    views.iter().enumerate().max_by_key(used).map_or(0, |(place, _)| place)
}
