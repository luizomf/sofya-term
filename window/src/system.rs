//! Everything about the app and its windows that is specific to a Mac. `linux/system.rs` has the same names.

use std::{
    ffi::OsString,
    path::Path,
    process::{Command, ExitStatus},
    sync::Arc,
    time::Instant,
};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSColor, NSEvent, NSEventType, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility,
    NSWorkspace,
};
use objc2_foundation::{NSProcessInfo, NSRect, NSUserDefaults, ns_string};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::macos::{ActiveEventLoopExtMacOS, OptionAsAlt, WindowAttributesExtMacOS},
    window::{Window, WindowAttributes},
};

pub use sofya_app::{
    Question, ask_first, close_aside, is_asking, show_count, untouched, watch_keys, when_it_wakes, when_opened_again,
};
use sofya_canvas::Turning;
pub use sofya_canvas::{Canvas, FORMAT, Fate};
pub use sofya_insert::{Piece, copied, copied_picture, copy, typed};
pub use sofya_notify::{notify, when_clicked};

use crate::{
    Outcome,
    keys::Shortcut,
    kit,
    menu::{Choice, menus},
    open::Target,
    painter::{Gpu, Mark, Part},
    reserve, settings, signs,
    tab::AppEvent,
};

pub const MACHINE: &str = "this Mac";
/// Whether a window has its title bar where what's written down of it says nothing else.
pub const BAR: bool = false;
/// The same for the first window of somebody who never had one: with the bar it has its lights, its name and
/// something to click, and without it's a black rectangle that they look for on the screen.
pub const FIRST_BAR: bool = true;

pub fn event_loop() -> Outcome<EventLoop<AppEvent>> {
    // The menu of the app has this name in it, and it would be that of the program: "Quit sofya".
    NSProcessInfo::processInfo().setProcessName(ns_string!("Sofya"));
    sofya_app::keep_one_full_screen();
    Ok(EventLoop::with_user_event().build()?)
}

/// Called before the first window opens.
pub fn begin(events: &ActiveEventLoop) {
    // Otherwise a Mac that is set to prefer tabs would make one of each new window.
    events.set_allows_automatic_window_tabbing(false);
}

/// Shows the menus. `tell` gets what was chosen, and whether a window of the app was in front.
pub fn show_menus(tell: impl Fn(Choice, bool) + 'static) {
    let (first, menus, choices) = menus();
    let chosen = move |place: usize, in_window| choices.get(place).into_iter().for_each(|one| tell(*one, in_window));
    if !sofya_app::show_menus(first, menus, chosen) {
        eprintln!("the menus have only what every app has");
    }
}

/// For a window without a title bar.
pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    attributes
        .with_fullsize_content_view(true)
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_titlebar_buttons_hidden(true)
        // A click on a window in the background only brings it to the front.
        .with_option_as_alt(OptionAsAlt::OnlyLeft)
        .with_accepts_first_mouse(false)
}

/// `click` hears each click on a button of the title bar, as the key that does the same.
pub fn dress_new(
    window: &Window,
    take_drop: impl Fn(Vec<Piece>, [f64; 2]) + Send + 'static,
    click: impl Fn(Shortcut) + 'static,
) {
    let Some(native) = native(window) else { return };
    native.setBackgroundColor(Some(&background()));
    let tell = move |which: usize| kit::DOES.get(which).copied().map_or((), &click);
    if sofya_app::add_buttons(&native, kit::DOES.len(), tell) {
        show_pin(window, false);
    } else {
        eprintln!("the title bar will have no buttons");
    }
    // Otherwise the system would still drag the window by where the bar was, which is now the first rows of text.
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

/// Brings the window to the front, and the app with it.
pub fn raise(window: &Window) {
    window.focus_window();
}

/// Only needed on Linux: a Mac brings the app to the front by itself.
pub const fn note_start(_: &mut Vec<(OsString, OsString)>) {}

pub fn answer<T>(question: impl FnOnce() -> T, tell: impl FnOnce(T)) {
    tell(question());
}

/// Returns the answer, or None if it comes later. On a Mac nothing takes that long.
#[expect(clippy::unnecessary_wraps, reason = "elsewhere the answer may come later")]
pub fn soon<T>(question: impl FnOnce() -> T, _: impl FnOnce(T)) -> Option<T> {
    Some(question())
}

/// Whether a program captures the screen, and whether one listens to a microphone.
pub fn recorded() -> [bool; 2] {
    [sofya_app::is_screen_watched(), sofya_app::is_heard()]
}

/// Whether the user asked for less motion, in the settings of the system.
pub fn is_still() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Whether windows close because the desktop ends the session. A Mac asks the app instead: see `ask_first`.
pub const fn desktop_ends() -> bool {
    false
}

/// Whether scrolling has to go on by itself after a touchpad. A Mac does that already.
pub const GLIDES: bool = false;

/// Whether the middle button pastes the last selection in any program, which no Mac has.
pub const PASTES_SELECTED: bool = false;

pub const fn selected() -> Option<String> {
    None
}

pub const fn select(_: &str) {}

pub fn dress(window: &Window) {
    if let Some(native) = native(window) {
        native.setBackgroundColor(Some(&background()));
    }
}

pub fn stop_composing(window: &Window) {
    if let Some(view) = native(window).and_then(|native| native.contentView()) {
        sofya_insert::stop_composing(&view);
    }
}

/// Shows or hides the title bar, and keeps the size of the window. False if it can't.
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
    sofya_app::show_buttons(&native, shows);
    // A new style takes the keyboard from the contents.
    native.makeFirstResponder(native.contentView().as_deref().map(|view| &**view));
    true
}

