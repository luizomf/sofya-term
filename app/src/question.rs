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

/// Shows an alert with a question, and waits for one of these answers. Enter is the first, and Escape none of
/// them.
#[must_use]
pub fn ask(question: &str, details: &str, answers: &[&str]) -> Option<usize> {
    let main = MainThreadMarker::new()?;
    let answer = show(main, &alert(main, question, details, answers)) - NSAlertFirstButtonReturn;
    usize::try_from(answer).ok().filter(|answer| *answer < answers.len())
}

/// Whether the answer to this one is `yes`.
///
/// It may come by itself while its user types something else, so that takes a click, and no key: Command Enter is full screen in a
/// window of this app, and what sends a message in others. With no Command, Enter and Escape are Cancel. No other key does anything
/// to the question, and those with Command go on to the app, which may be told to quit.
#[must_use]
pub fn offer(question: &str, details: &str, yes: &str) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let alert = alert(main, question, details, &[yes]);
    let buttons = alert.buttons();
    let [Some(yes), Some(cancel)] = [buttons.firstObject(), buttons.lastObject()] else { return false };
    yes.setKeyEquivalent(ns_string!(""));
    cancel.setKeyEquivalent(ns_string!("\r")); // which shows it as the one that Enter presses
    // Not by what each button takes: for macOS the Enter of the keypad, and Fn Enter, is that of the first button whatever that one
    // asks for, and with Tab and the space bar somebody may get to any button.
    let keys = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: macOS lends it for the time of the call.
        let key = unsafe { event.as_ref() };
        let cancels = CANCELS.contains(&key.keyCode());
        match (key.modifierFlags().contains(Flags::Command), cancels) {
            (true, false) => return event.as_ptr(),
            // SAFETY: nobody sent it, and a button asks nothing of who does.
            (false, true) => unsafe { cancel.performClick(None) },
            _ => {}
        }
        ptr::null_mut()
    });
    // SAFETY: the block returns the event that it was given, or null.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &keys) };
    let answer = show(main, &alert);
    if let Some(monitor) = monitor {
        // SAFETY: it's the one that came from there, and goes once.
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
    answer == NSAlertFirstButtonReturn
}

/// Enter, that of the keypad, which is Fn Enter too, and Escape.
const CANCELS: [u16; 3] = [36, 76, 53];

fn alert(main: MainThreadMarker, question: &str, details: &str, answers: &[&str]) -> Retained<NSAlert> {
    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(question));
    alert.setInformativeText(&NSString::from_str(details));
    for answer in answers {
        alert.addButtonWithTitle(&NSString::from_str(answer));
    }
    alert.addButtonWithTitle(ns_string!("Cancel"));
    // Or macOS would tell the user that this app keeps the Mac on, instead of asking it to quit.
    alert.window().setPreventsApplicationTerminationWhenModal(false);
    alert
}

fn show(main: MainThreadMarker, alert: &NSAlert) -> NSModalResponse {
    let before = OPEN.swap(true, Relaxed);
    let answer = loop {
        // The Dock tells an app to quit without bringing it to the front, and nobody would see this.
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

/// Whether an alert waits for its answer.
pub fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// Somebody tells the app to quit while it asks something, and macOS takes that for a Cancel.
pub fn ask_again() {
    AGAIN.store(true, Relaxed);
}
