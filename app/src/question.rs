use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication};
use objc2_foundation::{NSString, ns_string};

static OPEN: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Shows an alert with a question, and waits for one of these answers. Enter is the first, and Escape none of
/// them.
#[must_use]
pub fn ask(question: &str, details: &str, answers: &[&str]) -> Option<usize> {
    let main = MainThreadMarker::new()?;
    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(question));
    alert.setInformativeText(&NSString::from_str(details));
    for answer in answers {
        alert.addButtonWithTitle(&NSString::from_str(answer));
    }
    alert.addButtonWithTitle(ns_string!("Cancel"));
    // Or macOS would tell the user that this app keeps the Mac on, instead of asking it to quit.
    alert.window().setPreventsApplicationTerminationWhenModal(false);
    OPEN.store(true, Relaxed);
    let answer = loop {
        // The Dock tells an app to quit without bringing it to the front, and nobody would see this.
        #[expect(deprecated, reason = "what came after it only asks, and may hear no")]
        NSApplication::sharedApplication(main).activateIgnoringOtherApps(true);
        let answer = alert.runModal() - NSAlertFirstButtonReturn;
        if !AGAIN.swap(false, Relaxed) {
            break answer;
        }
    };
    OPEN.store(false, Relaxed);
    usize::try_from(answer).ok().filter(|answer| *answer < answers.len())
}

/// Whether an alert waits for its answer.
pub fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// Somebody tells the app to quit while it asks something, and macOS takes that for a Cancel.
pub fn ask_again() {
    AGAIN.store(true, Relaxed);
}
