//! `sofya` typed at the end of an ssh, in each way that two or three machines may be around it. As in far.rs a machine is a
//! folder here.

use super::{
    far::{Machine, far, until},
    *,
};

impl App {
    /// An ssh by hand, in the shell that has the keyboard, until the shell at its end answers.
    pub(super) fn ssh(&mut self, name: &str, home: &Path) {
        let machines = self.folder.join("far");
        self.say(&format!("text FAR={0} {0}/bin/ssh {name}", machines.display()));
        assert_eq!(self.place(), home);
    }

    /// Those of this machine that show in a list, and all that there are.
    pub(super) fn seen(&self) -> [Vec<u32>; 2] {
        let mut panes = self.list.read().unwrap();
        panes.sort_unstable_by_key(|pane| pane.number);
        let seen = panes.iter().filter(|pane| !pane.covered).map(|pane| pane.number).collect();
        [seen, panes.iter().map(|pane| pane.number).collect()]
    }

    fn until_seen(&self, what: &str, seen: &[u32], all: &[u32]) {
        until(what, || self.seen() == [seen, all], || format!("{:?}", self.seen()));
    }

    /// What a command prints for whoever is at this machine.
    fn printed(&self, command: &str) -> String {
        let mut sofya = Command::new(SOFYA);
        sofya.arg(command).env("SOFYA_STATE_DIR", &self.folder).env_remove("SOFYA_PANE");
        String::from_utf8(sofya_kernel::output(&mut sofya).unwrap().stdout).unwrap()
    }
}

/// Where somebody was last.
fn last_of(list: &List) -> u32 {
    list.read().unwrap().iter().max_by_key(|pane| pane.visited).unwrap().number
}

pub fn begin(name: &str, machines: &[&str]) -> (App, Vec<Machine>, String, PathBuf) {
    let (mut app, machines) = App::with_machines(name, machines);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    let home = app.folder.join("home");
    (app, machines, here, home)
}

#[test]
fn sofya_in_an_ssh_makes_its_tab_one_of_that_machine_and_its_prompt_is_there_on_the_way_back() {
    let (mut app, machines, here, _) = begin("come", &["box"]);
    let there = &machines[0];
    let home = App::there(1, "home");
    let deep = App::there(1, "deep");
    app.ssh("box", &there.home());
    app.say("text mkdir -p deep; cd deep; sofya");
    app.until_tabs("the tab is of that machine, and there's one", &[&deep]);
    assert_eq!(app.place(), there.home().join("deep"), "where it was typed");
    there.until_awake("a new window", &[1]);
    app.until_seen("the one with the ssh is out of sight", &[], &[1]);
    assert_eq!(app.printed("ls"), "");

    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_tabs("back", &[&here]);
    app.until_seen("where it was", &[1], &[1]);
    app.say("text cd ..");
    assert_eq!(app.place(), there.home(), "at the prompt of the ssh");

    app.say("text sofya");
    app.until_tabs("and there again", &[&deep]);
    app.until_seen("out of sight", &[], &[1]);
    there.until_awake("in the same window", &[1]);
    app.open_tab();
    let other = App::there(1, "deep-2");
    app.until_tabs("a second tab there", &[&deep, &other]);
    app.close_tab();
    app.until_tabs("closed", &[&deep]);

    // A name typed there goes to it in this tab too.
    app.type_in("new -s garden -c /usr");
    let garden = App::there(1, "garden");
    app.until_tabs("a session that somebody made there", &[&garden]);
    assert_eq!(app.place(), Path::new("/usr"));
    let said = there.home().join("said");
    app.say(&format!("text {SOFYA} --host cave 2> {}", said.display()));
    let read = || fs::read_to_string(&said).unwrap_or_default();
    until("its app, if it has one, isn't here", || read().ends_with('\n'), read);
    assert_eq!(
        read(),
        "sofya: this window shows somewhere else, and not in the app here: go to cave with ssh, and type sofya there\n"
    );
    app.type_in("attach -t deep");
    app.until_tabs("and back in the other", &[&deep]);
    let _ = home;

    there.cut();
    app.until_seen("the ssh is over, and its window ended with it", &[], &[]);
    assert_eq!(app.tabs(), [deep], "the tab waits for a way");
    there.mend();
    assert_eq!(app.place(), there.home().join("deep"));
    app.press("11 b", "control");
    app.press("2 d", "");
    until("a terminal of here again", || app.panes().iter().all(|pane| *pane < far(1, 0)), String::new);
    assert_eq!(app.tabs().len(), 1);
}

#[test]
fn a_tab_that_closes_and_an_app_that_quits_leave_no_ssh_behind() {
    let (mut app, machines, _, home) = begin("leave", &["box"]);
    let there = &machines[0];
    app.open_tab();
    app.until_panes("a tab that stays", &[1, 2]);
    app.until_the_shell_answers();
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_panes("there", &[1, far(1, 1)]);
    app.until_seen("out of sight", &[1], &[1, 2]);
    app.close_tab();
    app.until_seen("ended with its tab", &[1], &[1]);
    there.until_numbers("and so did the shell there", &[]);

    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_panes("there again", &[far(1, 2)]);
    app.until_seen("out of sight", &[], &[1]);
    app.quit();
    assert_eq!(app.list.process(1).unwrap(), None, "it was asked nothing about that ssh");
    app.process = App::start(&app.folder);
    app.until_panes("the tab is still of that machine", &[far(1, 2)]);
    assert_eq!(app.place(), there.home());
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_panes("and the terminal from before is behind it", &[1]);
    assert_eq!(app.place(), home.parent().unwrap());
}

