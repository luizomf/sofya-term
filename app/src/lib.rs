//! What macOS asks an app and tells it, and winit doesn't pass on. Most of it goes to the delegate of the app. winit's
//! delegate doesn't answer these, and winit accepts no other, so this adds the methods to that one.
#![cfg(target_os = "macos")]

mod button;
mod keyboard;
mod menu;
mod question;
mod recorded;

use std::{
    cell::Cell,
    ffi::CStr,
    mem, process,
    ptr::{self, NonNull},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

use block2::RcBlock;
use objc2::{
    MainThreadMarker, ffi,
    runtime::{AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationTerminateReply as Answer, NSEvent, NSEventMask, NSEventModifierFlags as Flags,
    NSWorkspace, NSWorkspaceDidWakeNotification,
};
use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGEventType};
use objc2_foundation::{NSAppleEventManager, NSNotification, NSRunLoop, NSString};

pub use button::{Face, add_buttons, draw_button, show_buttons};
pub use keyboard::key_above_tab;
pub use menu::{
    HELP, Keys, Line, Needs, Own, Titled, WINDOW, close_aside, keep_one_full_screen, name_item, show_menus,
};
pub use question::{ask, offer};
pub use recorded::{is_heard, is_screen_watched};

/// The parameter of a quit event that says why the user's session ends. A quit from the Dock doesn't have it.
const REASON: u32 = u32::from_be_bytes(*b"why?");

/// Asks before the app quits, and returns whether it may.
pub type Question = Box<dyn FnOnce() -> bool>;

static ASK: OnceLock<fn() -> Option<Question>> = OnceLock::new();
/// Such a question is open, or about to be.
static ASKING: AtomicBool = AtomicBool::new(false);
/// The app is about to end, and nothing is left to ask.
static DECIDED: AtomicBool = AtomicBool::new(false);
static TELL: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Sets the handler for when somebody quits the app, by Command Q, the menu or the Dock. `ask` returns the question to
/// ask first, if there's one.
///
/// A logout or a shutdown never waits, so then nothing is asked.
///
/// False if this fails: the event loop has to exist already, and it only works once.
#[must_use]
pub fn ask_first(ask: fn() -> Option<Question>) -> bool {
    let answer: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> Answer = answer;
    // SAFETY: a function's address. The caller gives it its type back, by the text below.
    let answer: Imp = unsafe { mem::transmute(answer) };
    // It returns an NSUInteger (Q), and takes an object (@), the selector (:) and another object (@).
    ASK.set(ask).is_ok() && add(sel!(applicationShouldTerminate:), answer, c"Q@:@")
}

/// Sets the handler for when the app is opened again: by a click in the Dock, or by somebody who opens it while it
/// runs. False if this fails, as above.
#[must_use]
pub fn when_opened_again(tell: impl Fn() + Send + Sync + 'static) -> bool {
    let opened: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, Bool) -> Bool = opened;
    // SAFETY: as above.
    let opened: Imp = unsafe { mem::transmute(opened) };
    // As above, and it takes and returns a BOOL (B).
    let types = c"B@:@B";
    TELL.set(Box::new(tell)).is_ok() && add(sel!(applicationShouldHandleReopen:hasVisibleWindows:), opened, types)
}

pub fn when_it_wakes(tell: impl Fn() + 'static) {
    let tell = RcBlock::new(move |_: NonNull<NSNotification>| tell());
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: a constant of the system.
    let woke = unsafe { NSWorkspaceDidWakeNotification };
    // SAFETY: without a queue the block runs where the notification is posted, which is the main thread for this one.
    let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(woke), None, None, &tell) };
    mem::forget(observer); // for as long as the app runs
}

/// Shows this number on the app's icon in the Dock, or none for 0. macOS leaves it out if the user doesn't allow it in
/// System Settings, Notifications.
pub fn show_count(count: usize) {
    let Some(main) = MainThreadMarker::new() else { return };
    let text = match count {
        0 => None,
        1..100 => Some(count.to_string()),
        _ => Some("99+".into()),
    };
    NSApplication::sharedApplication(main)
        .dockTile()
        .setBadgeLabel(text.map(|text| NSString::from_str(&text)).as_deref());
}

