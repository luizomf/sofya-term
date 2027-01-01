//! A machine without Sofya: the app offers to install it there, and goes on.

use std::os::unix::fs::PermissionsExt as _;

use super::{
    far::{Machine, far, until},
    late::Held,
    *,
};

/// Twice the time that a machine has to answer, since ours may be busy.
const LONGEST: Duration = Duration::from_secs(60);

/// With a machine that says it runs Linux, and has no Sofya. What the app installs is the program of these tests.
pub fn open(name: &str) -> (App, Machine) {
    let (mut app, mut machines) = App::with_machines(name, &["box"]);
    let kits = app.folder.join("kits");
    let bin = app.folder.join("far/bin");
    fs::create_dir(&kits).unwrap();
    for (program, line) in [
        (
            "uname",
            "case $1 in -s) echo Linux ;; -m) echo x86_64 ;; -n) echo box.example ;; *) exec /usr/bin/uname \"$@\" ;; esac",
        ),
        ("id", "case $1 in -un) echo me ;; *) exec /usr/bin/id \"$@\" ;; esac"),
        ("sha256sum", "exec /usr/bin/shasum -a 256 \"$@\""),
        ("timeout", "shift; exec \"$@\""),
    ] {
        let turn = sofya_kernel::alone();
        fs::write(bin.join(program), format!("#!/bin/sh\n{line}\n")).unwrap();
        drop(turn);
        fs::set_permissions(bin.join(program), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let there = machines.remove(0);
    let programs = there.home().join(".local/bin");
    let made = app.folder.join("made");
    fs::create_dir(&made).unwrap();
    for program in ["sofya", "sofya-server"] {
        fs::remove_file(programs.join(program)).unwrap();
        let real = PathBuf::from(SOFYA).with_file_name(program);
        let turn = sofya_kernel::alone();
        fs::write(made.join(program), format!("#!/bin/sh\nexec {} \"$@\"\n", real.display())).unwrap();
        drop(turn);
        fs::set_permissions(made.join(program), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let kit = kits.join("x86_64.tar.gz");
    let mut packs = Command::new("tar");
    packs.arg("-czf").arg(&kit).arg("-C").arg(&made).args(["sofya", "sofya-server"]);
    assert!(sofya_kernel::output(&mut packs).unwrap().status.success());
    let sum = sofya_kernel::output(Command::new("shasum").args(["-a", "256"]).arg(&kit)).unwrap().stdout;
    let sum = String::from_utf8(sum).unwrap();
    fs::write(kits.join("about"), format!("100\nx86_64 {}\n", &sum[..64])).unwrap();
    app.until_panes("it opens", &[1]);
    app.until_the_shell_answers();
    (app, there)
}

impl App {
    pub(super) fn says_yes(&self, yes: bool) {
        let leave = self.folder.join("leave");
        if yes {
            fs::write(leave, "").unwrap();
        } else {
            let _ = fs::remove_file(leave); // there may be none
        }
        let _ = fs::remove_file(self.folder.join("asked"));
    }

    pub(super) fn until_asked(&self) {
        let asked = || fs::read_to_string(self.folder.join("asked")).unwrap_or_default();
        let shows = || {
            let mut line = Command::new(SOFYA);
            line.args(["capture-pane", "-p", "-t", "%1"]).env("SOFYA_STATE_DIR", &self.folder);
            format!("{}\n{}", asked(), String::from_utf8_lossy(&sofya_kernel::output(&mut line).unwrap().stdout))
        };
        until("it asks", || asked() == "Put Sofya on box?", shows);
    }

    pub(super) fn ssh_to(&mut self, there: &Machine) {
        let machines = self.folder.join("far");
        self.say(&format!("text FAR={0} {0}/bin/ssh box", machines.display()));
        assert_eq!(self.place(), there.home());
    }
}

fn has_it(there: &Machine) -> bool {
    there.home().join(".local/bin/sofya").exists()
}

#[test]
fn sofya_in_an_ssh_to_a_machine_that_has_none_puts_it_there_with_a_yes_and_goes_on() {
    let (mut app, there) = open("bring");
    app.ssh_to(&there);
    app.says_yes(false);
    app.say("text sofya");
    app.until_asked();
    assert_eq!(
        fs::read_to_string(app.folder.join("enter")).unwrap(),
        "Cancel",
        "an Enter that was for the shell is a no"
    );
    assert_eq!(app.place(), there.home(), "with a no it's still the ssh");
    assert_eq!((app.panes(), has_it(&there)), (vec![1], false));

    app.says_yes(true);
    app.say("text sofya");
    app.until_asked();
    app.until_panes("the tab is of that machine", &[far(1, 1)]);
    assert_eq!(app.place(), there.home());
    assert!(has_it(&there));
    let left = fs::read_dir(there.home().join(".local/bin")).unwrap().count();
    assert_eq!(left, 2, "nothing else is left there");
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_panes("and the ssh is behind it", &[1]);
    assert_eq!(app.place(), there.home());

    // A newer app installs its own version when it goes there, and asks nothing.
    let brought = there.home().join(".local/share/sofya/brought");
    let old = fs::read_to_string(&brought).unwrap();
    assert!(old.starts_with("100\n"), "{old}");
    fs::write(&brought, old.replacen("100", "50", 1)).unwrap();
    app.says_yes(false);
    app.quit(); // which asks something else
    let _ = fs::remove_file(app.folder.join("asked"));
    app.process = App::start(&app.folder);
    app.until_the_shell_answers();
    app.say(&format!("text {SOFYA} --host box"));
    until(
        "the newer one is there",
        || fs::read_to_string(&brought).unwrap() == old,
        || fs::read_to_string(&brought).unwrap(),
    );
    assert!(!app.folder.join("asked").exists());
}

#[test]
fn a_machine_by_its_name_gets_it_too_and_what_is_only_printed_brings_nothing() {
    let (mut app, there) = open("bring-host");
    app.says_yes(true);
    app.ssh_to(&there);
    app.say("text echo 'sh: sofya: command not found'");
    app.say("text # sofya");
    assert_eq!(app.place(), there.home());
    thread::sleep(Duration::from_millis(500));
    assert_eq!((app.panes(), app.folder.join("asked").exists(), has_it(&there)), (vec![1], false, false));
    app.say("text exit");
    assert_eq!(app.place(), app.folder);

    app.say(&format!("text {SOFYA} --host box"));
    app.until_asked();
    app.until_panes("a tab there", &[1, far(1, 1)]);
    assert_eq!(app.place(), there.home());
}

/// As at the prompt of a container there, of another user or of one more ssh: the app can't reach the place where the
/// name was typed.
#[test]
fn a_prompt_of_another_machine_brings_no_question_about_this_one() {
    let (mut app, there) = open("bring-prompt");
    app.says_yes(true);
    app.ssh_to(&there);
    for prompt in ["me@3f2a9c1d0b7e:/# ", "root@box:~# "] {
        app.say(&format!("text PS1='{prompt}'"));
        assert_eq!(app.place(), there.home());
        app.say("text sofya");
        thread::sleep(Duration::from_secs(2));
        assert_eq!(app.place(), there.home());
        let asked = app.folder.join("asked").exists();
        assert_eq!((app.panes(), asked, has_it(&there)), (vec![1], false, false), "{prompt}");
    }

    app.say("text PS1='me@box:~$ '");
    assert_eq!(app.place(), there.home());
    app.say("text sofya");
    app.until_asked();
    app.until_panes("that's this one", &[far(1, 1)]);

    // Nor does the tab go there once the machine has Sofya.
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_panes("and the ssh is behind it", &[1]);
    app.say("text PATH=/usr/bin:/bin PS1='root@3f2a9c1d0b7e:/# '");
    assert_eq!(app.place(), there.home());
    app.say("text sofya");
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.panes(), [1]);
    app.say("text PS1='me@box:~$ '");
    assert_eq!(app.place(), there.home());
    app.say("text sofya");
    app.until_panes("but from where it isn't in the PATH", &[far(1, 1)]);
}

/// Prints what `sofya` prints when it waits for the window, but with no word in it, from a machine that had a tab
/// before.
#[test]
fn a_machine_that_was_visited_and_has_none_any_more_prints_its_way_to_no_question() {
    let (mut app, there) = open("bring-print");
    app.says_yes(true);
    app.ssh_to(&there);
    app.say("text sofya");
    app.until_asked();
    app.until_panes("the tab is of that machine", &[far(1, 1)]);
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_panes("and the ssh is behind it", &[1]);
    fs::remove_file(there.home().join(".local/bin/sofya")).unwrap();
    app.says_yes(true);
    app.say("text printf '\\033]7501;state=clear:id=%s/come/\\007' sofya; echo 'sh: sofya: not found'");
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.place(), there.home());
    assert_eq!((app.panes(), app.folder.join("asked").exists(), has_it(&there)), (vec![1], false, false));
}

#[test]
fn a_machine_that_never_says_what_it_is_leaves_the_next_sofya_its_question() {
    let (mut app, there) = open("bring-hung");
    app.ssh_to(&there);
    let id = app.folder.join("far/bin/id");
    let honest = fs::read_to_string(&id).unwrap();
    let turn = sofya_kernel::alone();
    fs::write(&id, "#!/bin/sh\nexec sleep 100\n").unwrap();
    drop(turn);
    app.says_yes(true);
    app.say("text sofya");
    thread::sleep(Duration::from_secs(1));
    let turn = sofya_kernel::alone();
    fs::write(&id, honest).unwrap();
    drop(turn);
    let (asked, end) = (app.folder.join("asked"), Instant::now() + LONGEST);
    while !asked.exists() {
        assert!(Instant::now() < end, "it still waits for the first one");
        app.say("text sofya");
        thread::sleep(Duration::from_secs(2));
    }
    app.until_panes("the tab is of that machine", &[far(1, 1)]);
}

#[test]
fn whoever_goes_to_a_machine_that_never_answers_hears_of_it() {
    let (mut app, machines) = App::with_machines("bring-silent", &["box"]);
    let sofya = machines[0].home().join(".local/bin/sofya");
    fs::remove_file(&sofya).unwrap();
    let turn = sofya_kernel::alone();
    fs::write(&sofya, "#!/bin/sh\nexec sleep 100\n").unwrap();
    drop(turn);
    fs::set_permissions(&sofya, fs::Permissions::from_mode(0o755)).unwrap();
    app.until_panes("it opens", &[1]);
    app.until_the_shell_answers();
    let said = app.folder.join("said");
    app.say(&format!("text {SOFYA} --host box 2> {0}.part; mv {0}.part {0}", said.display()));
    let end = Instant::now() + LONGEST;
    while !said.exists() {
        assert!(Instant::now() < end, "nobody said anything");
        thread::sleep(Duration::from_millis(200));
    }
    let said = fs::read_to_string(said).unwrap();
    assert!(said.contains("took too long to answer"), "{said}");
    assert_eq!(app.panes(), [1]);
}

/// Makes this program of the machine wait until the returned file exists.
fn hold(app: &App, program: &str) -> PathBuf {
    let (file, go) = (app.folder.join("far/bin").join(program), app.folder.join("go"));
    let line = fs::read_to_string(&file).unwrap().replacen("#!/bin/sh\n", "", 1);
    let turn = sofya_kernel::alone();
    fs::write(&file, format!("#!/bin/sh\n{}\n{line}", late::until_there_is(&go))).unwrap();
    drop(turn);
    go
}

/// Either would take the end of the line.
#[test]
fn a_question_and_a_tab_that_come_late_leave_a_line_whole() {
    let (mut app, there) = open("bring-late");
    app.ssh_to(&there);
    let ran = || fs::read_to_string(there.home().join("ran")).unwrap_or_default();
    let called = app.folder.join("called");
    let called = || fs::read_to_string(&called).unwrap_or_default();
    let go = hold(&app, "id");
    app.say("text sofya");
    app.say("keys echo one");
    thread::sleep(Duration::from_secs(1));
    fs::write(&go, "").unwrap();
    until("it says so elsewhere", || called().contains("There's no Sofya on box"), called);
    assert!(!app.folder.join("asked").exists());
    app.say("text  and two > ran");
    until("a line of the ssh", || ran() == "one and two\n", ran);

    fs::remove_file(there.home().join("ran")).unwrap();
    app.says_yes(true);
    app.say("text sofya");
    fs::remove_file(&go).unwrap();
    hold(&app, "sha256sum");
    fs::write(&go, "").unwrap();
    app.until_asked();
    fs::remove_file(&go).unwrap();
    app.say("keys echo one");
    thread::sleep(Duration::from_secs(1));
    fs::write(&go, "").unwrap();
    app.until_panes("a tab beside it", &[1, far(1, 1)]);
    app.say("text  and two > ran");
    until("the same", || ran() == "one and two\n", ran);
    assert_eq!(app.shown(), Some(1));
}

/// In the window itself, since a box would come up over whatever its user does next, in any app, even after this one
/// quits.
#[test]
fn what_goes_wrong_after_the_yes_is_said_with_no_box() {
    let (mut app, there) = open("bring-wrong");
    install_app(&app.folder);
    app.open_again();
    app.until_the_shell_answers();
    app.ssh_to(&there);
    let turn = sofya_kernel::alone();
    fs::write(app.folder.join("far/bin/sha256sum"), "#!/bin/sh\necho 'no room left'\n").unwrap();
    drop(turn);
    let go = hold(&app, "sha256sum"); // or it may go wrong before they type
    for goes_on in [false, true] {
        app.says_yes(true);
        app.hear_labels();
        app.say("text sofya");
        app.until_asked();
        if goes_on {
            app.say("keys echo"); // in the middle of a line, they may look elsewhere
        }
        app.until_it_says("Sofya is on its way to box");
        fs::write(&go, "").unwrap();
        let told = || fs::read_to_string(app.folder.join("called")).unwrap_or_default();
        let boxes = || fs::read_to_string(app.folder.join("boxes")).unwrap_or_default();
        app.until_it_says("This tab stays where it is. box: Only a part of it arrived");
        if goes_on {
            until("it says so elsewhere too", || told().contains("What you asked for didn't come"), told);
        }
        thread::sleep(Duration::from_secs(1)); // for what must not come
        assert_eq!((boxes(), has_it(&there)), (String::new(), false));
        assert_eq!(told().contains("What you asked for didn't come"), goes_on, "{}", told());
        assert!(!told().contains("This tab"), "whoever reads it may be in another: {}", told());
        assert_eq!(app.panes(), [1]);
        fs::remove_file(&go).unwrap();
    }
}

#[test]
fn a_tab_that_was_closed_after_the_yes_does_not_come_back() {
    for others in [true, false] {
        let (mut app, there) = open("bring-closed");
        if others {
            app.press("17 t", "command");
            app.until_panes("another tab", &[1, 2]);
            app.press("18 1", "command");
            until("the first shows", || app.shown() == Some(1), || format!("{:?}", app.shown()));
        }
        app.ssh_to(&there);
        app.says_yes(true);
        let go = hold(&app, "sha256sum");
        app.say("text sofya");
        app.until_asked();
        app.press("13 w", "command");
        let left: &[u64] = if others { &[2] } else { &[] };
        until("the tab is closed", || app.panes() == left, || format!("{:?}", app.panes()));
        fs::write(&go, "").unwrap();
        until("it's there all the same", || has_it(&there), || "it isn't".into());
        if others {
            thread::sleep(Duration::from_secs(3));
            assert_eq!(app.panes(), left);
        } else {
            app.until_it_left();
        }
        assert!(there.numbers().is_empty(), "and nothing runs there");
    }
}

/// The machine has just heard of the tab, and began a pane for it.
#[test]
fn a_window_that_began_for_a_closed_tab_ends() {
    let (mut app, there) = open("bring-begun");
    app.press("17 t", "command");
    app.until_panes("another tab", &[1, 2]);
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.ssh_to(&there);
    app.says_yes(true);
    app.say("text sofya");
    app.until_asked();
    app.until_panes("the tab is of that machine", &[far(1, 1), 2]);
    app.press("19 2", "command");
    app.until_the_shell_answers();
    app.ssh_to(&there);
    app.say("text PATH=/usr/bin:/bin");
    let held = Held::new(&app);
    app.say("text sofya");
    thread::sleep(Duration::from_secs(2));
    app.press("13 w", "command");
    app.until_panes("the tab is closed", &[far(1, 1)]);
    drop(held);
    thread::sleep(Duration::from_secs(3));
    assert_eq!(app.panes(), [far(1, 1)]);
    there.until_numbers("what began for it is over", &[1]);
}

/// Only a pane that began for that tab may end. This one was there before, though it has nothing that would keep it: it
/// waits at a prompt, with no name and no tab.
#[test]
fn a_window_that_was_there_before_stays_though_the_tab_that_asked_for_it_was_closed() {
    let (mut app, there) = open("bring-last");
    app.press("17 t", "command");
    app.until_panes("another tab", &[1, 2]);
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.ssh_to(&there);
    app.says_yes(true);
    app.say("text sofya");
    app.until_asked();
    app.until_panes("the tab is of that machine", &[far(1, 1), 2]);
    app.press("17 t", "command");
    app.until_panes("one more of it, which goes on", &[far(1, 1), far(1, 2), 2]);
    app.press("18 1", "command");
    until("the first shows again", || app.shown() == Some(far(1, 1)), || format!("{:?}", app.shown()));
    app.say("text until [ -e over ]; do sleep 0.1; done");
    until("it's busy", || !there.list.is_idle_plain(1), String::new);
    thread::sleep(Duration::from_secs(4)); // a new one would end with its tab as soon as its shell waits
    app.press("13 w", "command");
    app.until_panes("it runs with no tab", &[far(1, 2), 2]);

    app.press("19 2", "command");
    app.until_the_shell_answers();
    app.ssh_to(&there);
    let held = Held::new(&app);
    app.say("text sofya");
    thread::sleep(Duration::from_secs(2));
    fs::write(there.home().join("over"), "").unwrap();
    until("it could end", || there.list.is_idle_plain(1) && there.list.may_end(1).unwrap(), String::new);
    app.press("13 w", "command");
    app.until_panes("the tab is closed", &[far(1, 2)]);
    drop(held);
    thread::sleep(Duration::from_secs(3));
    assert_eq!((app.panes(), there.numbers()), (vec![far(1, 2)], vec![1, 2]));
}
