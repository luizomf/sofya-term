//! What macOS asks and tells an app's delegate. winit's delegate doesn't answer these, and winit
//! takes no other, so this adds the answers to the one it has.
#![cfg(target_os = "macos")]

use std::{ffi::CStr, ptr, sync::OnceLock};

use objc2::{
    MainThreadMarker, ffi,
    runtime::{AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply as Answer};

static ASK: OnceLock<fn() -> bool> = OnceLock::new();
static TELL: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// From now on `ask` says whether the app may quit, by Command Q, the menu, the Dock or a logout.
///
/// False when that can't be arranged: the event loop has to be there already, and it works only
/// once.
#[must_use]
pub fn ask_first(ask: fn() -> bool) -> bool {
    let answer: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> Answer = answer;
    // SAFETY: a function's address. The one who calls it gives it the type back, as the text below says.
    let answer: Imp = unsafe { std::mem::transmute(answer) };
    // It returns an NSUInteger (Q), and takes an object (@), the selector (:) and another object (@).
    ASK.set(ask).is_ok() && add(sel!(applicationShouldTerminate:), answer, c"Q@:@")
}

/// From now on `tell` hears of each click on the app in the Dock, and of whoever opens it while it
/// runs. False when that can't be arranged, as above.
#[must_use]
pub fn when_opened_again(tell: impl Fn() + Send + Sync + 'static) -> bool {
    let opened: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, Bool) -> Bool = opened;
    // SAFETY: as above.
    let opened: Imp = unsafe { std::mem::transmute(opened) };
    // As above, and it takes and returns a BOOL (B).
    let types = c"B@:@B";
    TELL.set(Box::new(tell)).is_ok() && add(sel!(applicationShouldHandleReopen:hasVisibleWindows:), opened, types)
}

/// Gives the delegate a method that it doesn't have. `types` is what it returns and takes.
fn add(selector: Sel, method: Imp, types: &CStr) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let Some(delegate) = NSApplication::sharedApplication(main).delegate() else { return false };
    let class = AsRef::<AnyObject>::as_ref(&*delegate).class();
    // SAFETY: the class lives as long as the program, and `types` is the type of `method`.
    unsafe { ffi::class_addMethod(ptr::from_ref(class).cast_mut(), selector, method, types.as_ptr()) }.as_bool()
}

extern "C-unwind" fn answer(_: &AnyObject, _: Sel, _: &AnyObject) -> Answer {
    if ASK.get().is_none_or(|ask| ask()) { Answer::TerminateNow } else { Answer::TerminateCancel }
}

extern "C-unwind" fn opened(_: &AnyObject, _: Sel, _: &AnyObject, _: Bool) -> Bool {
    if let Some(tell) = TELL.get() {
        tell();
    }
    Bool::YES // and macOS brings back a window that was minimized
}
