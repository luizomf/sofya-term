//! What macOS asks and tells an app, and winit keeps to itself. Most of it goes to the app's
//! delegate: winit's doesn't answer these, and winit takes no other, so this adds the answers to
//! the one it has.
#![cfg(target_os = "macos")]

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
use objc2_foundation::{NSAppleEventManager, NSNotification, NSRunLoop};

pub use question::{ask, offer};
pub use recorded::{is_heard, is_screen_watched};

/// In the event that ends the user's session: why it does. One from the Dock doesn't say.
const REASON: u32 = u32::from_be_bytes(*b"why?");

/// A question to ask before the app quits. The answer is whether it may.
pub type Question = Box<dyn FnOnce() -> bool>;

static ASK: OnceLock<fn() -> Option<Question>> = OnceLock::new();
/// A question of these is open, or about to be.
static ASKING: AtomicBool = AtomicBool::new(false);
/// The app is about to end, and there's nothing left to ask.
static DECIDED: AtomicBool = AtomicBool::new(false);
static TELL: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Sets the handler that decides whether to quit: `ask` hears when somebody quits the app, by Command Q, the
/// menu or the Dock. It gives the question that there is to ask first, if there's one.
///
/// A logout or a shutdown doesn't wait for anyone, and never asks.
///
/// False when that can't be arranged: the event loop has to be there already, and it works only
/// once.
#[must_use]
pub fn ask_first(ask: fn() -> Option<Question>) -> bool {
    let answer: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> Answer = answer;
    // SAFETY: a function's address. The one who calls it gives it the type back, as the text below says.
    let answer: Imp = unsafe { mem::transmute(answer) };
    // It returns an NSUInteger (Q), and takes an object (@), the selector (:) and another object (@).
    ASK.set(ask).is_ok() && add(sel!(applicationShouldTerminate:), answer, c"Q@:@")
}

/// Sets the handler for when the app is opened again: `tell` hears of each click on the app in the Dock, and
/// of whoever opens it while it runs. False when that can't be arranged, as above.
#[must_use]
pub fn when_opened_again(tell: impl Fn() + Send + Sync + 'static) -> bool {
    let opened: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, Bool) -> Bool = opened;
    // SAFETY: as above.
    let opened: Imp = unsafe { mem::transmute(opened) };
    // As above, and it takes and returns a BOOL (B).
    let types = c"B@:@B";
    TELL.set(Box::new(tell)).is_ok() && add(sel!(applicationShouldHandleReopen:hasVisibleWindows:), opened, types)
}

/// Sets a handler for when this Mac wakes: `tell` hears of it each time.
pub fn when_it_wakes(tell: impl Fn() + 'static) {
    let tell = RcBlock::new(move |_: NonNull<NSNotification>| tell());
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: a name that macOS gives.
    let woke = unsafe { NSWorkspaceDidWakeNotification };
    // SAFETY: with no queue the block runs where the notice is posted, which for this one is the main thread.
    let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(woke), None, None, &tell) };
    mem::forget(observer); // for as long as the app runs
}

/// How long nobody has touched this Mac, by its keyboard, its mouse or anything else.
#[must_use]
pub fn untouched() -> Duration {
    const ANY: CGEventType = CGEventType(u32::MAX);
    let seconds = CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::CombinedSessionState, ANY);
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

/// Sets the handler of shortcuts for when no window has the keyboard: `take` gets the letters that come with
/// Command.
///
/// It hears whether Shift is down too, and says whether the letter was for it.
pub fn watch_keys(take: impl Fn(&str, bool) -> bool + 'static) {
    let watch = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: macOS lends it for the time of the call.
        let key = unsafe { event.as_ref() };
        let nobody =
            MainThreadMarker::new().is_some_and(|main| NSApplication::sharedApplication(main).keyWindow().is_none());
        let taken = nobody
            && with_command(key.modifierFlags()).is_some_and(|shift| {
                key.charactersIgnoringModifiers().is_some_and(|letter| take(&letter.to_string().to_lowercase(), shift))
            });
        if taken { ptr::null_mut() } else { event.as_ptr() }
    });
    // SAFETY: the block returns the event that it was given, or null.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &watch) };
    mem::forget(monitor); // for as long as the app runs
}

/// Whether Shift is down, when Command is and no other.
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

/// Gives the delegate a method that it doesn't have. `types` is what it returns and takes.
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
            // Whoever asked waits further down for an answer, and winit would panic: it hears of the end
            // while it's still busy with what brought the question.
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

/// Until this one has its answer macOS takes no other quit, not even that of a logout, so it's no now, and
/// the app quits by itself if that's what the user wants.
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
    // SAFETY: the block stays on this thread, which is the main one, whose loop runs it.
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
    Bool::YES // and macOS brings back a window that was minimized
}
