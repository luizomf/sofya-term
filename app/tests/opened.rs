//! What a click in the Dock, or `open`, sends to an app that runs: macOS has to find who hears it.
#![cfg(target_os = "macos")]

use std::time::{Duration, Instant};

use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventSendOptions};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::WindowId,
};

struct App {
    proxy: EventLoopProxy<()>,
    end: Instant,
    heard: bool,
}

impl ApplicationHandler<()> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let proxy = self.proxy.clone();
        assert!(sofya_app::when_opened_again(move || proxy.send_event(()).expect("the loop runs")));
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
        events.set_control_flow(ControlFlow::WaitUntil(self.end));
    }

    fn user_event(&mut self, events: &ActiveEventLoop, (): ()) {
        self.heard = true;
        events.exit();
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
    let mut app = App { proxy: events.create_proxy(), end, heard: false };
    events.run_app(&mut app).expect("it runs");
    assert!(app.heard, "nobody was told");
}