/// Draws the buttons of the title bar, the one of the panel for one that is beside the terminal, or for none there.
/// They are in the bar, and hide with it.
pub fn show_pin(window: &Window, is_open: bool) {
    let Some(native) = native(window) else { return };
    for (which, does) in kit::DOES.into_iter().enumerate() {
        let (lines, says) = (kit::lines(does, is_open), kit::says(does, is_open));
        let face = sofya_app::Face { lines: &lines, side: kit::SIDE, thick: kit::THICK, says: &says };
        sofya_app::draw_button(&native, which, &face);
    }
}

/// How the mouse moves and resizes a window. On a Mac the system handles its edges, with a bar or without.
#[derive(Default)]
pub struct Grip(());

#[expect(clippy::unused_self, reason = "elsewhere it has to remember")]
impl Grip {
    pub const fn touch(&self, _: &Window, _: &WindowEvent, _: bool) -> bool {
        false
    }

    pub fn is_double_click(&self) -> bool {
        let click = MainThreadMarker::new().and_then(|main| NSApplication::sharedApplication(main).currentEvent());
        // By now the system may be at another event, and one that isn't of the mouse ends the app that asks it this.
        let is_click =
            |event: &NSEvent| [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp].contains(&event.r#type());
        click.is_some_and(|click| is_click(&click) && click.clickCount() == 2)
    }
}

/// Does what a double click on a title bar does on this Mac.
pub fn double_click_bar(window: &Window) {
    let wish = NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleActionOnDoubleClick"));
    match wish.map(|wish| wish.to_string()).as_deref() {
        Some("None") => {}
        Some("Minimize") => window.set_minimized(true),
        _ => window.set_maximized(!window.is_maximized()),
    }
}

/// Opens the system's list of emoji and symbols. The system only does this by itself for an app with an Edit menu.
pub fn pick_emoji() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).orderFrontCharacterPalette(None);
    }
}

/// What finds a GPU.
pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle())
}

pub fn canvas(window: &Arc<Window>, gpu: &Gpu) -> Option<Canvas> {
    Canvas::new(&*native(window)?.contentView()?, &gpu.device)
}

/// Whether the system turns what turns. Then it isn't painted.
pub const TURNS: bool = true;

/// Has these turn over what was just painted, and gives when to paint them again.
pub fn turn(canvas: &mut Canvas, marks: &[Mark]) -> Option<Instant> {
    canvas.turn(marks.iter().filter_map(turning).collect());
    None
}

fn turning(Mark { at, size, color, image }: &Mark) -> Option<Turning> {
    let Part { image, from } = image.as_ref()?;
    let [side, left, top, wide] = [size[0], from[0], from[1], image.size[0]].map(usize::from);
    let rows = image.pixels.chunks(wide).skip(top).take(side);
    let ink = rows.flat_map(|row| &row[left..][..side]).copied().collect();
    Some(Turning { at: *at, side: size[0], color: *color, ink, takes: signs::TURN })
}

pub fn area(window: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    Some((window.outer_position().ok()?, window.outer_size()))
}

