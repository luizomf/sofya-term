//! What a window of winit reports when the system gives it text, when keys do, and when something is dropped on it.
#![cfg(target_os = "macos")]

use std::{
    cell::RefCell,
    env, fs, mem,
    rc::Rc,
    time::{Duration, Instant},
};

use objc2::{AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSEvent, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardItem,
    NSPasteboardTypeFileURL, NSPasteboardTypeString, NSView,
};
use objc2_foundation::{NSArray, NSNotFound, NSObject, NSPoint, NSRange, NSString, NSURL, ns_string};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, Ime, KeyEvent, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::{Window, WindowId},
};

/// Emoji with several code points: a skin tone or gender, a joiner, or the two letters of a flag.
const PICKED: [&str; 9] =
    ["🔪", "👬", "👭", "👫", "🙆\u{200d}♀️", "🦹\u{200d}♀️", "👨\u{200d}👩\u{200d}👧\u{200d}👦", "👩🏽\u{200d}💻", "🇧🇷"];

#[derive(Default)]
struct App {
    window: Option<Window>,
    /// The reported text, with the keys in brackets.
    heard: String,
    /// The scale of the window has changed, and its new size should come next.
    rescaled: bool,
    dropped: Rc<RefCell<Vec<String>>>,
    end: Option<Instant>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let window = events.create_window(Window::default_attributes().with_visible(false)).expect("a window");
        window.set_ime_allowed(true);
        let view = view();
        assert!(sofya_insert::take_text(&view), "winit's view is as it was");
        assert!(sofya_insert::take_text(&view), "and once is enough for all of them");
        for text in PICKED {
            insert(&view, text);
        }
        press(&view, ns_string!("a"), 0);
        insert(&view, "🔪");
        press(&view, ns_string!("b"), 11);
        press(&view, ns_string!("\r"), 36);
        let dropped = Rc::clone(&self.dropped);
        assert!(sofya_insert::take_drops(&view, move |pieces, _| dropped
            .borrow_mut()
            .push(sofya_insert::typed(&pieces))));
        drop_all(&view);
        self.window = Some(window);
        self.end = Some(Instant::now() + Duration::from_millis(300));
        events.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(300)));
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let rescaled = matches!(event, WindowEvent::ScaleFactorChanged { .. });
        if mem::replace(&mut self.rescaled, rescaled) {
            assert!(matches!(event, WindowEvent::Resized(_)), "the terminal waits for it to fit again: {event:?}");
        }
        match event {
            WindowEvent::Ime(Ime::Commit(text)) => self.heard += &text,
            WindowEvent::KeyboardInput {
                event: KeyEvent { state: ElementState::Pressed, text: Some(text), .. },
                ..
            } => self.heard.extend(["[", &text.escape_debug().to_string(), "]"]),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.end.is_some_and(|end| Instant::now() >= end) {
            events.exit();
        }
    }
}

fn view() -> Retained<NSView> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().expect("the main thread"));
    app.windows().firstObject().and_then(|window| window.contentView()).expect("winit's view")
}

/// As the system does with an emoji from its list.
fn insert(view: &NSView, text: &str) {
    let nowhere = NSRange::new(NSNotFound.cast_unsigned(), 0);
    // SAFETY: a method of any view that takes text.
    let () = unsafe { msg_send![view, insertText: &*NSString::from_str(text), replacementRange: nowhere] };
}

define_class!(
    /// The part of a drag that is asked about.
    #[unsafe(super(NSObject))]
    #[ivars = Retained<NSPasteboard>]
    struct Drag;

    impl Drag {
        #[unsafe(method_id(draggingPasteboard))]
        fn pasteboard(&self) -> Retained<NSPasteboard> {
            self.ivars().clone()
        }

        /// From the left and from the bottom, as in any window.
        #[unsafe(method(draggingLocation))]
        fn place(&self) -> NSPoint {
            NSPoint::new(30.0, 0.0)
        }
    }
);

/// Drops files, text, both at once, and something that is neither.
fn drop_all(view: &NSView) {
    // SAFETY: constants of the system.
    let (file, text) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypeString) };
    let named = |path: &str| NSURL::fileURLWithPath(&NSString::from_str(path)).absoluteString().expect("an address");
    // The Finder gives the number of a file, which has to exist.
    let real = env::temp_dir().canonicalize().expect("a folder").join(format!("sofya drop {}", std::process::id()));
    fs::write(&real, "").expect("a file");
    let number = NSURL::fileURLWithPath(&NSString::from_str(real.to_str().expect("a plain path")));
    let number = number.fileReferenceURL().and_then(|number| number.absoluteString()).expect("a file has a number");
    assert!(number.to_string().contains("/.file/id="), "{number}");
    let picture = ns_string!("public.png");
    drop(view, &[(file, &named("/a b/ate\u{301}.png")), (file, &named("/c"))], true);
    drop(view, &[(file, &number)], true);
    drop(view, &[(text, ns_string!("https://example.org/?a=1&b=2"))], true);
    drop(view, &[(picture, ns_string!("not text"))], false);
    fs::remove_file(real).expect("it was there");
}

fn drop(view: &NSView, items: &[(&NSString, &NSString)], taken: bool) {
    // Not `pasteboardWithUniqueName`, whose name comes from the time: another process may ask for it at the same
    // instant.
    let board = NSPasteboard::pasteboardWithName(&NSString::from_str(&format!("sofya-typing-{}", std::process::id())));
    board.clearContents();
    let items: Vec<_> = items
        .iter()
        .map(|(kind, value)| {
            let item = NSPasteboardItem::new();
            assert!(item.setString_forType(value, kind));
            ProtocolObject::from_retained(item)
        })
        .collect();
    assert!(board.writeObjects(&NSArray::from_retained_slice(&items)));
    let drag = Drag::alloc().set_ivars(board);
    // SAFETY: the initializer of NSObject.
    let drag: Retained<Drag> = unsafe { msg_send![super(drag), init] };
    // SAFETY: a method of a view that takes drops, with a drag.
    let how: NSDragOperation = unsafe { msg_send![view, draggingEntered: &*drag] };
    assert_eq!(how, NSDragOperation::Copy);
    // SAFETY: the same.
    let took: bool = unsafe { msg_send![view, performDragOperation: &*drag] };
    // Otherwise macOS keeps it, and goes through all of them each time any app ends. SAFETY: it takes nothing, and
    // returns nothing.
    let () = unsafe { msg_send![drag.ivars(), releaseGlobally] };
    assert_eq!(took, taken);
}

fn press(view: &NSView, text: &NSString, code: u16) {
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, NSEventModifierFlags::empty(), 0.0, 0, None, text, text, false, code,
    );
    view.keyDown(&event.expect("an event"));
}

fn main() {
    let mut events = EventLoop::builder();
    events.with_activation_policy(ActivationPolicy::Prohibited);
    let mut app = App::default();
    events.build().expect("the main thread").run_app(&mut app).expect("an app");
    assert!(!app.rescaled, "a new scale, and no size after it");
    assert_eq!(app.heard, PICKED.concat() + "[a]🔪[b][\\r]", "each once, and in order");
    let [files, real, address] = &app.dropped.borrow()[..] else { panic!("{:?}", app.dropped) };
    assert_eq!(files, "/a\\ b/ate\u{301}.png /c");
    assert!(real.ends_with(&format!("/sofya\\ drop\\ {}", std::process::id())), "{real}");
    assert_eq!(address, "https://example.org/?a=1&b=2");
}
