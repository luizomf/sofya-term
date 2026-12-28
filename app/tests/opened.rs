//! What a click in the Dock, or `open`, sends to an app that runs, and the keys that come when it
//! has no window: macOS has to find who hears them. And that this Mac woke.
#![cfg(target_os = "macos")]

use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags as Flags, NSEventType, NSWorkspace, NSWorkspaceDidWakeNotification,
};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventSendOptions, NSPoint, NSString};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::WindowId,
};

struct App {
    proxy: EventLoopProxy<String>,
    end: Instant,
    heard: Vec<String>,
}

impl ApplicationHandler<String> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let proxy = self.proxy.clone();
        assert!(sofya_app::when_opened_again(move || proxy.send_event("opened".into()).expect("the loop runs")));
        assert!(!sofya_app::when_opened_again(|| ()), "once is enough");
        let [class, open_again] = [*b"aevt", *b"rapp"].map(u32::from_be_bytes);
        let event = NSAppleEventDescriptor::appleEventWithEventClass_eventID_targetDescriptor_returnID_transactionID(
            class,
            open_again,
            Some(&NSAppleEventDescriptor::currentProcessDescriptor()),
            -1, // any
            0,
        );
        event.sendEventWithOptions_timeout_error(NSAppleEventSendOptions::NoReply, 5.0).expect("it was sent");
        let proxy = self.proxy.clone();
        sofya_app::when_it_wakes(move || proxy.send_event("woke".into()).expect("the loop runs"));
        // SAFETY: a name that macOS gives.
        let woke = unsafe { NSWorkspaceDidWakeNotification };
        // SAFETY: as macOS posts it, with nothing else to say.
        unsafe { NSWorkspace::sharedWorkspace().notificationCenter().postNotificationName_object(woke, None) };
        let proxy = self.proxy.clone();
        sofya_app::watch_keys(move |letter, shift| proxy.send_event(format!("{letter} {shift}")).is_ok());
        press("n", Flags::Command);
        press("c", Flags::Command | Flags::Control);
        press("x", Flags::empty());
        press("T", Flags::Command | Flags::Shift);
        events.set_control_flow(ControlFlow::WaitUntil(self.end));
    }

    fn user_event(&mut self, events: &ActiveEventLoop, told: String) {
        self.heard.push(told);
        if self.heard.len() == 4 {
            events.exit();
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if Instant::now() >= self.end {
            events.exit();
        }
    }
}

fn main() {
    let events = EventLoop::with_user_event()
        .with_activation_policy(ActivationPolicy::Prohibited)
        .with_activate_ignoring_other_apps(false)
        .build()
        .expect("an event loop");
    let end = Instant::now() + Duration::from_secs(10);
    let mut app = App { proxy: events.create_proxy(), end, heard: vec![] };
    events.run_app(&mut app).expect("it runs");
    app.heard.sort_unstable();
    assert_eq!(app.heard, ["n false", "opened", "t true", "woke"]);
}

fn press(letter: &str, flags: Flags) {
    let letter = NSString::from_str(letter);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, flags, 0.0, 0, None, &letter, &letter, false, 0,
    );
    let main = MainThreadMarker::new().expect("the main thread");
    NSApplication::sharedApplication(main).postEvent_atStart(&event.expect("a key"), false);
}
