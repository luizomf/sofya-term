//! What only the kernel knows about what runs on this Mac.
#![cfg(target_os = "macos")]

use std::{ffi::CStr, ptr};

/// A name for this start of the Mac, which the next one won't have.
#[must_use]
pub fn boot() -> Option<String> {
    let mut name = [0_u8; 64];
    let mut size = name.len();
    // SAFETY: the question ends in null, `size` is how much there's room for, and nothing is set.
    let failed = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
            name.as_mut_ptr().cast(),
            &raw mut size,
            ptr::null_mut(),
            0,
        )
    };
    let name = CStr::from_bytes_until_nul(&name).ok().filter(|_| failed == 0)?.to_str().ok()?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_has_one_name() {
        let name = boot().expect("every Mac has one");
        assert_eq!(name.len(), 36, "{name}");
        assert_eq!(boot(), Some(name));
    }
}
