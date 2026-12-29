//! The clipboard of a desktop on Wayland. It's a part of the connection that a program's windows have, since the desktop
//! only lets the one with the keyboard take or give anything.
#![cfg(target_os = "linux")]

use std::{
    cell::RefCell,
    fmt, mem,
    sync::{
        Arc,
        mpsc::{Sender, channel},
    },
    thread,
    time::Duration,
};

use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

/// How long the program that has the text may take to give it. The window that asks stands still meanwhile.
const PATIENCE: Duration = Duration::from_secs(1);

type Display = Arc<dyn HasDisplayHandle + Send + Sync>;

enum Ask {
    Text(Sender<Option<String>>),
    Keep(String),
}

pub struct Clipboard {
    display: Display,
    /// The thread that waits for others, for as long as they take.
    asks: RefCell<Sender<Ask>>,
}

impl Clipboard {
    /// `display` is what the windows are on, and stays open for as long as somebody has it. None if it isn't Wayland's.
    #[must_use]
    pub fn new(display: impl HasDisplayHandle + Send + Sync + 'static) -> Option<Self> {
        let display: Display = Arc::new(display);
        let asks = begin(&display)?;
        Some(Self { display, asks: RefCell::new(asks) })
    }

    /// None if there's nothing there, or no text, or if whoever has it doesn't give it.
    #[must_use]
    pub fn text(&self) -> Option<String> {
        let (tell, told) = channel();
        self.asks.borrow().send(Ask::Text(tell)).ok()?;
        told.recv_timeout(PATIENCE).unwrap_or_else(|_| {
            // That thread waits for a program that hangs. It's left to it, and what comes next goes by another.
            if let Some(others) = begin(&self.display) {
                self.asks.replace(others);
            }
            None
        })
    }

    /// In place of what was there. Nobody says whether the desktop took it, and it doesn't from a program without the
    /// keyboard.
    pub fn keep(&self, text: &str) {
        let _ = self.asks.borrow().send(Ask::Keep(text.into())); // it fails when the desktop is gone
    }
}

/// Starts a thread that asks the desktop, for as long as somebody asks it.
fn begin(display: &Display) -> Option<Sender<Ask>> {
    let display = Arc::clone(display);
    let RawDisplayHandle::Wayland(_) = display.display_handle().ok()?.as_raw() else { return None };
    let (asks, asked) = channel();
    let serve = move || {
        let Ok(RawDisplayHandle::Wayland(handle)) = display.display_handle().map(|handle| handle.as_raw()) else {
            return;
        };
        // SAFETY: a `display` that is there has a connection, and this thread keeps it until the clipboard is gone.
        let clipboard = unsafe { smithay_clipboard::Clipboard::new(handle.display.as_ptr()) };
        for ask in asked {
            match ask {
                // It fails when whoever asked has given up.
                Ask::Text(tell) => drop(tell.send(clipboard.load().ok().filter(|text| !text.is_empty()))),
                Ask::Keep(text) => clipboard.store(text),
            }
        }
        // The desktop goes on telling this one of each thing that is copied. If it were gone, that would be an error of ours,
        // for which the desktop ends the connection, and the app with it.
        mem::forget((clipboard, display));
    };
    thread::Builder::new().name("clipboard".into()).spawn(serve).ok()?;
    Some(asks)
}

impl fmt::Debug for Clipboard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Clipboard").finish_non_exhaustive()
    }
}
