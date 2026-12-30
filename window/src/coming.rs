//! What's typed for a window that another machine is about to begin: that takes as long as the way there and back, and whoever
//! opened it types on. It waits here, and is the first that the new one gets.

use std::time::{Duration, Instant};

use sofya_wire::Request;

use crate::typed::{goes_on, runs};

/// How long it may take before anything shows. On most networks it's there by then.
const MOMENT: Duration = Duration::from_millis(300);
/// How long what was typed for one may run without its user there. Whoever left it for longer gave up on it by then, and has
/// maybe run the same somewhere else.
const PATIENCE: Duration = Duration::from_secs(10);

/// One that was asked for.
struct Begun {
    /// Of the order, as its answer has it. One that was asked for later has a higher number.
    order: u64,
    typed: Vec<Request>,
    /// When the last of that was.
    when: Instant,
    /// Its user is where they asked for it, and hasn't been anywhere else since.
    is_awaited: bool,
}

/// One that is there now, or never will be.
#[derive(Debug, PartialEq, Eq)]
pub struct Ended {
    pub order: u64,
    /// What was typed for it.
    pub typed: Vec<Request>,
    /// That was too long ago to run by itself.
    pub is_old: bool,
    /// Its user still waits for it.
    pub is_awaited: bool,
}

impl Ended {
    /// Whether something would be missed.
    pub fn has_typed(&self) -> bool {
        self.typed.iter().any(|request| goes_on(request).is_some())
    }

    /// What of it goes to a window without its user there: all, or what comes before its first Enter if that's old.
    pub fn typed_for_nobody(&self) -> &[Request] {
        let end = self.typed.iter().position(runs).filter(|_| self.is_old);
        &self.typed[..end.unwrap_or(self.typed.len())]
    }
}

/// Those that a window of the app asked for, in order.
#[derive(Default)]
pub struct Coming {
    begun: Vec<Begun>,
    /// The pane where its user is meanwhile. Somewhere else they type for what they see.
    from: u32,
    /// When to say that the last one is on its way, until that's done.
    due: Option<Instant>,
}

impl Coming {
    pub fn expect(&mut self, order: u64, from: u32) {
        self.from = from;
        let when = Instant::now();
        self.begun.push(Begun { order, typed: vec![], when, is_awaited: true });
        self.due = Some(when + MOMENT);
    }

    /// Its user went somewhere else, and waits for none of these. Back there they type for what they see.
    pub fn leave(&mut self) {
        self.begun.iter_mut().for_each(|begun| begun.is_awaited = false);
        self.due = None;
    }

    /// Whether what's typed where this pane shows is for one of these.
    pub fn takes(&self, shown: u32) -> bool {
        self.from == shown && self.begun.last().is_some_and(|last| last.is_awaited)
    }

    /// Whether it's time to say that.
    pub fn look(&mut self) -> bool {
        self.due.take_if(|due| *due <= Instant::now()).is_some()
    }

    pub const fn due(&self) -> Option<Instant> {
        self.due
    }

    /// What to say where this pane shows, of the machine `host`: nothing on the screen tells of what's typed.
    pub fn note(&self, shown: u32, host: Option<&str>) -> Option<String> {
        let host = host.unwrap_or("its machine");
        let says = self.due.is_none() && self.takes(shown);
        says.then(|| format!("a new window is on its way from {host}, and gets what you type"))
    }

    /// For the last that was asked for.
    pub fn hold(&mut self, request: Request) {
        if let Some(last) = self.begun.last_mut() {
            last.typed.push(request);
            last.when = Instant::now();
        }
    }

    /// The one of this order is here, where `shown` is what its user sees. None if it's not of this window.
    pub fn end(&mut self, order: u64, shown: u32) -> Option<Ended> {
        let at = self.begun.iter().position(|begun| begun.order == order)?;
        let Begun { typed, when, is_awaited, .. } = self.begun.remove(at);
        let is_old = when.elapsed() > PATIENCE;
        Some(Ended { order, typed, is_old, is_awaited: is_awaited && self.from == shown })
    }

    /// The one of this order was awaited and shows now, as `shown`. So are those that were asked for after it.
    pub fn go_on(&mut self, order: u64, shown: u32) {
        self.from = shown;
        self.begun.iter_mut().filter(|begun| begun.order > order).for_each(|begun| begun.is_awaited = true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Request {
        Request::Text(text.into())
    }

    fn ended(order: u64, typed: &[&str], is_awaited: bool) -> Ended {
        Ended { order, typed: typed.iter().copied().map(text).collect(), is_old: false, is_awaited }
    }

    #[test]
    fn what_is_typed_goes_to_the_last_that_was_asked_for_unless_its_user_went_elsewhere() {
        let mut coming = Coming::default();
        assert!(!coming.takes(0) && !coming.takes(1));
        coming.expect(7, 1);
        coming.hold(text("a"));
        coming.expect(8, 1);
        coming.hold(text("b"));
        assert!(coming.takes(1) && !coming.takes(2), "it's for the other tab");
        assert_eq!(coming.end(9, 1), None, "of another window");
        assert_eq!(coming.end(7, 1), Some(ended(7, &["a"], true)));
        coming.leave(); // the one that showed until now
        coming.go_on(7, 3);
        assert!(coming.takes(3) && !coming.takes(1));
        coming.hold(text("c"));
        assert_eq!(coming.end(8, 3), Some(ended(8, &["b", "c"], true)));
        assert!(!coming.takes(3));
    }

    #[test]
    fn whoever_left_waits_no_more_and_types_for_what_they_see_when_they_come_back() {
        let mut coming = Coming::default();
        coming.expect(7, 1);
        coming.hold(text("a"));
        coming.leave();
        assert!(!coming.takes(1));
        coming.expect(8, 1);
        coming.hold(text("b"));
        assert_eq!(coming.end(8, 1), Some(ended(8, &["b"], true)), "asked for since");
        coming.go_on(8, 2);
        assert!(!coming.takes(2));
        assert_eq!(coming.end(7, 2), Some(ended(7, &["a"], false)));
    }

    #[test]
    fn what_was_typed_long_ago_runs_nothing_where_nobody_is() {
        let mut coming = Coming::default();
        coming.expect(7, 1);
        for one in ["make", "\r", "make install", "\r"] {
            coming.hold(text(one));
        }
        coming.expect(8, 1);
        coming.hold(text("ls"));
        coming.begun.iter_mut().for_each(|begun| begun.when -= PATIENCE);
        let late = coming.end(7, 1).unwrap();
        assert_eq!((late.typed.len(), late.typed_for_nobody()), (4, &[text("make")][..]));
        assert_eq!(coming.end(8, 1).unwrap().typed_for_nobody(), [text("ls")]);
        let soon = ended(9, &["make", "\r"], false);
        assert_eq!(soon.typed_for_nobody(), soon.typed);
    }

    #[test]
    fn one_that_takes_its_time_is_said_to_be_on_its_way() {
        let mut coming = Coming::default();
        coming.expect(7, 1);
        assert!(!coming.look() && coming.due().is_some() && coming.note(1, None).is_none());
        std::thread::sleep(MOMENT);
        assert!(coming.look() && !coming.look());
        assert!(coming.note(1, Some("box")).unwrap().contains("from box"));
        assert_eq!((coming.note(2, None), coming.due()), (None, None));
        coming.leave();
        assert_eq!(coming.note(1, None), None);
    }
}
