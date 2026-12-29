//! Whether the screen is at the end, which a window has to be told: what it gets is only the screen.

use sofya_wire::{SCROLLED, Scrolled};

use super::*;

/// Of a screen with 10 rows: 100 lines and the one of the cursor.
const LINES: &str = "i=1; while [ $i -le 100 ]; do echo line $i; i=$((i+1)); done; printf end";
const ABOVE: u32 = 91;

fn is_at(frame: &Frame, above: u32) -> bool {
    frame.scrolled == Scrolled { above, below: ABOVE - above }
}

#[test]
fn a_window_knows_when_its_screen_is_not_at_the_end() {
    let server = Server::start("scrolled", &sh(&format!("{LINES}; sleep 60")));
    let mut window = server.window();
    window.see("end");
    assert_eq!(window.frame.scrolled, Scrolled { above: ABOVE, below: 0 });
    window.point(0, 0, Act::Wheel(-3));
    window.until(|frame| is_at(frame, ABOVE - 3) && frame.text().starts_with("line 89\n"), "three rows up");
    window.ask(&Request::Scroll(Scroll::Top));
    window.until(|frame| is_at(frame, 0), "the beginning");

    // A window that comes later shows what this one left.
    drop(window);
    let mut window = server.window();
    window.until(|frame| is_at(frame, 0), "the same place");
    window.ask(&Request::Scroll(Scroll::Bottom));
    window.until(|frame| is_at(frame, ABOVE), "the end again");
    window.ask(&Request::Scroll(Scroll::PageUp));
    window.until(|frame| is_at(frame, ABOVE - 10), "a page up");
    window.type_in("x");
    window.until(|frame| is_at(frame, ABOVE), "whoever types is at the end");

    window.ask(&Request::Scroll(Scroll::PageUp));
    window.until(|frame| frame.scrolled.below > 0, "a page up");
    window.ask(&Request::Clear);
    window.until(|frame| frame.scrolled == Scrolled::default(), "nothing is left above");
}

#[test]
fn what_is_printed_goes_below_a_screen_that_somebody_scrolled_and_above_any_other() {
    let server = Server::start("goes-on", &sh("i=0; while :; do echo line $i; i=$((i+1)); sleep 0.01; done"));
    let mut window = server.window();
    window.until(|frame| frame.scrolled.above > 0, "more than fits");
    let first = window.frame.scrolled;
    window.until(|frame| frame.scrolled.above > first.above + 20, "more above");
    assert_eq!((first.below, window.frame.scrolled.below), (0, 0), "at the end all the time");
    window.ask(&Request::Scroll(Scroll::PageUp));
    window.until(|frame| frame.scrolled.below > 0, "a page up");
    let first = window.frame.scrolled;
    window.until(|frame| frame.scrolled.below > first.below + 20, "more below");
    assert_eq!(window.frame.scrolled.above, first.above, "and it stays where it is");
}

/// It would take it for noise, and close the tab.
#[test]
fn a_window_from_before_is_told_nothing_that_it_does_not_know() {
    let server = Server::start("scrolled-old", &sh(&format!("{LINES}; sleep 60")));
    for version in *VERSIONS.start()..SCROLLED {
        let mut window = server.stranger();
        window.ask(&Request::Hello(version));
        window.ask(&attach());
        window.ask(&Request::Scroll(Scroll::Bottom));
        window.see("end");
        window.ask(&Request::Scroll(Scroll::Top));
        window.wait(|screen| screen.starts_with("line 1\n"), "the beginning");
        assert_eq!(window.frame.scrolled, Scrolled::default(), "version {version}");
    }
}