#[test]
fn an_ssh_to_the_same_machine_goes_to_what_is_there_and_never_around() {
    let (mut app, machines, here, home) = begin("same", &["box"]);
    let there = &machines[0];
    // C to C: from here to here.
    app.type_in("new -s garden");
    app.until("a session", &["garden"], 2);
    app.open_tab();
    app.until_panes("and a tab", &[2, 3]);
    until("where somebody is", || last_of(&app.list) == 3, String::new);
    app.until_the_shell_answers();
    app.ssh("here", &home);
    app.say("text sofya");
    until("the last where somebody was", || last_of(&app.list) == 2, String::new);
    assert_eq!(app.panes(), [2, 3], "it has a tab, and that's where it goes");
    app.until_seen("all as it was", &[1, 2, 3], &[1, 2, 3]);
    app.close_tab();
    app.until_panes("the one with the ssh", &[3]);
    let _ = here;

    // S to C: from here to there, and from there to here again.
    app.say("text exit");
    assert_eq!(app.place(), app.folder); // the ssh may take with it what's typed as it leaves
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_panes("there", &[far(1, 1)]);
    assert_eq!(app.place(), there.home());
    app.ssh("here", &home);
    app.say("text sofya");
    until("here again", || app.panes().iter().all(|pane| *pane < far(1, 0)), || format!("{:?}", app.panes()));
    there.until_numbers("nothing is left of the way around", &[]);
    assert_eq!(app.panes().len(), 1);

    // S to S: in a tab of there, to there.
    app.type_in("--host box");
    until("a tab there", || app.panes().len() == 2, || format!("{:?}", app.panes()));
    app.place();
    app.type_in("new -s one");
    app.until_tabs("a session there", &[&app.tabs()[0].clone(), &App::there(1, "one")]);
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_tabs("the other one there", &[&app.tabs()[0].clone(), &App::there(1, "home")]);
    let listed = there.list.read().unwrap();
    assert!(listed.iter().all(|pane| !pane.covered), "a session with a name goes on in the lists: {listed:?}");
}

#[test]
fn a_third_machine_is_reached_through_the_second_and_each_way_back_is_one_step() {
    let (mut app, machines, here, _) = begin("third", &["box", "cave"]);
    let [there, third] = &machines[..] else { panic!() };
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_tabs("the second", &[&App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    app.ssh("cave", &third.home());
    app.say("text sofya");
    app.until_tabs("the third", &[&App::there(2, "home")]);
    assert_eq!(app.place(), third.home());
    let covered = || there.list.read().unwrap().iter().map(|pane| pane.covered).collect::<Vec<_>>();
    until("the one on the way is out of sight there", || covered() == [true], || format!("{:?}", covered()));
    let saved = || fs::read_to_string(app.folder.join("windows.json")).unwrap();
    until("the way is written down", || saved().contains(&format!("{}\n", far(1, 1))), saved);
    app.process.kill().unwrap();
    app.process.wait().unwrap();
    until("whoever is there sees it once the app is gone", || covered() == [false], || format!("{:?}", covered()));
    app.process = App::start(&app.folder);
    until("and not when it's back", || covered() == [true], || format!("{:?}", covered()));
    assert_eq!(app.place(), third.home());
    for (what, tabs, home) in [("the second", App::there(1, "home"), third.home()), ("the first", here, there.home())] {
        app.press("11 b", "control");
        app.press("2 d", "");
        app.until_tabs(what, &[&tabs]);
        assert_eq!(app.place(), home, "at the prompt of the ssh there");
    }

    // Through a machine whose tab nobody took, there's no way that the window can see.
    app.ssh("cave", &third.home());
    let said = third.home().join("said");
    app.say("text sofya 2> said; echo $? >> said");
    let read = || fs::read_to_string(&said).unwrap_or_default();
    until("it says so", || read().ends_with("1\n"), read);
    assert!(read().contains("only to the machine"), "{}", read());
    assert_eq!(app.panes(), [1]);
}

#[test]
fn what_is_only_printed_goes_nowhere() {
    let (mut app, machines, here, _) = begin("print", &["box"]);
    let there = &machines[0];
    let word = "a".repeat(32);
    let print = format!("text printf '\\033]7501;state=clear:id=sofya/come/{word}\\007'");
    app.say(&print);
    app.until_the_shell_answers();
    app.ssh("box", &there.home());
    for _ in 0..3 {
        app.say(&print);
    }
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(app.place(), there.home());
    assert_eq!((app.tabs(), app.seen()), (vec![here], [vec![1], vec![1]]));
    assert_eq!(there.numbers(), [0; 0], "nothing began there");
}
