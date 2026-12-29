//! Whether somebody records this Mac, or shares it, by whatever app: what's shown or heard then is in it for good.

use std::{ffi::c_void, mem, ptr};

use libc::{RTLD_DEFAULT, dlsym};

type IsWatched = extern "C" fn() -> bool;

/// Of Core Audio: what to ask of one of its objects, in codes of four letters.
#[repr(C)]
struct Property {
    selector: u32,
    scope: u32,
    element: u32,
}

impl Property {
    const fn new(selector: [u8; 4]) -> Self {
        Self { selector: u32::from_be_bytes(selector), scope: u32::from_be_bytes(*b"glob"), element: 0 }
    }
}

/// The object that has all the others.
const SYSTEM: u32 = 1;
/// The programs that use sound, and whether one of them takes any in.
const PROGRAMS: Property = Property::new(*b"prs#");
const LISTENS: Property = Property::new(*b"piri");
/// More programs than anyone has.
const MOST: usize = 512;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object: u32,
        property: *const Property,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

/// Whether a program takes the screen, as one that records or shares it. False if macOS doesn't say: it has no public way
/// to ask this.
#[must_use]
pub fn is_screen_watched() -> bool {
    // SAFETY: the name ends in null.
    let found = unsafe { dlsym(RTLD_DEFAULT, c"CGSIsScreenWatcherPresent".as_ptr()) };
    // SAFETY: a null pointer is None, and anything else is that function, which takes nothing.
    let is_watched = unsafe { mem::transmute::<*mut c_void, Option<IsWatched>>(found) };
    is_watched.is_some_and(|is_watched| is_watched())
}

/// Whether a program listens to a microphone, or to whatever stands for one, as in a recording or a call.
#[must_use]
pub fn is_heard() -> bool {
    let mut programs = [0; MOST];
    let count = read(SYSTEM, &PROGRAMS, &mut programs);
    programs.iter().take(count).any(|program| {
        let mut listens = [0];
        read(*program, &LISTENS, &mut listens) == 1 && listens != [0]
    })
}

/// How many came. None if there's no such thing, as before macOS 14.2.
fn read(object: u32, property: &Property, into: &mut [u32]) -> usize {
    let mut size = u32::try_from(size_of_val(into)).unwrap_or(0);
    // SAFETY: it writes at most `size` bytes, which `into` has, and says how many it wrote.
    let failed = unsafe {
        AudioObjectGetPropertyData(object, property, 0, ptr::null(), &raw mut size, into.as_mut_ptr().cast())
    };
    if failed == 0 { size as usize / size_of::<u32>() } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What they answer depends on what this Mac is doing.
    #[test]
    fn macos_is_asked_by_names_that_it_knows() {
        let _ = (is_screen_watched(), is_heard());
        let mut programs = [0; MOST];
        assert!(read(SYSTEM, &PROGRAMS, &mut programs) < MOST);
        assert_eq!(read(SYSTEM, &Property::new(*b"none"), &mut programs), 0);
        // SAFETY: the name ends in null.
        let found = unsafe { dlsym(RTLD_DEFAULT, c"CGSIsScreenWatcherPresent".as_ptr()) };
        assert!(!found.is_null(), "macOS dropped it: find another way to know");
    }
}
