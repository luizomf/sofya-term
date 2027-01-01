//! Which key gives which answer to an unexpected question: nothing that was typed for something else is a yes.
#![cfg(target_os = "macos")]

use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
};

use block2::RcBlock;
use objc2::{MainThreadMarker, Message as _, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSButton, NSEvent, NSEventModifierFlags as Flags, NSEventType,
    NSModalPanelRunLoopMode, NSView, NSWindow,
};
use objc2_foundation::{NSPoint, NSRunLoop, NSString, NSTimer};

type Key = (&'static str, u16);
const ENTER: Key = ("\r", 36);
/// Also Fn Enter on a laptop.
const KEYPAD_ENTER: Key = ("\u{3}", 76);
const ESCAPE: Key = ("\u{1b}", 53);
const TAB: Key = ("\t", 48);
const SPACE: Key = (" ", 49);
const LETTER: Key = ("p", 35);

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Yes,
    No,
    None,
}

/// Does this so many seconds after a question has opened.
fn later(seconds: f64, does: impl Fn(&NSApplication, &NSWindow) + 'static) -> Retained<NSTimer> {
    let does = RcBlock::new(move |_| {
        let main = MainThreadMarker::new().expect("timers run there");
        let app = NSApplication::sharedApplication(main);
        does(&app, &app.modalWindow().expect("a question is open"));
    });
    // SAFETY: the block stays on this thread, whose loop runs the timer.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &does) };
    // SAFETY: a constant of the system, for the mode of an alert.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSModalPanelRunLoopMode) };
    timer
}

thread_local! {
    static GIVEN_UP: Cell<bool> = const { Cell::new(false) };
}

/// Asks, and does this while the question is open. Its window is never visible.
fn answer_to(does: impl Fn(&NSApplication, &NSWindow) + 'static) -> Answer {
    GIVEN_UP.set(false);
    let gives_up = Rc::new(OnceCell::new());
    let begins = Rc::clone(&gives_up);
    let does = later(0.1, move |app, window| {
        does(app, window);
        // Only from now on, or on a busy machine it may be time for both at once, before any key is read.
        let _ = begins.set(later(0.5, |app, _| {
            GIVEN_UP.set(true);
            app.abortModal();
        }));
    });
    let is_yes = sofya_app::offer("Is it a test?", "It is.", YES);
    does.invalidate();
    gives_up.get().expect("it began").invalidate();
    match (GIVEN_UP.get(), is_yes) {
        (true, _) => Answer::None,
        (_, true) => Answer::Yes,
        (_, false) => Answer::No,
    }
}

const YES: &str = "Put It There";

fn answer(keys: &[Key], held: Flags) -> Answer {
    let keys = keys.to_vec();
    answer_to(move |app, window| {
        for (letter, code) in keys.iter().rev() {
            let letter = NSString::from_str(letter);
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::ZERO, held, 0.0, window.windowNumber(), None, &letter, &letter, false, *code,
            )
            .expect("a key");
            // Through the queue of events, past the monitors.
            app.postEvent_atStart(&event, true);
        }
    })
}

fn button(view: &NSView, says: &str) -> Option<Retained<NSButton>> {
    let found = view.downcast_ref::<NSButton>().filter(|button| button.title().to_string() == says);
    found.map(NSButton::retain).or_else(|| view.subviews().to_vec().iter().find_map(|inside| button(inside, says)))
}

fn main() {
    let main = MainThreadMarker::new().expect("cargo runs this alone");
    NSApplication::sharedApplication(main).setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    for held in [Flags::empty(), Flags::Shift, Flags::Control, Flags::Option, Flags::Function, Flags::NumericPad] {
        for key in [ENTER, KEYPAD_ENTER, ESCAPE] {
            assert_eq!(answer(&[key], held), Answer::No, "{key:?} with {held:?}");
        }
        for key in [TAB, SPACE, LETTER] {
            assert_eq!(answer(&[key], held), Answer::None, "{key:?} with {held:?}");
        }
    }
    assert_eq!(answer(&[LETTER, TAB, SPACE, ENTER], Flags::empty()), Answer::No, "a line that was for a shell");
    // In a window of this app these are full screen, or go from the panel to a tab.
    for held in
        [Flags::Command, Flags::Command | Flags::Shift, Flags::Command | Flags::Option, Flags::Command | Flags::Control]
    {
        for key in [ENTER, KEYPAD_ENTER, ESCAPE, TAB, SPACE, LETTER] {
            assert_eq!(answer(&[key], held), Answer::None, "{key:?} with {held:?}");
        }
    }
    let click = |says| {
        answer_to(move |_, window| {
            let all = window.contentView().expect("a question has a view");
            // SAFETY: a button doesn't care who the sender is, so there's none.
            unsafe { button(&all, says).expect("a button").performClick(None) };
        })
    };
    assert_eq!([click(YES), click("Cancel")], [Answer::Yes, Answer::No], "and a click is what says yes");
}
