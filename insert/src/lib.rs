//! What reaches a window with no key: `take_drops` is for what is dragged into it, `copied` for what
//! is pasted, and `take_text` for what the system types. And `copy`, for the way back.
//!
//! An emoji picked from the system's list, or words said aloud, reach an app as text that no key
//! typed. winit 0.30 drops it: it takes only what an input method was composing. So this has the
//! text composed first, all at once, and winit reports it as it does the rest, with an
//! `Ime::Commit`. winit 0.31 does so by itself, and this can go.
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

/// What winit does with text. None if it's not there to be found.
static INSERT: OnceLock<Option<Insert>> = OnceLock::new();

thread_local! {
    /// The text that comes now is a key's, and winit reports the key.
    static TYPING: Cell<bool> = const { Cell::new(false) };
}

/// Lets every window take text that comes with no key. `view` is what winit put in one of them. False when
/// that can't be arranged.
#[must_use]
pub fn take_text(view: &NSView) -> bool {
    INSERT.get_or_init(|| replace(view)).is_some()
}

fn replace(view: &NSView) -> Option<Insert> {
    let class = AsRef::<AnyObject>::as_ref(view).class();
    class.instance_method(sel!(insertText:replacementRange:))?; // or there's nothing to add to
    let class = ptr::from_ref(class).cast_mut();
    let watch: extern "C-unwind" fn(&NSView, Sel, &AnyObject) = watch;
    // SAFETY: a function's address. Whoever calls it gives it the type back, as the text below says.
    let watch: Imp = unsafe { mem::transmute(watch) };
    // SAFETY: the class lives as long as the program. The text is the type of `watch`: it returns
    // nothing (v), and takes an object (@), the selector (:) and another object (@).
    let watched = unsafe { ffi::class_addMethod(class, sel!(interpretKeyEvents:), watch, c"v@:@".as_ptr()) };
    if !watched.as_bool() {
        return None; // winit has one of its own now, and this one doesn't know it
    }
    let insert: extern "C-unwind" fn(&NSView, Sel, &AnyObject, NSRange) = insert;
    // SAFETY: as above.
    let insert: Imp = unsafe { mem::transmute(insert) };
    // SAFETY: as above, and this one takes a range too, which is a pair of NSUIntegers (Q).
    let old = unsafe {
        let types = c"v@:@{_NSRange=QQ}".as_ptr();
        ffi::class_replaceMethod(class, sel!(insertText:replacementRange:), insert, types)
    };
    // SAFETY: that's the type of this method, in winit as in any view that takes text.
    old.map(|old| unsafe { mem::transmute::<Imp, Insert>(old) })
}

/// winit asks this of its view for each key. The system answers with calls to the view, and one of
/// them may be to `insert`.
extern "C-unwind" fn watch(view: &NSView, _: Sel, events: &AnyObject) {
    let before = TYPING.replace(true);
    // SAFETY: the system's own, which the class had before, with what it was given.
    let () = unsafe { msg_send![super(view, NSView::class()), interpretKeyEvents: events] };
    TYPING.set(before);
}

extern "C-unwind" fn insert(view: &NSView, selector: Sel, text: &AnyObject, place: NSRange) {
    let Some(Some(insert)) = INSERT.get() else { return };
    if !TYPING.get() {
        compose(view, text);
    }
    // SAFETY: what it was called with.
    unsafe { insert(view, selector, text, place) };
    if !TYPING.get() {
        // Or winit takes the next key for the end of a composition, and drops it.
        compose(view, ns_string!(""));
    }
}

/// Has the system forget an accent that waits for its letter, or whatever else is being composed: the next key begins
/// anew. winit says so with an empty `Ime::Preedit`.
pub fn stop_composing(view: &NSView) {
    // SAFETY: a method of any view that takes text. winit's passes it on to the system.
    let () = unsafe { msg_send![view, unmarkText] };
}

fn compose(view: &NSView, text: &AnyObject) {
    let nowhere = NSRange::new(NSNotFound.cast_unsigned(), 0);
    // SAFETY: winit's view has this method, which is how an input method shows what it composes.
    let () =
        unsafe { msg_send![view, setMarkedText: text, selectedRange: NSRange::new(0, 0), replacementRange: nowhere] };
}
