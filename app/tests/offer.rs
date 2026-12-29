//! Which key is which answer to a question that comes by itself: an Enter that was for something else is no yes.
#![cfg(target_os = "macos")]

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags as Flags, NSEventType,
    NSModalPanelRunLoopMode,
};
use objc2_foundation::{NSPoint, NSRunLoop, NSString, NSTimer};

const ENTER: (&str, u16) = ("\r", 36);
const ESCAPE: (&str, u16) = ("\u{1b}", 53);

/// Asks, and presses this once the question is there, in no window that anybody sees.
fn answer((letter, code): (&'static str, u16), held: Flags) -> bool {
    let press = RcBlock::new(move |_| {
        let main = MainThreadMarker::new().expect("timers run there");
        let app = NSApplication::sharedApplication(main);
        let window = app.modalWindow().expect("a question is open");
        let letter = NSString::from_str(letter);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::ZERO, held, 0.0, window.windowNumber(), None, &letter, &letter, false, code,
        )
        .expect("a key");
        // An app that nobody sees gets no key from macOS. This is what a window does with Enter, when nothing else takes it.
        if !window.performKeyEquivalent(&event) {
            match window.defaultButtonCell().filter(|_| code == ENTER.1) {
                // SAFETY: nobody sent it, and a button asks nothing of who does.
                Some(button) => unsafe { button.performClick(None) },
                None => app.postEvent_atStart(&event, false),
            }
        }
    });
    // SAFETY: the block stays on this thread, whose loop runs the timer.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(0.1, false, &press) };
    // SAFETY: it's the name of the mode of a question.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSModalPanelRunLoopMode) };
    sofya_app::offer("Is it a test?", "It is.", "Yes")
}

fn main() {
    let main = MainThreadMarker::new().expect("cargo runs this alone");
    NSApplication::sharedApplication(main).setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    assert!(!answer(ENTER, Flags::empty()), "Enter");
    assert!(!answer(ESCAPE, Flags::empty()), "Escape");
    assert!(answer(ENTER, Flags::Command), "Command Enter");
}
