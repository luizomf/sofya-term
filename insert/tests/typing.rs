//! What a window of winit reports when the system gives it text, and when keys do.
#![cfg(target_os = "macos")]

use std::time::{Duration, Instant};

use objc2::{MainThreadMarker, msg_send, rc::Retained};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSView};
use objc2_foundation::{NSNotFound, NSPoint, NSRange, NSString, ns_string};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, Ime, KeyEvent, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::{Window, WindowId},
};

/// Each has a person's marks, a joiner, or a pair of letters that make a flag.
const PICKED: [&str; 9] =
    ["🔪", "👬", "👭", "👫", "🙆\u{200d}♀️", "🦹\u{200d}♀️", "👨\u{200d}👩\u{200d}👧\u{200d}👦", "👩🏽\u{200d}💻", "🇧🇷"];

#[derive(Default)]
struct App {
    window: Option<Window>,
    /// The text that was reported, and the keys, in brackets.
    heard: String,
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
        self.window = Some(window);
        self.end = Some(Instant::now() + Duration::from_millis(300));
        events.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(300)));
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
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

/// As the system does with what was picked from its list.
fn insert(view: &NSView, text: &str) {
    let nowhere = NSRange::new(NSNotFound.cast_unsigned(), 0);
    // SAFETY: a method of any view that takes text.
    let () = unsafe { msg_send![view, insertText: &*NSString::from_str(text), replacementRange: nowhere] };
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
    assert_eq!(app.heard, PICKED.concat() + "[a]🔪[b][\\r]", "each once, and in order");
}
