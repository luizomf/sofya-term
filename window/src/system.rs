//! What a Mac has for the app and its windows, and all that they know of it. `linux/system.rs` has the same names.

use std::{
    ffi::OsString,
    process::{Command, ExitStatus},
    sync::Arc,
};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSColor, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility, NSWorkspace,
};
use objc2_foundation::{NSRect, NSUserDefaults, ns_string};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::macos::{ActiveEventLoopExtMacOS, OptionAsAlt, WindowAttributesExtMacOS},
    window::{Window, WindowAttributes},
};

pub use sofya_app::{Question, ask_first, is_asking, untouched, watch_keys, when_it_wakes, when_opened_again};
pub use sofya_canvas::{Canvas, FORMAT, Fate};
pub use sofya_insert::{Piece, copied, copied_picture, copy, typed};
pub use sofya_notify::{notify, when_clicked};

use crate::{Outcome, open::Target, painter::Gpu, reserve, settings, tab::AppEvent};

/// What to call this machine.
pub const MACHINE: &str = "this Mac";
/// Whether a window opens with its title bar.
pub const BAR: bool = false;

pub fn event_loop() -> Outcome<EventLoop<AppEvent>> {
    Ok(EventLoop::with_user_event().build()?)
}

/// Before the first window.
pub fn begin(events: &ActiveEventLoop) {
    // Or a Mac set to prefer tabs makes one of each new window.
    events.set_allows_automatic_window_tabbing(false);
}

/// For a window that opens with no bar.
pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    attributes
        .with_fullsize_content_view(true)
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_titlebar_buttons_hidden(true)
        // A click on a window that's behind only brings it forward.
        .with_option_as_alt(OptionAsAlt::OnlyLeft)
        .with_accepts_first_mouse(false)
}

/// `take_drop` gets what is dragged into the window.
pub fn dress_new(window: &Window, take_drop: impl Fn(Vec<Piece>) + Send + 'static) {
    let Some(native) = native(window) else { return };
    native.setBackgroundColor(Some(&background()));
    // Or the system goes on dragging it by where the bar would be: the first rows of text.
    native.setMovable(false);
    if let Some(view) = native.contentView() {
        if !sofya_insert::take_text(&view) {
            eprintln!("an emoji picked from the system's list won't be typed");
        }
        if !sofya_insert::take_drops(&view, take_drop) {
            eprintln!("what is dragged into the window won't be typed");
        }
    }
}

/// Brings it to the front, and the app with it.
pub fn raise(window: &Window) {
    window.focus_window();
}

/// A Mac brings the app that runs to the front by itself.
pub const fn note_start(_: &mut Vec<(OsString, OsString)>) {}

/// Finds this out, and tells the answer.
pub fn answer<T>(question: impl FnOnce() -> T, tell: impl FnOnce(T)) {
    tell(question());
}

/// The same, where it may take longer than a window can stand still. Nothing does that is asked here.
#[expect(clippy::unnecessary_wraps, reason = "elsewhere the answer may come later")]
pub fn soon<T>(question: impl FnOnce() -> T, _: impl FnOnce(T)) -> Option<T> {
    Some(question())
}

/// Whether a program takes the screen, and whether one listens to a microphone.
pub fn recorded() -> [bool; 2] {
    [sofya_app::is_screen_watched(), sofya_app::is_heard()]
}

/// Whether its user asked for less motion, in the settings of the system.
pub fn is_still() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Whether windows close because the desktop does. A Mac asks the app instead: see `ask_first`.
pub const fn desktop_ends() -> bool {
    false
}

/// Whether what a touchpad scrolls has to go on by itself. A Mac sees to that.
pub const GLIDES: bool = false;

/// Whether the middle button of the mouse pastes what was selected last. No Mac has that.
pub const PASTES_SELECTED: bool = false;

pub const fn selected() -> Option<String> {
    None
}

pub const fn select(_: &str) {}

/// Takes the colors that the settings have by now.
pub fn dress(window: &Window) {
    if let Some(native) = native(window) {
        native.setBackgroundColor(Some(&background()));
    }
}

/// Has the system forget what an input method was composing.
pub fn stop_composing(window: &Window) {
    if let Some(view) = native(window).and_then(|native| native.contentView()) {
        sofya_insert::stop_composing(&view);
    }
}

/// Shows the bar, or hides it. The window stays as large as it was. False if it can't.
pub fn set_bar(window: &Window, shows: bool) -> bool {
    let Some(native) = native(window) else { return false };
    let frame = native.frame();
    let mut style = native.styleMask();
    style.set(NSWindowStyleMask::FullSizeContentView, !shows);
    native.setStyleMask(style);
    native.setMovable(shows);
    native.setFrame_display(frame, true); // the new style kept the size of the contents instead
    native.setTitleVisibility(if shows { NSWindowTitleVisibility::Visible } else { NSWindowTitleVisibility::Hidden });
    for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
        if let Some(button) = native.standardWindowButton(button) {
            button.setHidden(!shows);
        }
    }
    // A new style takes the keyboard from the contents.
    native.makeFirstResponder(native.contentView().as_deref().map(|view| &**view));
    true
}

/// How the mouse holds a window. Its edges are the system's here, with a bar or without.
#[derive(Default)]
pub struct Grip(());

#[expect(clippy::unused_self, reason = "elsewhere it has to remember")]
impl Grip {
    pub const fn touch(&self, _: &Window, _: &WindowEvent, _: bool) -> bool {
        false
    }

