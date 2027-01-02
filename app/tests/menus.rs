//! What the menus do while the app has no window: only what needs none. With one, see window/tests/tabs/menus.rs.
#![cfg(target_os = "macos")]

use std::{cell::RefCell, rc::Rc};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags as Flags, NSEventType, NSMenu};
use objc2_foundation::{NSPoint, NSString};
use sofya_app::{HELP, Keys, Line, Needs, WINDOW, show_menus};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::WindowId,
};

struct App;

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let item = |title, key, needs| {
            let keys = Keys::Command { key, shift: false, option: false, control: false };
            Line::Item { title, keys, needs }
        };
        let heard = Rc::new(RefCell::new(vec![]));
        let hear = Rc::clone(&heard);
        let first = vec![Line::Gap, item("Settings", ',', Needs::Nothing)];
        let file =
            vec![item("New", 'n', Needs::Nothing), item("Close", 'w', Needs::Any), item("Clear", 'k', Needs::Window)];
        let after = Line::Item { title: "Next", keys: Keys::Told("⌃B n".into()), needs: Needs::Window };
        let menus = vec![("File", file), (WINDOW, vec![Line::Menu(("More", vec![after]))]), (HELP, vec![])];
        assert!(show_menus(first, menus, move |place, in_window| hear.borrow_mut().push((place, in_window))));

        let main = MainThreadMarker::new().expect("the main thread");
        let app = NSApplication::sharedApplication(main);
        let bar = app.mainMenu().expect("the menus");
        assert_eq!(titles(&bar)[1..], ["File", WINDOW, HELP]);
        let own = bar.itemAtIndex(0).and_then(|own| own.submenu()).expect("the menu of the app");
        let lines = titles(&own);
        assert!(lines[0].starts_with("About") && lines[2] == "Settings", "{lines:?}");
        assert!(lines.last().is_some_and(|last| last.starts_with("Quit")), "{lines:?}");

        let above_tab = sofya_app::key_above_tab();
        assert!(above_tab.as_ref().is_none_or(|key| key.chars().count() == 1), "{above_tab:?}");

        for letter in ["n", "w", "k", ",", "x"] {
            bar.performKeyEquivalent(&press(letter, false));
            bar.performKeyEquivalent(&press(letter, true));
        }
        assert_eq!(
            *heard.borrow(),
            [(1, false), (0, false)],
            "the others take a window, and a key that is held does it once"
        );
        events.exit();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

fn titles(menu: &NSMenu) -> Vec<String> {
    let items = (0..menu.numberOfItems()).filter_map(|place| menu.itemAtIndex(place));
    items
        .map(|item| item.submenu().map_or_else(|| item.title(), |menu| menu.title()))
        .map(|title| title.to_string())
        .collect()
}

fn press(letter: &str, repeats: bool) -> objc2::rc::Retained<NSEvent> {
    let letter = NSString::from_str(letter);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, Flags::Command, 0.0, 0, None, &letter, &letter, repeats, 0,
    );
    event.expect("a key")
}

fn main() {
    let mut events = EventLoop::builder();
    events.with_activation_policy(ActivationPolicy::Prohibited).with_activate_ignoring_other_apps(false);
    events.build().expect("an event loop").run_app(&mut App).expect("it runs");
}
