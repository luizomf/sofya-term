//! How many files a program of Sofya may have open.
//!
//! An app needs one for each window that is awake, and some more for each that it shows, but a Mac only gives it 256.
//! Most systems let a program ask for more. Few do, since some programs misbehave with many. So what runs in a window
//! gets the limit that it would have without Sofya.

use std::{env, sync::OnceLock};

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// The most that a Mac gives, and more than anybody has windows for.
const ENOUGH: u64 = 10240;

/// Tells a server the limit that the program that started it had before it asked for more.
pub const NAME: &str = "SOFYA_FILES";

static BEFORE: OnceLock<u64> = OnceLock::new();

/// Asks for enough, for this program and those that it starts. If that fails, the limit stays as it was.
pub fn ask_for_more() {
    let limit = getrlimit(Resource::Nofile);
    let most = limit.maximum.map_or(ENOUGH, |maximum| maximum.min(ENOUGH));
    let Some(now) = limit.current else { return };
    let told = env::var(NAME).ok().and_then(|told| told.parse().ok());
    let _ = BEFORE.set(told.unwrap_or(now)); // it has asked already
    if now < most {
        let _ = setrlimit(Resource::Nofile, Rlimit { current: Some(most), ..limit });
    }
}

/// The limit for programs that aren't Sofya's. None if this one never asked for more.
pub fn before() -> Option<u64> {
    BEFORE.get().copied()
}

/// Does this with the limit from before, which a program that starts meanwhile gets. Files that are open stay open.
pub fn as_before<T>(act: impl FnOnce() -> T) -> T {
    let limit = getrlimit(Resource::Nofile);
    let Some(before) = before() else { return act() };
    let current = limit.maximum.map_or(before, |maximum| maximum.min(before));
    let _ = setrlimit(Resource::Nofile, Rlimit { current: Some(current), ..limit });
    let done = act();
    let _ = setrlimit(Resource::Nofile, limit);
    done
}