/// How long nobody has used this Mac: no keyboard, no mouse, nothing else.
#[must_use]
pub fn untouched() -> Duration {
    const ANY: CGEventType = CGEventType(u32::MAX);
    let seconds = CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::CombinedSessionState, ANY);
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

/// Sets the handler of shortcuts for when no window has the keyboard: `take` gets the letter that was pressed with
/// Command, and whether Shift is down. It returns whether it used the letter.
pub fn watch_keys(take: impl Fn(&str, bool) -> bool + 'static) {
    let watch = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: the event is valid during the call.
        let key = unsafe { event.as_ref() };
        let nobody =
            MainThreadMarker::new().is_some_and(|main| NSApplication::sharedApplication(main).keyWindow().is_none());
        // Once for a key that is held: the menus take the rest, and do nothing with it.
        let taken = nobody
            && !key.isARepeat()
            && with_command(key.modifierFlags()).is_some_and(|shift| {
                key.charactersIgnoringModifiers().is_some_and(|letter| take(&letter.to_string().to_lowercase(), shift))
            });
        if taken { ptr::null_mut() } else { event.as_ptr() }
    });
    // SAFETY: the block returns the event that it was given, or null.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &watch) };
    mem::forget(monitor); // for as long as the app runs
}

/// Whether Shift is down too. None unless Command is down, without Option or Control.
fn with_command(flags: Flags) -> Option<bool> {
    let held = flags & (Flags::Command | Flags::Shift | Flags::Option | Flags::Control);
    let shift = held.contains(Flags::Shift);
    (held.difference(Flags::Shift) == Flags::Command).then_some(shift)
}

/// Whether a question of this app is open, or about to be.
#[must_use]
pub fn is_asking() -> bool {
    ASKING.load(Relaxed) || question::is_open()
}

/// Adds a method to the delegate. `types` encodes what it returns and takes.
fn add(selector: Sel, method: Imp, types: &CStr) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let Some(delegate) = NSApplication::sharedApplication(main).delegate() else { return false };
    let class = AsRef::<AnyObject>::as_ref(&*delegate).class();
    // SAFETY: the class lives as long as the program, and `types` is the type of `method`.
    unsafe { ffi::class_addMethod(ptr::from_ref(class).cast_mut(), selector, method, types.as_ptr()) }.as_bool()
}

extern "C-unwind" fn answer(_: &AnyObject, _: Sel, _: &AnyObject) -> Answer {
    if is_logout() {
        if question::is_open() {
            // Returning isn't possible: the caller further down waits for an answer, and winit would panic if it heard
            // of the end while it's still busy with the event that brought the question.
            process::exit(0);
        }
        DECIDED.store(true, Relaxed);
        return Answer::TerminateNow;
    }
    if question::is_open() {
        question::ask_again();
        return Answer::TerminateCancel;
    }
    if DECIDED.load(Relaxed) {
        return Answer::TerminateNow;
    }
    if ASKING.load(Relaxed) {
        return Answer::TerminateCancel;
    }
    let Some(question) = ASK.get().and_then(|ask| ask()) else { return Answer::TerminateNow };
    ASKING.store(true, Relaxed);
    ask_later(question);
    Answer::TerminateCancel
}

/// Answers macOS at once with a no, and asks after that. While a quit has no answer macOS accepts no other, not even
/// from a logout. If the user agrees, the app quits by itself.
fn ask_later(question: Question) {
    let question = Cell::new(Some(question));
    let ask = RcBlock::new(move || {
        if DECIDED.load(Relaxed) {
            return; // a logout came first, and the loop runs once more before the app ends
        }
        let may_quit = question.take().is_some_and(|question| question());
        ASKING.store(false, Relaxed);
        if may_quit && let Some(main) = MainThreadMarker::new() {
            DECIDED.store(true, Relaxed);
            NSApplication::sharedApplication(main).terminate(None);
        }
    });
    // SAFETY: the block stays on the main thread, whose loop runs it.
    unsafe { NSRunLoop::currentRunLoop().performBlock(&ask) };
}

fn is_logout() -> bool {
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent();
    event.is_some_and(|event| event.attributeDescriptorForKeyword(REASON).is_some())
}

extern "C-unwind" fn opened(_: &AnyObject, _: Sel, _: &AnyObject, _: Bool) -> Bool {
    if let Some(tell) = TELL.get() {
        tell();
    }
    Bool::YES // then macOS brings back a minimized window
}
