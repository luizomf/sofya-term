//! How many files a program of Sofya may have open.
//!
//! An app takes one for each window that is awake, and some more for each that it shows, and a Mac gives it 256. Most systems let
//! a program ask for more, and few programs do, since some misbehave with many. So what runs in a window has as many as it would
//! have with no Sofya around it.

use std::{env, sync::OnceLock};

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// As many as a Mac gives to one that asks, and more than anybody has windows for.
const ENOUGH: u64 = 10240;

/// Tells a server what the program that started it had, before it asked for more.
pub const NAME: &str = "SOFYA_FILES";

/// What this one had, if it asked.
static BEFORE: OnceLock<u64> = OnceLock::new();

/// Asks for enough, for this program and those that it starts. Whatever it had is as good as before if it can't.
pub fn ask_for_more() {
    let limit = getrlimit(Resource::Nofile);
    let most = limit.maximum.map_or(ENOUGH, |maximum| maximum.min(ENOUGH));
    let Some(now) = limit.current else { return };
    let told = env::var(NAME).ok().and_then(|told| told.parse().ok());
    let _ = BEFORE.set(told.unwrap_or(now)); // it asked already
    if now < most {
        let _ = setrlimit(Resource::Nofile, Rlimit { current: Some(most), ..limit });
    }
}

/// What a program that isn't Sofya's is to have. None if this one never asked for more.
pub fn before() -> Option<u64> {
    BEFORE.get().copied()
}

/// Does this with no more than there was before, for a program that starts meanwhile. What's open stays so.
pub fn as_before<T>(act: impl FnOnce() -> T) -> T {
    let limit = getrlimit(Resource::Nofile);
    let Some(before) = before() else { return act() };
    let current = limit.maximum.map_or(before, |maximum| maximum.min(before));
    let _ = setrlimit(Resource::Nofile, Rlimit { current: Some(current), ..limit });
    let done = act();
    let _ = setrlimit(Resource::Nofile, limit);
    done
}
