//! Command Q, the menu, the Dock and a logout all end in one question from macOS to the app's
//! delegate: may you quit? winit's delegate doesn't answer it, which means yes, and winit takes no
//! other delegate, so this adds the answer to the one it has.
#![cfg(target_os = "macos")]

use std::sync::OnceLock;

use objc2::{
    MainThreadMarker, ffi,
    runtime::{AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply as Answer};

static ASK: OnceLock<fn() -> bool> = OnceLock::new();

/// From now on `ask` says whether the app may quit. False when that can't be arranged: the event
/// loop has to be there already, and it works only once.
#[must_use]
pub fn ask_first(ask: fn() -> bool) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let Some(delegate) = NSApplication::sharedApplication(main).delegate() else { return false };
    if ASK.set(ask).is_err() {
        return false;
    }
    let class = AsRef::<AnyObject>::as_ref(&*delegate).class();
    let answer: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> Answer = answer;
    // SAFETY: a function's address. The one who calls it gives it the type back, as the text below says.
    let answer: Imp = unsafe { std::mem::transmute(answer) };
    // SAFETY: the class lives as long as the program. The text is the type of `answer`: it returns
    // an NSUInteger (Q), and takes an object (@), the selector (:) and another object (@).
    unsafe {
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(applicationShouldTerminate:),
            answer,
            c"Q@:@".as_ptr(),
        )
    }
    .as_bool()
}

extern "C-unwind" fn answer(_: &AnyObject, _: Sel, _: &AnyObject) -> Answer {
    if ASK.get().is_none_or(|ask| ask()) { Answer::TerminateNow } else { Answer::TerminateCancel }
}
