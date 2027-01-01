//! `sofya --version --verbose`, which somebody pastes in a public bug report without reading it first.

use std::{fs, os::unix::fs::PermissionsExt as _};

use sofya_wire::VERSIONS;

use super::*;

/// What must never be in a report.
fn check_private(home: &Home, said: &str) {
    assert!(!said.contains('/') && !said.contains('~'), "a path:\n{said}");
    let folder = home.folder.file_name().unwrap().to_str().unwrap();
    assert!(!said.contains(folder) && !said.contains("zaphod"), "a folder or a planted name:\n{said}");
    let machine = rustix::system::uname().nodename().to_string_lossy().into_owned();
    let user = env::var("USER").unwrap_or_default();
    let words: Vec<_> = said.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '-').collect();
    for name in [machine.split('.').next().unwrap(), &user] {
        assert!(name.is_empty() || !words.contains(&name), "the name {name}:\n{said}");
    }
    assert!(machine.is_empty() || !said.contains(&machine), "the machine's name:\n{said}");
}

/// The report, with every variable that a name could come from planted with one.
fn report(home: &Home) -> String {
    let mut command = home.command(None, &["--version", "--verbose"]);
    for name in ["USER", "LOGNAME", "HOSTNAME", "XDG_CURRENT_DESKTOP", "SSH_CONNECTION"] {
        command.env(name, "zaphod");
    }
    let Output { status, stdout, stderr } = finish(&mut command);
    let [said, wrong] = [stdout, stderr].map(|said| String::from_utf8(said).unwrap());
    assert!(status.success() && wrong.is_empty(), "{status}: {wrong}");
    check_private(home, &said);
    said
}

#[test]
fn a_bug_report_says_which_build_each_part_is_and_nothing_private() {
    let home = Home::new("report");
    let said = report(&home);
    let version = env!("CARGO_PKG_VERSION");
    let wire = format!("{}-{}", VERSIONS.start(), VERSIONS.end());
    let first = home.run(&["--version"]).unwrap();
    assert_eq!(said.lines().next(), Some(first.as_str()), "the first line is that of --version");
    for line in [format!("server: {version}"), format!("wire: {wire}"), "running: no server".into()] {
        assert!(said.contains(&line), "{line} in:\n{said}");
    }
    assert!(said.contains("\nlibghostty-vt: ") && said.contains("\nsystem: "), "{said}");
}

#[test]
fn a_bug_report_tells_a_server_of_another_build_from_this_one() {
    let home = Home::new("report-mixed");
    for name in ["one", "two", "three"] {
        home.run(&["new-session", "-d", "-s", name, "sleep 60"]).unwrap();
    }
    let panes = home.panes();
    home.until("servers", || panes.iter().all(|pane| home.list.server_build(pane.number).is_some()));
    let said = report(&home);
    assert!(said.contains("running: 3 windows with server "), "{said}");
    assert!(!said.contains("another build"), "{said}");

    // As a server of a later version would leave its file, and one of before this.
    let lock = |pane: &Pane| home.list.place(pane.number).lock;
    let process = |pane: &Pane| home.list.process(pane.number).unwrap().unwrap();
    let newer = format!("{} 1 900\n9.9.9 2.0.0 abc1234", process(&panes[0]));
    fs::write(lock(&panes[0]), newer).unwrap();
    fs::write(lock(&panes[1]), format!("{} 800 900", process(&panes[1]))).unwrap();
    let said = report(&home);
    for line in [
        "running: 1 window with server 9.9.9 (abc1234), libghostty-vt 2.0.0, wire 1-900, another build than this sofya",
        "running: 1 window with a server that didn't say its version, wire 800-900, none of which this one speaks",
        "running: 1 window with server ",
    ] {
        assert!(said.contains(line), "{line} in:\n{said}");
    }
}

#[test]
fn a_list_that_cant_be_read_says_so_without_its_path() {
    let home = Home::new("report-shut");
    fs::set_permissions(&home.folder, fs::Permissions::from_mode(0o755)).unwrap();
    let said = report(&home);
    fs::set_permissions(&home.folder, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(said.contains("running: can't be read"), "{said}");
}