/// The free area of its screen, without the menu bar and the Dock.
pub fn room(window: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    let (native, scale) = (native(window)?, window.scale_factor());
    let room = native.screen()?.visibleFrame();
    let [right, down] = from_top_left(native.frame(), room);
    let at = window.outer_position().ok()?.to_logical::<f64>(scale);
    let corner = LogicalPosition::new(at.x + right, at.y + down).to_physical(scale);
    Some((corner, LogicalSize::new(room.size.width, room.size.height).to_physical(scale)))
}

/// How far the top left of `other` is to the right of that of `one`, and below it. macOS counts from the bottom, and
/// winit from the top.
fn from_top_left(one: NSRect, other: NSRect) -> [f64; 2] {
    let top = |area: NSRect| area.origin.y + area.size.height;
    [other.origin.x - one.origin.x, top(one) - top(other)]
}

/// Saved numbers with these names. One that was never saved is 0.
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

/// Opens this with the default program for it, and waits for that. A file is only shown in its folder, since opening it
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

/// Opens a file with text in the editor that the user chose for those.
pub fn edit(file: &Path) -> std::io::Result<ExitStatus> {
    sofya_kernel::start(Command::new("/usr/bin/open").arg("-t").arg(file))?.wait()
}

/// Shows an error to somebody who opened the app from the Dock or the Finder, where nobody can read what is printed.
pub fn show_error(error: &str) {
    if std::env::current_exe().is_ok_and(|path| path.components().any(|part| part.as_os_str() == "Contents")) {
        let script = "on run argv\ndisplay alert \"Sofya\" message (item 1 of argv)\nend run";
        let _ = reserve::with(|| sofya_kernel::start(Command::new("/usr/bin/osascript").args(["-e", script, error])));
    }
}

/// Asks, and waits. Returns the index of the answer. Enter is the first one, and Escape gives None.
pub fn ask(question: &str, details: &str, answers: &[&str]) -> Option<usize> {
    reserve::with(|| sofya_app::ask(question, details, answers))
}

/// Asks a question with yes or no. The app stops here until it's answered. On a system where it can't stop, this
/// returns false, and `later` is called after a yes.
pub fn confirm(question: &str, details: &str, yes: &str, later: impl FnOnce() + Send + 'static) -> bool {
    drop(later);
    ask(question, details, &[yes]).is_some()
}

/// Asks something that its user isn't expecting, maybe while they type, so Enter is a no. `tell` gets the answer.
pub fn offer(question: &str, details: &str, yes: &str, tell: impl FnOnce(bool) + Send + 'static) {
    tell(reserve::with(|| sofya_app::offer(question, details, yes)));
}

/// The color of the window, which shows through the title bar.
fn background() -> Retained<NSColor> {
    let [red, green, blue] = settings::now().theme.colors.background.map(|level| f64::from(level) / 255.0);
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0)
}

fn native(window: &Window) -> Option<Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(MainThreadMarker::new()?).windows();
    // winit uses the address of a window as its id.
    windows.iter().find(|native| Retained::as_ptr(native).addr() as u64 == u64::from(window.id()))
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSPoint, NSSize};

    use super::*;
    use crate::font::Image;

    #[test]
    fn the_room_for_windows_is_told_from_the_top() {
        let area = |x, y, width, height| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        // On a screen of 1000 by 800, with a menu bar of 30 and a Dock of 70, there are 130 between the menu bar and
        // the top of the window.
        assert_eq!(from_top_left(area(20.0, 140.0, 500.0, 500.0), area(0.0, 70.0, 1000.0, 700.0)), [-20.0, -130.0]);
    }

    #[test]
    fn a_file_is_shown_and_not_opened() {
        assert_eq!(arguments(Target::File("/-a/x".into())), ["-R", "/-a/x"]);
        assert_eq!(arguments(Target::Address("https://a.b".into())), ["https://a.b"]);
    }

    #[test]
    fn what_turns_is_the_picture_that_its_mark_shows() {
        let pixels = (0..24).collect();
        let image = Arc::new(Image { offset: [0, 0], size: [6, 4], colored: false, pixels });
        let mark = Mark { at: [7, 9], size: [2, 2], color: [1, 2, 3], image: Some(Part { image, from: [4, 2] }) };
        let wanted = Turning { at: [7, 9], side: 2, color: [1, 2, 3], ink: vec![16, 17, 22, 23], takes: signs::TURN };
        assert_eq!(turning(&mark), Some(wanted));
    }
}
