//! What surrounds the terminal: the bar with the title, and the handle that moves a window
//! without one. The terminal has all the rest, and knows nothing of these.

use std::sync::Arc;

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSColor, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility};
use objc2_foundation::{NSUserDefaults, ns_string};
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, WindowEvent},
    platform::macos::WindowAttributesExtMacOS,
    window::{CursorIcon, Theme, Window, WindowAttributes},
};

use crate::{painter::Mark, theme::THEME};

/// How far from the top the mouse makes the handle show, in logical pixels.
const NEAR: f64 = 150.0;
/// The handle, at the middle of the top: the only part that moves the window.
const HANDLE: LogicalSize<f64> = LogicalSize::new(90.0, 14.0);
/// How wide each of its three dots is, how far apart they are, and how far from the top: above
/// the first row, so they never cover a letter.
const DOT: u16 = 3;
const STEP: i16 = 7;
const DROP: i16 = 3;

pub struct Chrome {
    window: Arc<Window>,
    bar: bool,
    /// The handle shows.
    near: bool,
    /// The mouse is on it.
    over: bool,
    /// How many of its buttons went down on the terminal, which has the mouse until they're up.
    lent: u8,
}

impl Chrome {
    /// For a window that opens with no bar.
    pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
        attributes
            .with_fullsize_content_view(true)
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_titlebar_buttons_hidden(true)
            .with_theme(Some(Theme::Dark)) // for a title that can be read on black
    }

    /// `take_drop` gets the text of what is dragged into the window.
    pub fn new(window: Arc<Window>, take_drop: impl Fn(String) + 'static) -> Self {
        // The bar has no color of its own, and the window's shows through.
        if let Some(native) = native(&window) {
            native.setBackgroundColor(Some(&NSColor::blackColor()));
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
        Self { window, bar: false, near: false, over: false, lent: 0 }
    }

    /// Shows the bar, or hides it. The window stays as large as it was, so the terminal changes.
    pub fn toggle_bar(&mut self) {
        // Full screen has no bar, and changing one that nobody sees would be a surprise later.
        let Some(native) = native(&self.window).filter(|_| !self.is_full_screen()) else { return };
        self.bar = !self.bar;
        let frame = native.frame();
        let mut style = native.styleMask();
        style.set(NSWindowStyleMask::FullSizeContentView, !self.bar);
        native.setStyleMask(style);
        native.setMovable(self.bar);
        native.setFrame_display(frame, true); // the new style kept the size of the contents instead
        let title = if self.bar { NSWindowTitleVisibility::Visible } else { NSWindowTitleVisibility::Hidden };
        native.setTitleVisibility(title);
        for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            if let Some(button) = native.standardWindowButton(button) {
                button.setHidden(!self.bar);
            }
        }
        // A new style takes the keyboard from the contents.
        native.makeFirstResponder(native.contentView().as_deref().map(|view| &**view));
        self.approach(None);
    }

    /// Takes what the mouse does to the handle. False when it's for the terminal.
    pub fn takes(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.approach(Some(position.to_logical(self.window.scale_factor())));
                self.over
            }
            WindowEvent::CursorLeft { .. } => {
                self.approach(None);
                false
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => {
                if self.over {
                    self.grab();
                } else {
                    self.lent += 1;
                }
                self.over
            }
            WindowEvent::MouseInput { state: ElementState::Released, .. } => {
                let ours = self.lent == 0;
                self.lent = self.lent.saturating_sub(1);
                ours
            }
            _ => false,
        }
    }

    /// What to paint over the terminal.
    pub fn marks(&self) -> Vec<Mark> {
        if !self.near || self.is_full_screen() {
            return vec![];
        }
        let scale = if self.window.scale_factor() < 1.5 { 1 } else { 2 };
        let middle = i16::try_from(self.window.inner_size().width / 2).unwrap_or(i16::MAX);
        dots(middle, scale).into()
    }

    fn is_full_screen(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    /// `at` is where the mouse is, if it's in the window.
    fn approach(&mut self, at: Option<LogicalPosition<f64>>) {
        let at = at.filter(|_| !self.bar && self.lent == 0 && !self.is_full_screen());
        let width = self.window.inner_size().to_logical::<f64>(self.window.scale_factor()).width;
        let near = at.is_some_and(|at| at.y < NEAR);
        let over = at.is_some_and(|at| is_on_handle(at, width));
        if over != self.over {
            self.over = over;
            self.window.set_cursor(if over { CursorIcon::Default } else { CursorIcon::Text });
        }
        if over {
            self.window.set_cursor_visible(true); // a key may have hidden it
        }
        if near != self.near {
            self.near = near;
            self.window.request_redraw();
        }
    }

    /// Moves the window, or does what a double click on a bar does on this Mac.
    fn grab(&self) {
        let click = MainThreadMarker::new().and_then(|main| NSApplication::sharedApplication(main).currentEvent());
        if click.is_some_and(|click| click.clickCount() == 2) {
            let wish = NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleActionOnDoubleClick"));
            match wish.map(|wish| wish.to_string()).as_deref() {
                Some("None") => {}
                Some("Minimize") => self.window.set_minimized(true),
                _ => self.window.set_maximized(!self.window.is_maximized()),
            }
        } else if let Err(error) = self.window.drag_window() {
            eprintln!("the window can't be moved: {error}");
        }
    }
}

/// Opens the system's list of emoji and symbols, which it does by itself only for an app with an
/// Edit menu.
pub fn pick_emoji() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).orderFrontCharacterPalette(None);
    }
}

fn is_on_handle(at: LogicalPosition<f64>, width: f64) -> bool {
    (0.0..HANDLE.height).contains(&at.y) && (at.x - width / 2.0).abs() < HANDLE.width / 2.0
}

/// Each is a square without its corners: at this size, a circle.
fn dots(middle: i16, scale: i16) -> [Mark; 6] {
    let color = THEME.foreground.map(|level| level / 10 * 7);
    let size = DOT * scale.unsigned_abs();
    let corner = |step| [middle - size.cast_signed() / 2 + step * scale, DROP * scale];
    let across = |[x, y]: [i16; 2]| Mark { at: [x, y + 1], size: [size, size - 2], color };
    let down = |[x, y]: [i16; 2]| Mark { at: [x + 1, y], size: [size - 2, size], color };
    let [left, center, right] = [-STEP, 0, STEP].map(corner);
    [across(left), down(left), across(center), down(center), across(right), down(right)]
}

/// The window as the system knows it.
fn native(window: &Window) -> Option<Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(MainThreadMarker::new()?).windows();
    // winit names a window by where it is in memory.
    windows.iter().find(|native| Retained::as_ptr(native).addr() as u64 == u64::from(window.id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_middle_of_the_top_moves_the_window() {
        let on = |x, y| is_on_handle(LogicalPosition::new(x, y), 960.0);
        assert!(on(480.0, 0.0) && on(436.0, 13.9) && on(524.0, 7.0));
        assert!(!on(434.0, 7.0) && !on(526.0, 7.0), "beside it");
        assert!(!on(480.0, 14.0), "below it");
    }
}
