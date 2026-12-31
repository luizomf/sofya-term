//! If a program is killed while the login on the screen starts a server for it, the job stays there. The next program
//! that asks for a server removes it.
#![cfg(target_os = "macos")]
#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    ffi::OsString,
    fs::{self, File, Permissions},
    io::{Error, Result},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::fs::{FlockOperation, flock};
use sofya_panes::{List, Pane, Start, listen};

const PATIENCE: Duration = Duration::from_secs(10);
/// Tells the step below the folder of the list.
const FOLDER: &str = "SOFYA_TEST_FOLDER";

fn launchctl(what: &str, name: &str) -> bool {
    let job = format!("gui/{}/{name}", rustix::process::geteuid().as_raw());
    let job = job.trim_end_matches('/');
    sofya_kernel::output(Command::new("/bin/launchctl").args([what, job])).unwrap().status.success()
}

fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        if done() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

/// As a command that came by ssh does. A script stands for the server and says where it runs: only the login has a
/// `TMPDIR` here.
fn start(folder: &Path, pane: u32) -> Result<()> {
    let list = List::at(folder)?;
    let pane = list.read_all()?.into_iter().find(|one| one.number == pane).unwrap();
    let environment: [(OsString, OsString); 1] = [("PATH".into(), "/bin:/usr/bin".into())];
    let how = Start { environment: Some(&environment), from_afar: true, ..Start::default() };
    list.start_with(&folder.join("server"), &pane, how).map(drop)
}

/// Only a test so that there's a program to kill.
#[test]
#[ignore = "a step of the other"]
fn step() {
    let Some(folder) = env::var_os(FOLDER) else { return };
    let _ = start(Path::new(&folder), 1);
}

/// A program that asked for a server. In the end it's killed, and its job is removed.
struct Asker(Child);

impl Asker {
    fn new(folder: &Path) -> Self {
        let mut command = Command::new(env::current_exe().unwrap());
        command.args(["--ignored", "--exact", "step"]).env(FOLDER, folder).stdout(Stdio::null());
        Self(sofya_kernel::start(&mut command).unwrap())
    }

    fn name(&self) -> String {
        format!("sofya-start-{}-0", self.0.id())
    }

    fn label(&self) -> String {
        format!("io.github.luizomf.sofya-term.{}", self.name())
    }

    fn has_job(&self) -> bool {
        launchctl("print", &self.label())
    }

    fn kill(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

impl Drop for Asker {
    fn drop(&mut self) {
        let _ = (self.0.kill(), self.0.wait());
        launchctl("bootout", &self.label());
    }
}

fn files(folder: &Path, name: &str) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());
    files.filter(|file| file.file_name().unwrap().to_string_lossy().starts_with(name)).collect()
}

#[test]
fn the_job_of_one_that_was_killed_goes_with_the_next_and_no_other_does() {
    if !launchctl("print", "") {
        return; // nobody is logged in
    }
    // A short path, since the one of a socket has at most 104 bytes.
    let folder = Path::new("/tmp").join(format!("sofya-killed-{}", process::id()));
    let list = List::at(&folder).unwrap();
    let server = folder.join("server");
    fs::write(&server, format!("#!/bin/sh\necho \"in ${{TMPDIR:-none}}\" >> '{}'/ran-$2\n", folder.display())).unwrap();
    fs::set_permissions(&server, Permissions::from_mode(0o700)).unwrap();
    let [slow, answers] = [(); 2].map(|()| list.add(|_| Ok::<_, Error>(Pane::default())).unwrap().number);
    assert_eq!((slow, answers), (1, 2));

    // While its lock is held a server counts as slow, and whoever asked for it waits.
    let lock = File::create(list.place(slow).lock).unwrap();
    flock(&lock, FlockOperation::LockExclusive).unwrap();
    let [mut killed, mut waits] = [(); 2].map(|()| Asker::new(&folder));
    assert!(until(|| killed.has_job() && waits.has_job()));
    killed.kill();
    assert!(killed.has_job() && !files(&folder, &killed.name()).is_empty(), "nobody takes it away by itself");

    // The first is of a program that was killed and had our number. The others only look like jobs, or are of a process
    // of the system.
    let ours = format!("sofya-start-{}-0", process::id());
    let others = ["sofya-start-1-0", "sofya-start-notes.txt", "sofya-start-99999999-x"];
    for name in [ours.as_str(), &format!("{ours}.process")].iter().chain(&others) {
        fs::write(folder.join(name), "1").unwrap();
    }
    let (ran, socket) = (folder.join(format!("ran-{answers}")), list.place(answers).socket);
    let answer = thread::spawn(move || until(|| ran.exists()).then(|| listen(&socket).unwrap()));
    start(&folder, answers).unwrap();
    let _listener = answer.join().unwrap().unwrap();
    let ran = fs::read_to_string(folder.join(format!("ran-{answers}"))).unwrap();
    assert!(ran.starts_with("in /"), "it didn't go by the login: {ran}");

    assert!(until(|| !killed.has_job() && files(&folder, &killed.name()).is_empty()), "{:?}", files(&folder, "sofya"));
    assert!(waits.has_job() && !files(&folder, &waits.name()).is_empty(), "somebody is still waiting for this one");
    assert_eq!(files(&folder, &ours), Vec::<PathBuf>::new());
    assert!(others.iter().all(|name| folder.join(name).exists()));

    waits.kill();
    start(&folder, answers).unwrap();
    assert!(until(|| !waits.has_job() && files(&folder, &waits.name()).is_empty()));
    fs::remove_dir_all(&folder).unwrap();
}