    /// Whether what the mouse does now is the second click of two.
    pub fn is_double_click(&self) -> bool {
        let click = MainThreadMarker::new().and_then(|main| NSApplication::sharedApplication(main).currentEvent());
        click.is_some_and(|click| click.clickCount() == 2)
    }
}

/// Does what a double click on a bar does on this Mac.
pub fn double_click_bar(window: &Window) {
    let wish = NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleActionOnDoubleClick"));
    match wish.map(|wish| wish.to_string()).as_deref() {
        Some("None") => {}
        Some("Minimize") => window.set_minimized(true),
        _ => window.set_maximized(!window.is_maximized()),
    }
}

/// Opens the system's list of emoji and symbols, which it does by itself only for an app with an
/// Edit menu.
pub fn pick_emoji() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).orderFrontCharacterPalette(None);
    }
}

/// What finds a GPU.
pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle())
}

/// What to paint on, all over the window.
pub fn canvas(window: &Arc<Window>, gpu: &Gpu) -> Option<Canvas> {
    Canvas::new(&*native(window)?.contentView()?, &gpu.device)
}

/// Where a window is, and its size.
pub fn area(window: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    Some((window.outer_position().ok()?, window.outer_size()))
}

/// The same of what its screen has for windows, without the menu bar and the Dock.
pub fn room(window: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    let (native, scale) = (native(window)?, window.scale_factor());
    let room = native.screen()?.visibleFrame();
    let [right, down] = from_top_left(native.frame(), room);
    let at = window.outer_position().ok()?.to_logical::<f64>(scale);
    let corner = LogicalPosition::new(at.x + right, at.y + down).to_physical(scale);
    Some((corner, LogicalSize::new(room.size.width, room.size.height).to_physical(scale)))
}

/// How far to the right and below the top left of `one` that of the `other` is. macOS counts from the bottom, and winit from the top.
fn from_top_left(one: NSRect, other: NSRect) -> [f64; 2] {
    let top = |area: NSRect| area.origin.y + area.size.height;
    [other.origin.x - one.origin.x, top(one) - top(other)]
}

/// What was kept by these names between one window and the next. What nobody wrote down is zero.
pub fn kept(names: [&str; 2]) -> [f32; 2] {
    let defaults = NSUserDefaults::standardUserDefaults();
    names.map(|name| defaults.floatForKey(&objc2_foundation::NSString::from_str(name)))
}

pub fn keep(numbers: [(&str, f32); 2]) {
    let defaults = NSUserDefaults::standardUserDefaults();
    for (name, number) in numbers {
        defaults.setFloat_forKey(number, &objc2_foundation::NSString::from_str(name));
    }
}

/// Opens this with the program the Mac has for it, and waits for that. A file is only shown in its folder: opening one
/// may run it.
pub fn open(target: Target) -> std::io::Result<ExitStatus> {
    sofya_kernel::start(Command::new("/usr/bin/open").args(arguments(target)))?.wait()
}

fn arguments(target: Target) -> Vec<OsString> {
    match target {
        Target::Address(address) => vec![address.into()],
        Target::File(file) => vec!["-R".into(), file],
    }
}

/// Says what went wrong to who opened the app from the Dock or the Finder: nobody reads what is printed there.
pub fn show_error(error: &str) {
    if std::env::current_exe().is_ok_and(|path| path.components().any(|part| part.as_os_str() == "Contents")) {
        let script = "on run argv\ndisplay alert \"Sofya\" message (item 1 of argv)\nend run";
        let _ = reserve::with(|| sofya_kernel::start(Command::new("/usr/bin/osascript").args(["-e", script, error])));
    }
}

/// Asks, and waits for one of these answers. Enter is the first, and Escape none of them.
pub fn ask(question: &str, details: &str, answers: &[&str]) -> Option<usize> {
    reserve::with(|| sofya_app::ask(question, details, answers))
}

/// Asks, and whether the answer is yes. The app stops for it here. Where it can't, that's a no for now, and `later` is
/// called if it's a yes.
pub fn confirm(question: &str, details: &str, yes: &str, later: impl FnOnce() + Send + 'static) -> bool {
    drop(later);
    ask(question, details, &[yes]).is_some()
}

/// Asks something that comes by itself, maybe in the middle of what its user types, so Enter is a no. `tell` gets whether it's a yes.
pub fn offer(question: &str, details: &str, yes: &str, tell: impl FnOnce(bool) + Send + 'static) {
    tell(reserve::with(|| sofya_app::offer(question, details, yes)));
}

/// The window's own, which shows through the bar.
fn background() -> Retained<NSColor> {
    let [red, green, blue] = settings::now().theme.colors.background.map(|level| f64::from(level) / 255.0);
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0)
}

/// The window as the system knows it.
fn native(window: &Window) -> Option<Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(MainThreadMarker::new()?).windows();
    // winit names a window by where it is in memory.
    windows.iter().find(|native| Retained::as_ptr(native).addr() as u64 == u64::from(window.id()))
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSPoint, NSSize};

    use super::*;

    #[test]
    fn the_room_for_windows_is_told_from_the_top() {
        let area = |x, y, width, height| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        // Of a screen of 1000 by 800, a menu bar of 30 and a Dock of 70: 130 above the window begins what's under the bar.
        assert_eq!(from_top_left(area(20.0, 140.0, 500.0, 500.0), area(0.0, 70.0, 1000.0, 700.0)), [-20.0, -130.0]);
    }

    #[test]
    fn a_file_is_shown_and_not_opened() {
        assert_eq!(arguments(Target::File("/-a/x".into())), ["-R", "/-a/x"]);
        assert_eq!(arguments(Target::Address("https://a.b".into())), ["https://a.b"]);
    }
}
