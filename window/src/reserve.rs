//! Files that the app holds for nothing, so that it can always ask and tell its user something: with none left to open macOS
//! can't even make the box, and the app would end over it.

use std::{
    fs::File,
    iter,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// A box takes some, and `ps` a few, to know what to ask.
const FILES: usize = 32;

static KEPT: Mutex<Vec<File>> = Mutex::new(vec![]);

/// Takes as many as it's short of, or as there are.
pub fn keep() {
    let mut kept = kept();
    let missing = FILES.saturating_sub(kept.len());
    kept.extend(iter::repeat_with(|| File::open("/dev/null")).map_while(Result::ok).take(missing));
}

/// Does something with those let go.
pub fn with<T>(act: impl FnOnce() -> T) -> T {
    kept().clear();
    let done = act();
    keep();
    done
}

fn kept() -> MutexGuard<'static, Vec<File>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}
