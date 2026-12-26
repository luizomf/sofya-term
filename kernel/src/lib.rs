//! What only the kernel knows about what runs on this Mac.
#![cfg(target_os = "macos")]

use std::{
    ffi::{CStr, OsString, c_int},
    mem::MaybeUninit,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    ptr,
};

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

/// One that this process started, and still runs.
#[must_use]
pub fn child(process: u32) -> Option<u32> {
    let mut found: [c_int; 16] = [0; 16];
    let room = c_int::try_from(size_of_val(&found)).ok()?;
    // SAFETY: it writes no more than the room there is.
    unsafe { libc::proc_listchildpids(process.try_into().ok()?, found.as_mut_ptr().cast(), room) };
    // What it returns is a count or a size, depending on whom you ask. Those it didn't fill are 0.
    found.into_iter().find(|child| *child > 0)?.try_into().ok()
}

/// Where a process of this user is.
#[must_use]
pub fn folder(process: u32) -> Option<PathBuf> {
    let mut places = MaybeUninit::<libc::proc_vnodepathinfo>::uninit();
    let size = c_int::try_from(size_of_val(&places)).ok()?;
    // SAFETY: it writes no more than the size of what it's asked for.
    let written = unsafe {
        libc::proc_pidinfo(process.try_into().ok()?, libc::PROC_PIDVNODEPATHINFO, 0, places.as_mut_ptr().cast(), size)
    };
    if written != size {
        return None;
    }
    // SAFETY: all of it was written, and it's numbers, for which any bits will do.
    let places = unsafe { places.assume_init() };
    let path = places.pvi_cdir.vip_path.as_flattened().iter().map(|byte| byte.to_ne_bytes()[0]);
    let path: Vec<u8> = path.take_while(|byte| *byte != 0).collect();
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process::Command};

    use super::*;

    #[test]
    fn a_child_is_found_where_it_is() {
        let place = env::temp_dir().join(format!("sofya-kernel-ç-{}", std::process::id()));
        fs::create_dir(&place).unwrap();
        let mut sleep = Command::new("/bin/sleep").arg("100").current_dir(&place).spawn().unwrap();
        assert_eq!(child(std::process::id()), Some(sleep.id()));
        assert_eq!(folder(sleep.id()), Some(place.canonicalize().unwrap()));
        assert_eq!(child(sleep.id()), None);
        sleep.kill().unwrap();
        sleep.wait().unwrap();
        assert_eq!(folder(sleep.id()), None, "it's gone");
        fs::remove_dir(&place).unwrap();
    }

    #[test]
    fn a_start_has_one_name() {
        let name = boot().expect("every Mac has one");
        assert_eq!(name.len(), 36, "{name}");
        assert_eq!(boot(), Some(name));
    }
}
