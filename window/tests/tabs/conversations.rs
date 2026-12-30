//! What was said to an agent is there after the Mac started again, one Enter away in the window where it was, and nothing
//! runs before that.

use std::os::unix::fs::PermissionsExt as _;

use rustix::process::{Pid, Signal, kill_process};

use super::{
    far::{far, until},
    *,
};

/// The program that stands for the agent, which writes down how often it began.
fn agent(home: &Path) -> PathBuf {
    let claude = home.join("claude");
    let turn = sofya_kernel::alone();
    fs::write(&claude, include_str!("../../../server/tests/commands/claude.sh")).unwrap();
    drop(turn);
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    claude
}

/// What a window shows, in the list that is in this folder.
fn screen(state: &Path, pane: u32) -> String {
    let mut sofya = Command::new(SOFYA);
    sofya.args(["capture-pane", "-t", &format!("%{pane}")]).env("SOFYA_STATE_DIR", state).env("SOFYA_LIST", state);
    sofya.env_remove("SOFYA_PANE").env("DYLD_INSERT_LIBRARIES", hide()).stdin(Stdio::null()).stderr(Stdio::null());
    String::from_utf8(sofya_kernel::output(&mut sofya).unwrap().stdout).unwrap()
}

fn until_seen(state: &Path, pane: u32, text: &str) {
    until(text, || screen(state, pane).contains(text), || screen(state, pane));
}

fn end(process: u32, signal: Signal) {
    kill_process(Pid::from_raw(process.try_into().unwrap()).unwrap(), signal).unwrap();
}

/// As a Mac that is turned off: first the programs and then the servers.
fn turn_off(list: &List) {
    let servers: Vec<_> = list.read().unwrap().iter().filter_map(|pane| list.process(pane.number).unwrap()).collect();
    for server in &servers {
        let shell = sofya_kernel::child(*server).unwrap().unwrap();
        let front = sofya_kernel::foreground(shell).unwrap();
        if front != shell {
            end(front, Signal::TERM);
        }
    }
    thread::sleep(Duration::from_millis(200));
    for server in servers {
        end(server, Signal::TERM);
    }
    until(
        "they're gone",
        || list.read().unwrap().iter().all(|pane| list.process(pane.number).unwrap().is_none()),
        String::new,
    );
}

impl App {
    fn converse(&mut self, state: &Path, pane: u32, agent: &Path) {
        self.say(&format!("text {} --effort high", agent.display()));
        until_seen(state, pane, "claude is here");
        self.say("text hello");
        until_seen(state, pane, "answer to hello");
    }

    fn wrote_down(&self, pane: u32) {
        until("it's written down", || self.list.conversation(pane).is_some(), String::new);
    }
}

#[test]
fn each_is_where_it_was_after_the_mac_starts_again() {
    let mut app = App::open("back");
    let claude = agent(&app.folder.join("home"));
    let started = app.folder.join("home/started");
    let runs = || fs::read_to_string(&started).unwrap().lines().count();
    let state = app.folder.clone();
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.converse(&state, 1, &claude);
    app.open_tab();
    app.until_panes("a second tab", &[1, 2]);
    app.until_the_shell_answers();
    app.converse(&state, 2, &claude);
    app.wrote_down(1);
    app.wrote_down(2);

    app.process.kill().unwrap();
    app.process.wait().unwrap();
    turn_off(&app.list);
    app.process = App::start(&app.folder);
    until_seen(&state, 2, "claude --effort high --resume ");
    assert_eq!(app.servers()[0], None, "nobody went there yet");
    app.press("18 1", "command");
    until_seen(&state, 1, "claude --effort high --resume ");
    assert_eq!(runs(), 2, "nobody pressed Enter");

    // Closed as it is, and brought back.
    app.close_tab();
    app.until_panes("closed", &[2]);
    app.reopen_tab();
    app.until_panes("and back", &[1, 2]);
    until_seen(&state, 1, "claude --effort high --resume ");
}

/// Its server may be from before there was such a thing, and then the app or the command does it, as the shell ends.
#[test]
fn one_that_its_server_says_nothing_of_is_written_down_as_it_ends() {
    let mut app = App::open("older");
    let home = app.folder.join("home");
    let claude = agent(&home);
    let state = app.folder.clone();
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.converse(&state, 1, &claude);
    app.wrote_down(1);
    let forget = |app: &App| {
        thread::sleep(Duration::from_millis(1500)); // it writes nothing more by itself, with nothing new
        app.list.edit(1, |pane| pane.conversation = None).unwrap();
    };
    forget(&app);
    fs::write(app.folder.join("leave"), "").unwrap();
    app.quit();
    app.wrote_down(1);
    forget(&app);
    let mut sofya = Command::new(SOFYA);
    sofya.args(["sleep-window", "-t", "%1"]).env("SOFYA_STATE_DIR", &state).env("SOFYA_LIST", &state).env("HOME", home);
    assert!(sofya_kernel::output(sofya.env("DYLD_INSERT_LIBRARIES", hide())).unwrap().status.success());
    app.wrote_down(1);
}

/// All of it happens on that machine, whose window this one only shows.
#[test]
fn so_is_one_on_another_machine() {
    let (mut app, machines) = App::with_machines("there", &["box"]);
    let there = &machines[0];
    let state = there.home().with_file_name("state");
    let claude = agent(&there.home());
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    app.converse(&state, 1, &claude);
    until("it's written down", || there.list.conversation(1).is_some(), String::new);
    app.process.kill().unwrap();
    app.process.wait().unwrap();
    turn_off(&there.list);
    app.process = App::start(&app.folder);
    // One that sleeps there says so, and an Enter wakes it.
    let end = Instant::now() + PATIENCE;
    while there.list.process(1).unwrap().is_none() {
        assert!(Instant::now() < end, "it sleeps on");
        app.press("36 enter", "");
        thread::sleep(Duration::from_millis(500));
    }
    until_seen(&state, 1, "claude --effort high --resume ");
    app.until_panes("it's in its tab", &[1, far(1, 1)]);
}
