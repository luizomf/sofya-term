//! Files that the app holds for nothing, so that it can always ask and tell its user something: with none left to open macOS
//! can't even make the box, and the app would end over it.

use std::{
    fs::File,
    iter,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

/// A box takes some, and `ps` a few, to know what to ask.
const FILES: usize = 32;

static KEPT: Mutex<Vec<File>> = Mutex::new(vec![]);
/// How many do something with them now: a question may open over another.
static USERS: AtomicUsize = AtomicUsize::new(0);

/// Takes as many as it's short of, or as there are.
pub fn keep() {
    let mut kept = kept();
    let missing = FILES.saturating_sub(kept.len());
    kept.extend(iter::repeat_with(|| File::open("/dev/null")).map_while(Result::ok).take(missing));
}

/// Does something with those let go.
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
