//! What's typed for a window that another machine is about to begin: that takes as long as the way there and back, and whoever
//! opened it types on. It waits here, and is the first that the new one gets.

use sofya_wire::Request;

/// One that was asked for.
struct Begun {
    /// Of the order, as its answer has it.
    order: u64,
    typed: Vec<Request>,
}

/// Those that a window of the app asked for, in order.
#[derive(Default)]
pub struct Coming {
    begun: Vec<Begun>,
    /// The pane where its user is meanwhile. Somewhere else they type for what they see.
    from: u32,
}

impl Coming {
    pub fn expect(&mut self, order: u64, from: u32) {
        self.from = from;
        self.begun.push(Begun { order, typed: vec![] });
    }

    /// Whether what's typed where this pane shows is for one of these.
    pub const fn takes(&self, shown: u32) -> bool {
        !self.begun.is_empty() && self.from == shown
    }

    /// For the last that was asked for.
    pub fn hold(&mut self, request: Request) {
        if let Some(last) = self.begun.last_mut() {
            last.typed.push(request);
        }
    }

    /// What was typed for the one of this order. None if it's not of this window.
    pub fn end(&mut self, order: u64) -> Option<Vec<Request>> {
        let at = self.begun.iter().position(|begun| begun.order == order)?;
        Some(self.begun.remove(at).typed)
    }

    /// It shows this one now, which began, and its user waits there for the others.
    pub const fn go_on(&mut self, shown: u32) {
        self.from = shown;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_goes_to_the_last_that_was_asked_for_unless_its_user_went_elsewhere() {
        let mut coming = Coming::default();
        let text = |text: &str| Request::Text(text.into());
        assert!(!coming.takes(0) && !coming.takes(1));
        coming.expect(7, 1);
        coming.hold(text("a"));
        coming.expect(8, 1);
        coming.hold(text("b"));
        assert!(coming.takes(1) && !coming.takes(2), "it's for the other tab");
        assert_eq!(coming.end(9), None, "of another window");
        assert_eq!(coming.end(7), Some(vec![text("a")]));
        coming.go_on(3);
        assert!(coming.takes(3) && !coming.takes(1));
        coming.hold(text("c"));
        assert_eq!(coming.end(8), Some(vec![text("b"), text("c")]));
        assert!(!coming.takes(3));
    }
}
