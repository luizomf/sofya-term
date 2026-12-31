//! Keeps some files open for nothing, so that the app can always ask its user something. If it has no file left, macOS
//! can't open the alert, and the app would crash.

use std::{
    fs::File,
    iter,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

/// An alert opens some, and `ps`, which tells what to ask, a few.
const FILES: usize = 32;

static KEPT: Mutex<Vec<File>> = Mutex::new(vec![]);
/// How many are using them now, since a question may open over another.
static USERS: AtomicUsize = AtomicUsize::new(0);

/// Opens as many as are missing, or as can be opened.
pub fn keep() {
    let mut kept = kept();
    let missing = FILES.saturating_sub(kept.len());
    kept.extend(iter::repeat_with(|| File::open("/dev/null")).map_while(Result::ok).take(missing));
}

/// Closes them while `act` runs.
pub fn with<T>(act: impl FnOnce() -> T) -> T {
    USERS.fetch_add(1, Relaxed);
    kept().clear();
    let done = act();
    if USERS.fetch_sub(1, Relaxed) == 1 {
        keep();
    }
    done
}

fn kept() -> MutexGuard<'static, Vec<File>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_over_another_leaves_it_its_files() {
        keep();
        with(|| {
            with(|| assert!(kept().is_empty(), "they're for the second"));
            assert!(kept().is_empty(), "and still for the first");
        });
        assert_eq!(kept().len(), FILES, "nobody asks any more");
    }
}
