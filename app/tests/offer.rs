//! Which key is which answer to a question that comes by itself: nothing that was typed for something else is a yes.
#![cfg(target_os = "macos")]

use std::cell::Cell;

use block2::RcBlock;
use objc2::{MainThreadMarker, Message as _, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSButton, NSEvent, NSEventModifierFlags as Flags, NSEventType,
    NSModalPanelRunLoopMode, NSView, NSWindow,
};
use objc2_foundation::{NSPoint, NSRunLoop, NSString, NSTimer};

type Key = (&'static str, u16);
const ENTER: Key = ("\r", 36);
/// That of the keypad, and Fn Enter on a laptop.
const KEYPAD_ENTER: Key = ("\u{3}", 76);
const ESCAPE: Key = ("\u{1b}", 53);
const TAB: Key = ("\t", 48);
const SPACE: Key = (" ", 49);
const LETTER: Key = ("p", 35);

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Yes,
    No,
    /// It's still open.
    None,
}

/// Does this once a question is open, so many seconds later.
fn later(seconds: f64, does: impl Fn(&NSApplication, &NSWindow) + 'static) -> Retained<NSTimer> {
    let does = RcBlock::new(move |_| {
        let main = MainThreadMarker::new().expect("timers run there");
        let app = NSApplication::sharedApplication(main);
        does(&app, &app.modalWindow().expect("a question is open"));
    });
    // SAFETY: the block stays on this thread, whose loop runs the timer.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &does) };
    // SAFETY: it's the name of the mode of a question.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSModalPanelRunLoopMode) };
    timer
}

thread_local! {
    static GIVEN_UP: Cell<bool> = const { Cell::new(false) };
}

/// Asks, and does this once the question is there, in no window that anybody sees.
fn answer_to(does: impl Fn(&NSApplication, &NSWindow) + 'static) -> Answer {
    GIVEN_UP.set(false);
    let does = later(0.1, does);
    let gives_up = later(0.6, |app, _| {
        GIVEN_UP.set(true);
        app.abortModal();
    });
    let is_yes = sofya_app::offer("Is it a test?", "It is.", YES);
    does.invalidate();
    gives_up.invalidate();
    match (GIVEN_UP.get(), is_yes) {
        (true, _) => Answer::None,
        (_, true) => Answer::Yes,
        (_, false) => Answer::No,
    }
}

const YES: &str = "Put It There";

/// What these keys answer, pressed one after the other.
fn answer(keys: &[Key], held: Flags) -> Answer {
    let keys = keys.to_vec();
    answer_to(move |app, window| {
        for (letter, code) in keys.iter().rev() {
            let letter = NSString::from_str(letter);
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::ZERO, held, 0.0, window.windowNumber(), None, &letter, &letter, false, *code,
            )
            .expect("a key");
            // By the way of all keys, past whoever looks at them first.
            app.postEvent_atStart(&event, true);
        }
    })
}

/// The button that says this, wherever the question keeps it.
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
    // It's full screen in a window of this app, and what goes to a tab from its panel.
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
            // SAFETY: nobody sent it, and a button asks nothing of who does.
            unsafe { button(&all, says).expect("a button").performClick(None) };
        })
    };
    assert_eq!([click(YES), click("Cancel")], [Answer::Yes, Answer::No], "and a click is what says yes");
}
