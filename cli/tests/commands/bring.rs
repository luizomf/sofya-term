//! `sofya --host HOST install`: in each shell that a machine may have, on a Linux, where what goes there is what it's for.

use std::{
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::Child,
    sync::atomic::{AtomicU32, Ordering},
};

use super::{far::Far, *};

const SCRIPT: &str = include_str!("../../src/bring.sh");

/// Kits of the programs that these tests run, of this date, and the machine without them.
fn prepare(name: &str, date: &str) -> (Far, PathBuf) {
    let far = Far::new(name);
    let home = far.folder.as_ref().unwrap().folder.clone();
    let kits = home.join("kits");
    fs::create_dir(&kits).unwrap();
    let programs = home.join(".local/bin");
    let kit = kits.join("x86_64.tar.gz");
    let made =
        finish(Command::new("tar").arg("-czf").arg(&kit).arg("-C").arg(&programs).args(["sofya", "sofya-server"]));
    assert!(made.status.success());
    fs::copy(&kit, kits.join("aarch64.tar.gz")).unwrap();
    fs::remove_dir_all(programs).unwrap();
    let sum = finish(Command::new("sha256sum").arg(&kit)).stdout;
    let sum = String::from_utf8(sum).unwrap()[..64].to_owned();
    fs::write(kits.join("about"), format!("{date}\nx86_64 {sum}\naarch64 {sum}\n")).unwrap();
    (far, home)
}

