//! When a program wants the microphone, the calendar or a folder, macOS asks the user about the
//! app *responsible* for it: the one that started it, or that started what started it. Once that
//! app is gone, each program answers for itself, and what was allowed is lost.
//!
//! A server that outlives its window has to be the responsible one from the start. macOS has no
//! public way to say so, and the one it has is what iTerm2, Chromium and LLDB use.

use std::{ffi::OsString, io};

/// Starts this program again, in the same process, responsible for itself and for what it runs.
/// Like `exec`, it only returns when it fails.
#[cfg(target_os = "macos")]
pub fn restart(arguments: impl IntoIterator<Item = OsString>) -> io::Error {
    match mac::command(arguments) {
        Ok((program, arguments)) => mac::replace(&program, &arguments),
        Err(error) => error,
    }
}

/// Only macOS has such a thing.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn restart(_: impl IntoIterator<Item = OsString>) -> io::Error {
    io::ErrorKind::Unsupported.into()
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{
        env,
        ffi::{CString, OsString},
        io, iter, mem,
        os::unix::ffi::OsStringExt,
        ptr,
    };

    use libc::{c_int, posix_spawnattr_t};

    type Disclaim = unsafe extern "C" fn(*mut posix_spawnattr_t, c_int) -> c_int;

    /// This program, and what to give it.
    pub fn command(arguments: impl IntoIterator<Item = OsString>) -> io::Result<(CString, Vec<CString>)> {
        let program = env::current_exe()?.into_os_string();
        let arguments = iter::once(program.clone()).chain(arguments);
        let arguments: Result<_, _> = arguments.map(|argument| CString::new(argument.into_vec())).collect();
        Ok((CString::new(program.into_vec())?, arguments?))
    }

    pub fn replace(program: &CString, arguments: &[CString]) -> io::Error {
        let Some(disclaim) = disclaim() else { return io::ErrorKind::Unsupported.into() };
        let arguments: Vec<_> =
            arguments.iter().map(|argument| argument.as_ptr().cast_mut()).chain([ptr::null_mut()]).collect();
        let mut how: posix_spawnattr_t = ptr::null_mut();
        // SAFETY: `how` is a place for the attributes, which this fills.
        let mut code = unsafe { libc::posix_spawnattr_init(&raw mut how) };
        if code == 0 {
            #[expect(clippy::cast_possible_truncation, reason = "the flags are bits of a short")]
            let flags = libc::POSIX_SPAWN_SETEXEC as libc::c_short;
            // SAFETY: `how` was filled above.
            code = unsafe { libc::posix_spawnattr_setflags(&raw mut how, flags) };
        }
        if code == 0 {
            // SAFETY: `how` was filled above, and the function has the type that its other users give it.
            code = unsafe { disclaim(&raw mut how, 1) };
        }
        if code == 0 {
            // SAFETY: always there, for as long as the process.
            let environment = unsafe { libc::_NSGetEnviron() };
            // SAFETY: nobody changes it meanwhile: `env::set_var` is unsafe, and whoever calls it promises that
            // no other thread is reading.
            let environment = unsafe { environment.read() };
            // SAFETY: the texts live until the end of this function, and both lists end in null.
            code = unsafe {
                libc::posix_spawn(
                    ptr::null_mut(),
                    program.as_ptr(),
                    ptr::null(),
                    &raw const how,
                    arguments.as_ptr(),
                    environment,
                )
            };
        }
        io::Error::from_raw_os_error(code)
    }

    /// Looked up by name: macOS may drop it one day, and the program should start all the same.
    fn disclaim() -> Option<Disclaim> {
        // SAFETY: the name ends in null.
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_spawnattrs_setdisclaim".as_ptr()) };
        // SAFETY: a null pointer is None, and anything else is that function.
        unsafe { mem::transmute::<*mut libc::c_void, Option<Disclaim>>(found) }
    }
}
