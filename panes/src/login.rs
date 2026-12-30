//! A server that an ssh starts on a Mac belongs to the ssh, though it outlives it: the keychain is closed to it, and
//! so to whoever signs in by it, for good. The login on the screen is another session, whose programs `launchd`
//! starts. A job of it starts the server, as if the app had, and goes.

use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write as _},
    os::unix::ffi::OsStringExt as _,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
};

use rustix::{
    io::Errno,
    process::{Pid, Signal, geteuid, kill_process, test_kill_process},
};

use crate::text::quote;

/// What the login itself has for its programs, and an ssh doesn't: the keys for ssh, and where temporary files go.
const OF_THE_LOGIN: [&str; 2] = ["SSH_AUTH_SOCK", "TMPDIR"];

/// How the name of each begins. Then comes the process that made it, and how many it had made before.
const NAME: &str = "sofya-start-";

/// It goes, with its files, when whoever made it has what they wanted.
pub struct Job {
    label: String,
    /// What to run goes by a pipe: it may have a secret in it, and nothing of that stays on the disk.
    pipe: PathBuf,
    file: PathBuf,
    /// Has the number of the process that it started.
    started: PathBuf,
}

impl Job {
    /// Runs this, with its variables and in its folder. It fails when nobody is logged in there, as in a Mac that has
    /// just started.
    pub fn start(folder: &Path, program: &Command, log: &Path) -> io::Result<Self> {
        static STARTED: AtomicU32 = AtomicU32::new(0); // two may start at once, and each ends its own job
        let before = folder.to_owned();
        // Beside this one, which waits for none of it. What isn't done when this program ends is for the next.
        let _ = thread::Builder::new().name("sweep".into()).spawn(move || sweep(&before));
        let name = format!("{NAME}{}-{}", process::id(), STARTED.fetch_add(1, Ordering::Relaxed));
        let job = Self::named(folder, &name);
        if job.files().iter().any(|file| file.exists()) {
            job.clear(); // of one that was killed, and had the number that this program has now
        }
        run(Command::new("/usr/bin/mkfifo").args(["-m", "600"]).arg(&job.pipe))?;
        // A folder with a character that XML has for itself makes no job, and then it's as with nobody logged in.
        let about = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>{}</string>
<key>ProgramArguments</key><array><string>/bin/sh</string><string>{}</string></array>
<key>RunAtLoad</key><true/>
<key>AbandonProcessGroup</key><true/>
<key>ProcessType</key><string>Interactive</string>
</dict></plist>"#,
            job.label,
            job.pipe.display()
        );
        fs::write(&job.file, about)?;
        run(Command::new("/bin/launchctl").arg("bootstrap").arg(session()).arg(&job.file))?;
        let (pipe, script) = (job.pipe.clone(), script(program, log, &job.started));
        thread::spawn(move || tell(&pipe, &script));
        Ok(job)
    }

    fn named(folder: &Path, name: &str) -> Self {
        Self {
            label: format!("io.github.luizomf.sofya-term.{name}"),
            pipe: folder.join(name),
            file: folder.join(name).with_extension("plist"),
            started: folder.join(name).with_extension("process"),
        }
    }

    const fn files(&self) -> [&PathBuf; 3] {
        [&self.file, &self.pipe, &self.started]
    }

    /// Ends what it started too, which the end of the job alone would leave there. macOS may be holding it, for as long as
    /// nobody answers whether it may use the folder where it is, and it would go on with that answer.
    pub fn give_up(self) {
        self.leave(); // first, so that it starts nothing more
        let process = fs::read_to_string(&self.started).ok().and_then(|said| said.trim().parse().ok());
        if let Some(process) = process.and_then(Pid::from_raw) {
            let _ = kill_process(process, Signal::KILL); // it's gone if it could do nothing at all
        }
    }

    fn leave(&self) {
        let _ = run(Command::new("/bin/launchctl").arg("bootout").arg(format!("{}/{}", session(), self.label)));
    }

    /// What it started goes on.
    fn clear(&self) {
        self.leave();
        for file in self.files() {
            let _ = fs::remove_file(file); // it's not there if it was never made
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Clears the jobs of those that were killed before they could. What each started may be a server with a shell by now, and
/// goes on.
fn sweep(folder: &Path) {
    let Ok(files) = fs::read_dir(folder) else { return };
    let name = |file: io::Result<fs::DirEntry>| Some(file.ok()?.file_name().to_str()?.split('.').next()?.to_owned());
    let mut left: Vec<_> = files.filter_map(name).filter(|name| maker(name).is_some_and(is_gone)).collect();
    left.sort_unstable();
    left.dedup();
    for name in left {
        drop(Job::named(folder, &name));
    }
}

/// The process that made the job with this name, if it's the name of one.
fn maker(name: &str) -> Option<Pid> {
    let (process, count) = name.strip_prefix(NAME)?.split_once('-')?;
    let _: u32 = count.parse().ok()?;
    Pid::from_raw(process.parse().ok()?)
}

/// One of another user is there, and only refuses.
fn is_gone(process: Pid) -> bool {
    test_kill_process(process) == Err(Errno::SRCH)
}

/// Of this user, on the screen.
fn session() -> String {
    format!("gui/{}", geteuid().as_raw())
}

fn run(command: &mut Command) -> io::Result<()> {
    let done = sofya_kernel::start(command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()))?.wait()?;
    if done.success() { Ok(()) } else { Err(io::Error::other(format!("{}: {done}", command.get_program().display()))) }
}

/// It waits for the shell to open the other end. If the pipe is gone by then no file takes its place, which would have the
/// secrets in it.
fn tell(pipe: &Path, script: &[u8]) -> io::Result<()> {
    fs::File::options().write(true).open(pipe)?.write_all(script)
}

/// The same command as a line for a shell, which leaves it running. It has its own variables and those of the login, and
/// no other that `launchd` gives to a job. The number of its process goes to `started`.
fn script(program: &Command, log: &Path, started: &Path) -> Vec<u8> {
    let mut words: Vec<OsString> = vec![];
    if let Some(folder) = program.get_current_dir() {
        words.extend(["cd".into(), quote(folder.as_os_str()), "||".into(), "cd;".into()]);
    }
    words.push("/usr/bin/env -i".into());
    words.extend(OF_THE_LOGIN.map(|name| format!("${{{name}:+\"{name}=${name}\"}}").into()));
    for (name, value) in program.get_envs() {
        words.push(quote(&[name, value.unwrap_or_default()].join(OsStr::new("="))));
    }
    words.push(quote(program.get_program()));
    words.extend(program.get_args().map(quote));
    words.extend(["2>".into(), quote(log.as_os_str()), "& echo $! >".into(), quote(started.as_os_str()), "\n".into()]);
    words.join(OsStr::new(" ")).into_vec()
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::ffi::OsStrExt as _, time::Duration};

    use super::*;

    #[test]
    fn a_shell_runs_what_it_was_told_with_all_that_is_strange_in_it() {
        let folder = env::temp_dir().join(format!("sofya-login {}", process::id()));
        fs::create_dir(&folder).unwrap();
        let odd = "it's \"$HOME\" \\ `x`\n\u{1b}[0m é";
        let mut program = Command::new("/bin/sh");
        program.args([
            "-c",
            r#"printf '%s|' "$ODD" "$1" "$TMPDIR" "$JOB" > said; pwd -P >> said; echo wrong >&2"#,
            "sh",
            odd,
        ]);
        program.env("ODD", odd).current_dir(&folder);
        let line = script(&program, &folder.join("log"), &folder.join("started"));
        let mut job = Command::new("/bin/sh");
        job.arg("-c").arg(OsStr::from_bytes(&line)).env("TMPDIR", "/a b").env("JOB", "launchd's own");
        assert!(sofya_kernel::start(&mut job).unwrap().wait().unwrap().success());
        let (said, wrong) = (folder.join("said"), folder.join("log"));
        let wanted = format!("{odd}|{odd}|/a b||{}\n", folder.canonicalize().unwrap().display());
        let is_done = || fs::read_to_string(&said).is_ok_and(|said| said == wanted);
        assert!(
            (0..500).any(|_| is_done() || {
                thread::sleep(Duration::from_millis(10));
                false
            }),
            "{said:?}"
        );
        assert!((0..500).any(|_| fs::read(&wrong).unwrap() == b"wrong\n" || {
            thread::sleep(Duration::from_millis(10));
            false
        }));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_to_run_is_never_written_to_a_file() {
        let gone = env::temp_dir().join(format!("sofya-gone-{}", process::id()));
        let told = tell(&gone, b"SECRET=hunter2");
        assert_eq!(told.map_err(|error| error.kind()), Err(io::ErrorKind::NotFound));
        assert!(!gone.exists());
    }

    #[test]
    fn two_that_start_at_once_both_run_and_leave_nothing() {
        if run(Command::new("/bin/launchctl").args(["print", &session()])).is_err() {
            return; // nobody is logged in
        }
        let folder = env::temp_dir().join(format!("sofya-logins-{}", process::id()));
        fs::create_dir(&folder).unwrap();
        let start = |name: &str| {
            let mut program = Command::new("/usr/bin/touch");
            program.arg(folder.join(name)).current_dir(&folder);
            Job::start(&folder, &program, &folder.join("log")).unwrap()
        };
        let jobs = ["one", "two"].map(start);
        let ran = || folder.join("one").exists() && folder.join("two").exists();
        assert!((0..500).any(|_| {
            thread::sleep(Duration::from_millis(10));
            ran()
        }));
        drop(jobs);
        let left = fs::read_dir(&folder).unwrap().count();
        assert_eq!(left, 3, "the two, and what went wrong");
        fs::remove_dir_all(&folder).unwrap();
    }
}
