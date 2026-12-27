//! What only the kernel knows about what runs on this Mac, and what only it can change.
#![cfg(target_os = "macos")]

use std::{
    ffi::{CStr, OsString, c_int},
    mem::MaybeUninit,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    ptr,
};

/// The boot session ID: a name for this start of the Mac, which the next one won't have.
#[must_use]
pub fn boot_id() -> Option<String> {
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

/// The PID of a child of a process that still runs, or None if it has none.
#[must_use]
pub fn child(pid: u32) -> Option<u32> {
    let mut found: [c_int; 16] = [0; 16];
    let room = c_int::try_from(size_of_val(&found)).ok()?;
    // SAFETY: it writes no more than the room there is.
    unsafe { libc::proc_listchildpids(pid.try_into().ok()?, found.as_mut_ptr().cast(), room) };
    // What it returns is a count or a size, depending on whom you ask. Those it didn't fill are 0.
    found.into_iter().find(|child| *child > 0)?.try_into().ok()
}

/// The foreground process group (`tcgetpgrp`) of the terminal of a process: what its user sees, and types to.
#[must_use]
pub fn foreground(pid: u32) -> Option<u32> {
    let mut about = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = c_int::try_from(size_of_val(&about)).ok()?;
    // SAFETY: it writes no more than the size of what it's asked for.
    let written =
        unsafe { libc::proc_pidinfo(pid.try_into().ok()?, libc::PROC_PIDTBSDINFO, 0, about.as_mut_ptr().cast(), size) };
    if written != size {
        return None;
    }
    // SAFETY: all of it was written, and it's numbers, for which any bits will do.
    let group = unsafe { about.assume_init() }.e_tpgid;
    (group != 0).then_some(group) // the first of a group gives it its number
}

/// The processes of a process group.
#[must_use]
pub fn members(group: u32) -> Vec<u32> {
    let mut found: [c_int; 64] = [0; 64];
    let (Ok(group), Ok(room)) = (c_int::try_from(group), c_int::try_from(size_of_val(&found))) else { return vec![] };
    // SAFETY: it writes no more than the room there is.
    unsafe { libc::proc_listpgrppids(group, found.as_mut_ptr().cast(), room) };
    // As in `child`, those it didn't fill are 0.
    found.into_iter().filter_map(|process| process.try_into().ok()).filter(|process| *process > 0).collect()
}

/// The arguments (`argv`) that a process of this user was started with, its own name first, each part as it
/// was given: what `ps` prints doesn't say where one ends.
#[must_use]
pub fn arguments(pid: u32) -> Option<Vec<OsString>> {
    let mut question = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid.try_into().ok()?];
    // SAFETY: it only answers with a number: how long all the arguments of a program may be.
    let most = unsafe { libc::sysconf(libc::_SC_ARG_MAX) };
    let mut answer = vec![0_u8; usize::try_from(most).ok()?];
    let mut size = answer.len();
    // SAFETY: the question has three parts, `size` is how much there's room for, and nothing is set.
    let failed = unsafe {
        libc::sysctl(question.as_mut_ptr(), 3, answer.as_mut_ptr().cast(), &raw mut size, ptr::null_mut(), 0)
    };
    answer.truncate(size);
    if failed == 0 { split_arguments(&answer) } else { None }
}

/// How many there are, the file that runs, as many nulls as it takes to align what follows, and then the
/// arguments. After them comes the environment, which is nobody's business.
fn split_arguments(answer: &[u8]) -> Option<Vec<OsString>> {
    let (count, rest) = answer.split_first_chunk()?;
    let count = usize::try_from(c_int::from_ne_bytes(*count)).ok()?;
    let rest = &rest[rest.iter().position(|byte| *byte == 0)?..];
    let rest = &rest[rest.iter().position(|byte| *byte != 0)?..];
    let arguments: Vec<_> =
        rest.split(|byte| *byte == 0).take(count).map(|one| OsString::from_vec(one.into())).collect();
    (arguments.len() == count).then_some(arguments)
}

/// The path of the executable that a process runs.
#[must_use]
pub fn program(pid: u32) -> Option<PathBuf> {
    let mut path = vec![0_u8; usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?];
    let room = u32::try_from(path.len()).ok()?;
    // SAFETY: it writes no more than the room there is.
    let length = unsafe { libc::proc_pidpath(pid.try_into().ok()?, path.as_mut_ptr().cast(), room) };
    path.truncate(usize::try_from(length).ok()?);
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

/// The current working directory of a process of this user.
#[must_use]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    let mut places = MaybeUninit::<libc::proc_vnodepathinfo>::uninit();
    let size = c_int::try_from(size_of_val(&places)).ok()?;
    // SAFETY: it writes no more than the size of what it's asked for.
    let written = unsafe {
        libc::proc_pidinfo(pid.try_into().ok()?, libc::PROC_PIDVNODEPATHINFO, 0, places.as_mut_ptr().cast(), size)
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

/// Resets the signals that whoever started this process told it to ignore, which its children would ignore
/// too. A script does that to what it leaves running with `&`, and then Control C does nothing.
pub fn hear_signals() {
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGCHLD] {
        // SAFETY: it's the default, and no code of ours runs then. It fails only for a signal that isn't one.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
    }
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
        assert_eq!(cwd(sleep.id()), Some(place.canonicalize().unwrap()));
        assert_eq!(child(sleep.id()), None);
        assert_eq!(program(sleep.id()), Some("/bin/sleep".into()));
        sleep.kill().unwrap();
        sleep.wait().unwrap();
        assert_eq!((cwd(sleep.id()), program(sleep.id()), foreground(sleep.id())), (None, None, None), "it's gone");
        fs::remove_dir(&place).unwrap();
    }

    #[test]
    fn an_answer_cut_short_is_none() {
        let answer = [&1_i32.to_ne_bytes()[..], b"/bin/sh\0\0\0sh\0A=1\0"].concat();
        assert_eq!(split_arguments(&answer), Some(vec!["sh".into()]));
        for length in [0, 3, 4, 8, 11, 13] {
            assert_eq!(split_arguments(&answer[..length]), None, "{length}");
        }
        let more = [&9_i32.to_ne_bytes()[..], b"/bin/sh\0sh\0"].concat();
        assert_eq!(split_arguments(&more), None);
    }

    #[test]
    fn a_start_has_one_name() {
        let name = boot_id().expect("every Mac has one");
        assert_eq!(name.len(), 36, "{name}");
        assert_eq!(boot_id(), Some(name));
    }
}
