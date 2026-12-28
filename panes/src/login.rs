//! A server that an ssh starts on a Mac belongs to the ssh, though it outlives it: the keychain is closed to it, and
//! so to whoever signs in by it, for good. The login on the screen is another session, whose programs `launchd`
//! starts. A job of it starts the server, as if the app had, and goes.

use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::ffi::OsStringExt as _,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
};

use rustix::process::{Pid, Signal, geteuid, kill_process};

use crate::text::quote;

/// What the login itself has for its programs, and an ssh doesn't: the keys for ssh, and where temporary files go.
const OF_THE_LOGIN: [&str; 2] = ["SSH_AUTH_SOCK", "TMPDIR"];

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
        let name = format!("sofya-start-{}-{}", process::id(), STARTED.fetch_add(1, Ordering::Relaxed));
        let job = Self {
            label: format!("io.github.luizomf.sofya-term.{name}"),
            pipe: folder.join(&name),
            file: folder.join(&name).with_extension("plist"),
            started: folder.join(&name).with_extension("process"),
        };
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
        // It waits for the shell to open the other end.
        thread::spawn(move || fs::write(pipe, script));
        Ok(job)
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
}

impl Drop for Job {
    fn drop(&mut self) {
        self.leave();
        for file in [&self.file, &self.pipe, &self.started] {
            let _ = fs::remove_file(file); // it's not there if it was never made
        }
    }
}

/// Of this user, on the screen.
fn session() -> String {
    format!("gui/{}", geteuid().as_raw())
}

fn run(command: &mut Command) -> io::Result<()> {
    let done = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if done.success() { Ok(()) } else { Err(io::Error::other(format!("{}: {done}", command.get_program().display()))) }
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
        assert!(job.status().unwrap().success());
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