fn install(far: &Far, home: &Path, shell: &str) -> Result<String, String> {
    let output = finish(far.command(shell, &["install"]).env("SOFYA_KITS", home.join("kits")));
    let [said, wrong] = [output.stdout, output.stderr].map(|said| String::from_utf8(said).unwrap().trim().to_owned());
    if output.status.success() { Ok(said) } else { Err(wrong) }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// What it says when it's there, without how to take it out again.
fn first_line(said: Result<String, String>) -> String {
    said.unwrap().lines().next().unwrap().to_owned()
}

/// Puts these scripts in the kits, in the place of what was there.
fn pack(home: &Path, programs: [&str; 2]) {
    let made = home.join("made");
    fs::create_dir(&made).unwrap();
    for (name, script) in ["sofya", "sofya-server"].into_iter().zip(programs) {
        fs::write(made.join(name), format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(made.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let kits = home.join("kits");
    let kit = kits.join("x86_64.tar.gz");
    let mut packed = Command::new("tar");
    packed.arg("-czf").arg(&kit).arg("-C").arg(&made).arg(".");
    assert!(finish(&mut packed).status.success());
    fs::copy(&kit, kits.join("aarch64.tar.gz")).unwrap();
    let sum = String::from_utf8(finish(Command::new("sha256sum").arg(&kit)).stdout).unwrap();
    let about = fs::read_to_string(kits.join("about")).unwrap();
    let before = about.lines().last().unwrap().split_once(' ').unwrap().1;
    fs::write(kits.join("about"), about.replace(before, &sum[..64])).unwrap();
}

/// All that's in the home of that machine, but for what the tests keep there.
fn left(home: &Path) -> Vec<String> {
    let found = finish(Command::new("find").arg(".").args(["-mindepth", "1"]).current_dir(home)).stdout;
    let own = |line: &&str| ["./kits", "./made", "./state", "./.zshrc"].iter().any(|own| line.starts_with(own));
    let mut left: Vec<_> = str::from_utf8(&found).unwrap().lines().filter(|line| !own(line)).map(Into::into).collect();
    left.sort();
    left
}

#[test]
fn a_machine_that_has_none_gets_it_and_keeps_the_newest() {
    let has_csh = finish(Command::new("which").arg("tcsh")).status.success();
    for shell in Far::new("bring-shells").hosts().into_iter().chain(has_csh.then_some("tcsh")) {
        let (far, home) = prepare(&format!("bring-{shell}"), "100");
        let (bin, about) = (home.join(".local/bin"), home.join("kits/about"));
        let there = format!(
            "{shell}: Sofya is there now, two programs in {}/.local/bin: sofya and sofya-server",
            home.display()
        );
        let said = install(&far, &home, shell).unwrap();
        assert!(said.starts_with(&there), "{said}");
        assert_eq!(names(&bin), ["sofya", "sofya-server"]);
        assert_eq!(far.run(shell, &["ls"]), Ok(String::new()));
        let same = format!("{shell}: this Sofya is there already, or a newer one");
        assert_eq!(first_line(install(&far, &home, shell)), same);
        let of = |date| fs::read_to_string(&about).unwrap().replacen("100", date, 1);
        let [older, newer] = ["99", "101"].map(of);
        fs::write(&about, older).unwrap();
        assert_eq!(first_line(install(&far, &home, shell)), same);
        fs::write(&about, newer).unwrap();
        assert_eq!(first_line(install(&far, &home, shell)), there);

        let removes = said.lines().last().unwrap().split_once(": ").unwrap().1;
        assert!(finish(Command::new(shell).args(["-c", removes]).env("HOME", &home)).status.success());
        assert!(left(&home).iter().all(|name| !name.contains("sofya")), "{:?}", left(&home));
    }
}

#[test]
fn what_arrives_by_half_or_does_not_run_there_leaves_nothing() {
    let (far, home) = prepare("bring-half", "100");
    let kits = home.join("kits");
    fs::remove_dir_all(home.join(".local")).unwrap();
    let whole = fs::read(kits.join("x86_64.tar.gz")).unwrap();
    for kind in ["x86_64", "aarch64"] {
        fs::write(kits.join(format!("{kind}.tar.gz")), &whole[..whole.len() / 2]).unwrap();
    }
    let refused = install(&far, &home, "bash").unwrap_err();
    assert!(refused.starts_with("Only a part of it arrived. Nothing changed there"), "{refused}");
    assert_eq!(left(&home), [""; 0]);

    pack(&home, ["echo sofya", "echo 'no such machine' >&2; exit 1"]);
    let refused = install(&far, &home, "bash").unwrap_err();
    assert!(refused.contains("no such machine. Nothing changed there"), "{refused}");
    assert_eq!(left(&home), [""; 0], "nor the folders that weren't there before");
}

/// Its user is asked nothing, and a home that isn't one is no place for it: root would have it in `/`.
#[test]
fn a_home_that_is_closed_or_is_none_gets_nothing() {
    let (far, home) = prepare("bring-closed", "100");
    let local = home.join(".local");
    fs::set_permissions(&local, fs::Permissions::from_mode(0o555)).unwrap();
    let refused = install(&far, &home, "bash").unwrap_err();
    assert!(refused.contains("can't write in"), "{refused}");
    assert_eq!(left(&home), ["./.local"]);
    fs::set_permissions(&local, fs::Permissions::from_mode(0o755)).unwrap();
    for home in ["", "/"] {
        let said = finish(Command::new("sh").args(["-c", SCRIPT]).env("HOME", home).stdin(Stdio::null())).stdout;
        let said = String::from_utf8(said).unwrap();
        assert!(said.split(' ').nth(3) == Some("homeless"), "{said}");
    }
}

/// The other end hears of it by the pipes that it has: the ssh ends first, and the words of the script have nobody to go to.
#[test]
fn a_link_that_is_cut_in_the_middle_leaves_nothing() {
    let (_far, home) = prepare("bring-cut", "100");
    fs::remove_dir_all(home.join(".local")).unwrap();
    let kit = fs::read(home.join("kits/x86_64.tar.gz")).unwrap();
    // The `sh` of Fedora is bash, which sees other arguments in a trap.
    let signals = [None, Some("-HUP"), Some("-PIPE"), Some("-TERM")];
    for (shell, signal) in ["sh", "bash"].into_iter().flat_map(|shell| signals.map(|signal| (shell, signal))) {
        let mut there = Command::new(shell);
        there.args(["-c", SCRIPT]).env("HOME", &home).stdin(Stdio::piped());
        let mut there = sofya_kernel::start(there.stdout(Stdio::piped()).stderr(Stdio::piped())).unwrap();
        let mut to = there.stdin.take().unwrap();
        writeln!(to, "100 {}", "a".repeat(64)).unwrap();
        to.write_all(&kit[..kit.len() / 2]).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while !left(&home).iter().any(|name| name.ends_with("/kit")) {
            assert!(Instant::now() < end, "it never began: {:?}", left(&home));
            thread::sleep(Duration::from_millis(5));
        }
        drop((there.stdout.take(), there.stderr.take()));
        if let Some(signal) = signal {
            assert!(finish(Command::new("kill").args([signal, &there.id().to_string()])).status.success());
        }
        drop(to);
        assert!(!there.wait().unwrap().success());
        assert_eq!(left(&home), [""; 0], "{shell} {signal:?}");
    }
}

#[test]
fn one_that_came_another_way_stays_as_it_is() {
    for program in ["sofya", "sofya-server"] {
        let (far, home) = prepare(&format!("bring-other-{program}"), "100");
        let own = home.join(".local/bin").join(program);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, "somebody's own").unwrap();
        let refused = install(&far, &home, "bash").unwrap_err();
        assert!(refused.contains("wasn't put there by this"), "{refused}");
        fs::remove_file(&own).unwrap();
        install(&far, &home, "bash").unwrap();
        fs::write(&own, "somebody's own").unwrap();
        let about = home.join("kits/about");
        fs::write(&about, fs::read_to_string(&about).unwrap().replacen("100", "101", 1)).unwrap();
        assert_eq!(install(&far, &home, "bash").unwrap_err(), refused, "though the one before was brought");
        assert_eq!(fs::read_to_string(&own).unwrap(), "somebody's own");
    }
}

/// The machine went down between one program and the other: what's there is still known, and older than what comes.
#[test]
fn an_update_that_was_cut_between_the_two_is_finished_by_the_next() {
    let (far, home) = prepare("bring-between", "100");
    install(&far, &home, "bash").unwrap();
    let (share, server) = (home.join(".local/share/sofya/brought"), home.join(".local/bin/sofya-server"));
    let before = fs::read_to_string(&share).unwrap();
    fs::write(&server, "the next one").unwrap();
    let sum = finish(Command::new("sh").arg("-c").arg(format!("cksum < '{}'", server.display()))).stdout;
    fs::write(&share, format!("{before}sofya-server {}", str::from_utf8(&sum).unwrap())).unwrap();
    let about = home.join("kits/about");
    fs::write(&about, fs::read_to_string(&about).unwrap().replacen("100", "101", 1)).unwrap();
    install(&far, &home, "bash").unwrap();
    assert_eq!(fs::read_to_string(&share).unwrap(), before.replacen("100", "101", 1));
    assert!(fs::metadata(&server).unwrap().len() > 1000);
}

#[test]
fn only_the_whole_word_puts_anything_on_a_machine() {
    let (far, home) = prepare("bring-word", "100");
    for word in ["i", "in", "instal"] {
        let output = finish(far.command("bash", &[word]).env("SOFYA_KITS", home.join("kits")));
        assert_eq!(output.status.code(), Some(2), "{word}");
        assert!(str::from_utf8(&output.stderr).unwrap().contains("write all of it"), "{word}");
    }
    let output = finish(far.command("bash", &["install", "--help"]).env("SOFYA_KITS", home.join("kits")));
    assert!(output.status.success() && str::from_utf8(&output.stdout).unwrap().contains("install"));
    assert_eq!(names(&home.join(".local/bin")), [""; 0]);
}

/// What comes in for the script: a kit of this date, with programs that say so.
fn stream(home: &Path, date: u32) -> Vec<u8> {
    let _ = fs::remove_dir_all(home.join("made"));
    let says = format!("echo of {date}");
    pack(home, [&says, &says]);
    let kit = fs::read(home.join("kits/x86_64.tar.gz")).unwrap();
    let about = fs::read_to_string(home.join("kits/about")).unwrap();
    let sum = about.lines().last().unwrap().split_once(' ').unwrap().1;
    [format!("{date} {sum}\n").as_bytes(), &kit].concat()
}

/// Runs the script with all of that, and a `mv` that does this first.
fn run(home: &Path, stream: &[u8], moves: &str) -> Child {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let own = home.join("state").join(format!("bin-{}", RUNS.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(&own).unwrap();
    let turn = sofya_kernel::alone();
    fs::write(own.join("mv"), format!("#!/bin/sh\n{moves}\nPATH=/usr/bin:/bin exec mv \"$@\"\n")).unwrap();
    drop(turn);
    fs::set_permissions(own.join("mv"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut there = Command::new("sh");
    there.args(["-c", SCRIPT]).env("HOME", home).env("PATH", format!("{}:/usr/bin:/bin", own.display()));
    there.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut there = sofya_kernel::start(&mut there).unwrap();
    there.stdin.take().unwrap().write_all(stream).unwrap();
    there
}

/// The date of both programs, when they and what is written of them are of the same one.
fn date_there(home: &Path) -> String {
    let brought = fs::read_to_string(home.join(".local/share/sofya/brought")).unwrap();
    let date = brought.lines().next().unwrap().to_owned();
    for program in ["sofya", "sofya-server"] {
        let said = finish(&mut Command::new(home.join(".local/bin").join(program))).stdout;
        assert_eq!(str::from_utf8(&said).unwrap(), format!("of {date}\n"), "{program}");
    }
    let looks = finish(Command::new("sh").args(["-c", SCRIPT]).env("HOME", home).stdin(Stdio::null())).stdout;
    assert_eq!(str::from_utf8(&looks).unwrap().split(' ').nth(3), Some(&*date), "it knows them for its own");
    date
}

/// As from two apps, of which one is older. Whichever begins to put it in its place first, the other comes in the middle of that.
#[test]
fn of_two_that_come_at_once_the_newer_stays() {
    let (_far, home) = prepare("bring-two", "100");
    let streams = [100, 150, 200].map(|date| stream(&home, date));
    let [before, older, newer] = &streams;
    let moving = home.join("state/moving");
    let slow = format!("echo >> {}; sleep 0.3", moving.display());
    for (first, second) in [(older, newer), (newer, older), (newer, newer)] {
        for is_update in [false, true] {
            fs::remove_dir_all(home.join(".local")).unwrap();
            let _ = fs::remove_file(&moving);
            if is_update {
                assert!(run(&home, before, "").wait().unwrap().success());
            }
            let first = run(&home, first, &slow);
            let end = Instant::now() + PATIENCE;
            while !moving.exists() {
                assert!(Instant::now() < end, "it never got so far");
                thread::sleep(Duration::from_millis(5));
            }
            let second = run(&home, second, "sleep 0.1");
            for one in [first, second] {
                let left = one.wait_with_output().unwrap();
                assert!(left.status.success(), "{}", String::from_utf8_lossy(&left.stderr));
            }
            assert_eq!(date_there(&home), "200");
            assert_eq!(names(&home.join(".local/bin")), ["sofya", "sofya-server"]);
        }
    }
}

/// What went wrong in the middle of an update is said as it is, and the next one ends it.
#[test]
fn an_update_that_fails_in_the_middle_says_so() {
    let (_far, home) = prepare("bring-middle", "100");
    let [before, after] = [100, 200].map(|date| stream(&home, date));
    let count = home.join("state/count");
    for (fails, nothing_changed) in [(1, true), (2, false), (3, false)] {
        fs::remove_dir_all(home.join(".local")).unwrap();
        let _ = fs::remove_file(&count);
        assert!(run(&home, &before, "").wait().unwrap().success());
        let moves =
            format!("echo >> {0}; [ $(wc -l < {0}) != {fails} ] || {{ echo 'no way' >&2; exit 1; }}", count.display());
        let left = run(&home, &after, &moves).wait_with_output().unwrap();
        let said = String::from_utf8(left.stderr).unwrap();
        assert!(!left.status.success() && said.starts_with("no way. "), "{said}");
        assert_eq!(said.contains("Nothing changed there"), nothing_changed, "{fails}: {said}");
        assert!(run(&home, &after, "").wait().unwrap().success());
        assert_eq!(date_there(&home), "200");
    }
}
