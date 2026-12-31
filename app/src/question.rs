use std::{
    ptr::{self, NonNull},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSEvent, NSEventMask, NSEventModifierFlags as Flags,
    NSModalResponse,
};
use objc2_foundation::{NSString, ns_string};

static OPEN: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Shows an alert, and waits. Returns the index of the answer. Enter is the first one, and Escape gives None.
#[must_use]
pub fn ask(question: &str, details: &str, answers: &[&str]) -> Option<usize> {
    let main = MainThreadMarker::new()?;
    let answer = show(main, &alert(main, question, details, answers)) - NSAlertFirstButtonReturn;
    usize::try_from(answer).ok().filter(|answer| *answer < answers.len())
}

/// Asks something that its user isn't expecting, and returns whether the answer is `yes`.
///
/// They may be typing something else, so a yes takes a click. No key gives it, not even Command Enter, which is full
/// screen in a window of this app and sends a message in others. Enter and Escape without Command are Cancel. No other
/// key does anything here, and those with Command go on to the app, which may be told to quit.
#[must_use]
pub fn offer(question: &str, details: &str, yes: &str) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let alert = alert(main, question, details, &[yes]);
    let buttons = alert.buttons();
    let [Some(yes), Some(cancel)] = [buttons.firstObject(), buttons.lastObject()] else { return false };
    yes.setKeyEquivalent(ns_string!(""));
    cancel.setKeyEquivalent(ns_string!("\r")); // so that it looks like the default button
    // The keys of the buttons aren't enough. macOS gives the Enter of the keypad, and Fn Enter, to the first button
    // whatever its key is, and with Tab and the space bar any button can be pressed.
    let keys = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: the event is valid during the call.
        let key = unsafe { event.as_ref() };
        let cancels = CANCELS.contains(&key.keyCode());
        match (key.modifierFlags().contains(Flags::Command), cancels) {
            (true, false) => return event.as_ptr(),
            // SAFETY: a button doesn't care who the sender is, so there's none.
            (false, true) => unsafe { cancel.performClick(None) },
            _ => {}
        }
        ptr::null_mut()
    });
    // SAFETY: the block returns the event that it was given, or null.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &keys) };
    let answer = show(main, &alert);
    if let Some(monitor) = monitor {
        // SAFETY: it's the monitor from above, and is removed once.
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
    answer == NSAlertFirstButtonReturn
}

/// Enter, the Enter of the keypad, which is also Fn Enter, and Escape.
const CANCELS: [u16; 3] = [36, 76, 53];

fn alert(main: MainThreadMarker, question: &str, details: &str, answers: &[&str]) -> Retained<NSAlert> {
    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(question));
    alert.setInformativeText(&NSString::from_str(details));
    for answer in answers {
        alert.addButtonWithTitle(&NSString::from_str(answer));
    }
    alert.addButtonWithTitle(ns_string!("Cancel"));
    // Otherwise macOS would tell the user that this app prevents the shutdown, instead of asking the app to quit.
    alert.window().setPreventsApplicationTerminationWhenModal(false);
    alert
}

fn show(main: MainThreadMarker, alert: &NSAlert) -> NSModalResponse {
    let before = OPEN.swap(true, Relaxed);
    let answer = loop {
        // The Dock tells an app to quit without bringing it to the front, and nobody would see the question.
        #[expect(deprecated, reason = "what came after it only asks, and may hear no")]
        NSApplication::sharedApplication(main).activateIgnoringOtherApps(true);
        let answer = alert.runModal();
        if !AGAIN.swap(false, Relaxed) {
            break answer;
        }
    };
    OPEN.store(before, Relaxed); // one may be over another
    answer
}

pub fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// Notes that somebody told the app to quit during a question, which macOS turns into a Cancel.
pub fn ask_again() {
    AGAIN.store(true, Relaxed);
}
