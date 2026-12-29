//! The clipboard of a desktop on Wayland. It's a part of the connection that a program's windows have, since the desktop
//! only lets the one with the keyboard take or give anything.
#![cfg(target_os = "linux")]

use std::fmt;

use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

pub struct Clipboard {
    /// It goes first, with the thread that uses the connection.
    inside: smithay_clipboard::Clipboard,
    /// Keeps the connection open.
    _display: Box<dyn HasDisplayHandle>,
}

impl Clipboard {
    /// `display` is what the windows are on, and stays open for as long as somebody has it. None if it isn't Wayland's.
    #[must_use]
    pub fn new(display: impl HasDisplayHandle + 'static) -> Option<Self> {
        let RawDisplayHandle::Wayland(handle) = display.display_handle().ok()?.as_raw() else { return None };
        // SAFETY: a `display` that is there has a connection, and this keeps it until the clipboard is gone.
        let inside = unsafe { smithay_clipboard::Clipboard::new(handle.display.as_ptr()) };
        Some(Self { inside, _display: Box::new(display) })
    }

    /// None if there's nothing there, or no text.
    #[must_use]
    pub fn text(&self) -> Option<String> {
        self.inside.load().ok().filter(|text| !text.is_empty())
    }

    /// In place of what was there.
    pub fn keep(&self, text: &str) {
        self.inside.store(text);
    }
}

impl fmt::Debug for Clipboard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Clipboard").finish_non_exhaustive()
    }
}
