//! What gets into a window without a key: `take_drops` is for what is dragged into it, `copied` for what is pasted, and
//! `take_text` for what the system types. And `copy`, for the way back.
//!
//! An emoji from the system's list, or dictated text, reaches an app as text that no key typed. winit 0.30 drops that,
//! since it only takes what an input method was composing. So this has the text composed first, all at once, and winit
//! reports it as usual, with an `Ime::Commit`. winit 0.31 does this by itself, and then this can go.
#![cfg(target_os = "macos")]

mod dropped;

use std::{cell::Cell, mem, ptr, sync::OnceLock};

use objc2::{
    ClassType, ffi, msg_send,
    runtime::{AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::NSView;
use objc2_foundation::{NSNotFound, NSRange, ns_string};

pub use dropped::{Piece, copied, copied_picture, copy, take_drops, typed};

type Insert = unsafe extern "C-unwind" fn(&NSView, Sel, &AnyObject, NSRange);

/// winit's own method for text. None if it wasn't found.
static INSERT: OnceLock<Option<Insert>> = OnceLock::new();

thread_local! {
    /// The text that comes now is from a key, which winit reports by itself.
    static TYPING: Cell<bool> = const { Cell::new(false) };
}

/// Lets all windows take text that comes without a key. `view` is winit's, from any of them. False if this fails.
#[must_use]
pub fn take_text(view: &NSView) -> bool {
    INSERT.get_or_init(|| replace(view)).is_some()
}

fn replace(view: &NSView) -> Option<Insert> {
    let class = AsRef::<AnyObject>::as_ref(view).class();
    class.instance_method(sel!(insertText:replacementRange:))?; // without it there's nothing to replace
    let class = ptr::from_ref(class).cast_mut();
    let watch: extern "C-unwind" fn(&NSView, Sel, &AnyObject) = watch;
    // SAFETY: a function's address. The caller gives it its type back, by the text below.
    let watch: Imp = unsafe { mem::transmute(watch) };
    // SAFETY: the class lives as long as the program. The text is the type of `watch`: it returns
    // nothing (v), and takes an object (@), the selector (:) and another object (@).
    let watched = unsafe { ffi::class_addMethod(class, sel!(interpretKeyEvents:), watch, c"v@:@".as_ptr()) };
    if !watched.as_bool() {
        return None; // this version of winit has its own, which isn't known here
    }
    let insert: extern "C-unwind" fn(&NSView, Sel, &AnyObject, NSRange) = insert;
    // SAFETY: as above.
    let insert: Imp = unsafe { mem::transmute(insert) };
    // SAFETY: as above, and this one takes a range too, which is a pair of NSUIntegers (Q).
    let old = unsafe {
        let types = c"v@:@{_NSRange=QQ}".as_ptr();
        ffi::class_replaceMethod(class, sel!(insertText:replacementRange:), insert, types)
    };
    // SAFETY: the type of this method in any view that takes text, winit's included.
    old.map(|old| unsafe { mem::transmute::<Imp, Insert>(old) })
}

/// winit calls this on its view for each key. The system answers by calling the view, and that may include `insert`.
extern "C-unwind" fn watch(view: &NSView, _: Sel, events: &AnyObject) {
    let before = TYPING.replace(true);
    // SAFETY: the method of the superclass, which the view had before, with the same argument.
    let () = unsafe { msg_send![super(view, NSView::class()), interpretKeyEvents: events] };
    TYPING.set(before);
}

extern "C-unwind" fn insert(view: &NSView, selector: Sel, text: &AnyObject, place: NSRange) {
    let Some(Some(insert)) = INSERT.get() else { return };
    if !TYPING.get() {
        compose(view, text);
    }
    // SAFETY: the arguments of this call.
    unsafe { insert(view, selector, text, place) };
    if !TYPING.get() {
        // Otherwise winit takes the next key for the end of a composition, and drops it.
        compose(view, ns_string!(""));
    }
}

/// Has the system drop an accent that waits for its letter, or whatever else is being composed. winit reports that as
/// an empty `Ime::Preedit`.
pub fn stop_composing(view: &NSView) {
    // SAFETY: a method of any view that takes text. winit's passes it on to the system.
    let () = unsafe { msg_send![view, unmarkText] };
}

fn compose(view: &NSView, text: &AnyObject) {
    let nowhere = NSRange::new(NSNotFound.cast_unsigned(), 0);
    // SAFETY: winit's view has this method, by which an input method shows what it composes.
    let () =
        unsafe { msg_send![view, setMarkedText: text, selectedRange: NSRange::new(0, 0), replacementRange: nowhere] };
}
