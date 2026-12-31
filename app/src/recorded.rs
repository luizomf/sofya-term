//! Whether any app records or shares the screen, or listens to a microphone. Whatever is shown or heard then is in the
//! recording for good.

use std::{ffi::c_void, mem, ptr};

use libc::{RTLD_DEFAULT, dlsym};

type IsWatched = extern "C" fn() -> bool;

/// What to ask of an object of Core Audio, in codes of four letters.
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

/// The object that contains all others.
const SYSTEM: u32 = 1;
/// The programs that use sound, and whether one of them has an input.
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

/// Whether a program captures the screen. macOS has no public way to ask this, so it's false if the function is gone.
#[must_use]
pub fn is_screen_watched() -> bool {
    // SAFETY: the name ends in a zero.
    let found = unsafe { dlsym(RTLD_DEFAULT, c"CGSIsScreenWatcherPresent".as_ptr()) };
    // SAFETY: a null pointer is None, and anything else is that function, which takes no arguments.
    let is_watched = unsafe { mem::transmute::<*mut c_void, Option<IsWatched>>(found) };
    is_watched.is_some_and(|is_watched| is_watched())
}

/// Whether a program listens to a microphone, or to something that acts as one, as in a recording or a call.
#[must_use]
pub fn is_heard() -> bool {
    let mut programs = [0; MOST];
    let count = read(SYSTEM, &PROGRAMS, &mut programs);
    programs.iter().take(count).any(|program| {
        let mut listens = [0];
        read(*program, &LISTENS, &mut listens) == 1 && listens != [0]
    })
}

/// Returns how many came. 0 if there's no such property, as before macOS 14.2.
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

    /// Only that they can be called: the answers depend on what this Mac is doing.
    #[test]
    fn macos_is_asked_by_names_that_it_knows() {
        let _ = (is_screen_watched(), is_heard());
        let mut programs = [0; MOST];
        assert!(read(SYSTEM, &PROGRAMS, &mut programs) < MOST);
        assert_eq!(read(SYSTEM, &Property::new(*b"none"), &mut programs), 0);
        // SAFETY: the name ends in a zero.
        let found = unsafe { dlsym(RTLD_DEFAULT, c"CGSIsScreenWatcherPresent".as_ptr()) };
        assert!(!found.is_null(), "macOS dropped it: find another way to know");
    }
}
