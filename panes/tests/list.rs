//! The promise of the list: no pane ever disappears from it by itself, whoever changes it at the same time
//! and however they die.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    collections::HashSet,
    env,
    fs::{self, DirBuilder, File},
    io::ErrorKind,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane, current, index, session, sessions};

/// Says to a process of these tests that it's one of many, and what to do.
const ROLE: &str = "SOFYA_TEST_ROLE";

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let home = env::temp_dir().join(format!("sofya-list-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&home).unwrap();
        Self(home)
    }

    fn list(&self) -> List {
        List::at(&self.0).unwrap()
    }

    /// Another process, which does this.
    fn other(&self, role: &str) -> Child {
        let mut other = Command::new(env::current_exe().unwrap());
        other.args(["--exact", "another_process", "--ignored", "--nocapture"]);
        other.env(ROLE, role).env("SOFYA_STATE_DIR", &self.0);
        other.stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn add(list: &List, session: &str) -> Pane {
    list.add(|_| Ok::<_, std::io::Error>(Pane { session: session.into(), ..Pane::default() })).unwrap()
}

/// What the other processes do. By itself it does nothing.
#[test]
#[ignore = "the others start it"]
fn another_process() {
    let Ok(role) = env::var(ROLE) else { return };
    let list = List::open().unwrap();
    if role == "rename" {
        for turn in 0..u64::MAX {
            let old = list.read().unwrap().remove(0).session;
            list.rename_session(&old, &format!("another name each time, {turn}")).unwrap().unwrap();
        }
    }
    let mut made = vec![];
    for turn in 0..125 {
        let pane = add(&list, &role).number;
        list.edit(pane, |pane| pane.name = turn.to_string()).unwrap();
        list.visit(pane).unwrap();
        // Of each five, four end.
        if turn % 5 != 0 {
            list.remove(pane).unwrap();
        }
        made.push(pane);
    }
    for pane in made {
        println!("made {pane}");
    }
}

#[test]
fn a_thousand_windows_made_by_eight_processes_have_a_number_each_and_none_is_lost() {
    let home = Home::new("many");
    let others: Vec<_> = (0..8).map(|number| home.other(&format!("session {number}"))).collect();
    let mut made = vec![];
    for other in others {
        let output = other.wait_with_output().unwrap();
        assert!(output.status.success());
        let said = String::from_utf8(output.stdout).unwrap();
        made.extend(said.lines().filter_map(|line| line.strip_prefix("made ")?.parse::<u32>().ok()));
    }
    assert_eq!((made.len(), made.iter().collect::<HashSet<_>>().len()), (1000, 1000), "each number once");
    let panes = home.list().read().unwrap();
    assert_eq!(panes.len(), 200);
    for name in sessions(&panes) {
        let names: Vec<_> = session(&panes, name).map(|pane| pane.name.parse::<u32>().unwrap()).collect();
        assert_eq!(names, (0..125).step_by(5).collect::<Vec<_>>(), "in the order they were made");
    }
    let last = panes.iter().map(|pane| pane.number).max().unwrap();
    fs::remove_file(home.0.join("next")).unwrap();
    assert!(add(&home.list(), "a").number > last, "even if the counter is lost, none that's there is used");
}

/// Whatever it was in the middle of.
#[test]
fn whoever_dies_while_it_changes_the_list_takes_nothing_along() {
    let home = Home::new("dies");
    let list = home.list();
    let numbers: Vec<_> = (0..20).map(|_| add(&list, "a").number).collect();
    for turn in 0..60 {
        let mut other = home.other("rename");
        thread::sleep(Duration::from_micros(15_000 + turn * 997));
        other.kill().unwrap(); // with a -9
        other.wait().unwrap();
        let panes = list.read().unwrap();
        assert_eq!(sessions(&panes).len(), 1, "all of them have the new name, or none: {panes:?}");
        assert_eq!(panes.iter().map(|pane| pane.number).collect::<Vec<_>>(), numbers);
        assert!(list.edit(numbers[0], |pane| pane.name = "x".into()).unwrap(), "and the lock is free");
    }
    let renamed = list.read().unwrap().iter().filter(|pane| pane.session != "a").count();
    assert!(renamed > 0, "they died too early to say anything");
}

/// As with a full disk: one of them can't be written.
#[test]
fn a_session_whose_new_name_is_not_written_everywhere_is_still_one_session() {
    let home = Home::new("halves");
    let list = home.list();
    let numbers: Vec<_> = (0..5).map(|_| add(&list, "a").number).collect();
    let named = |name: &str| -> Vec<_> { session(&list.read().unwrap(), name).map(|pane| pane.number).collect() };
    let obstacle = list.place(3).file.with_extension("new");
    fs::create_dir(&obstacle).unwrap();
    list.rename_session("a", "b").unwrap().unwrap();
    assert_eq!((named("a"), named("b")), (vec![], numbers.clone()));

    // Meanwhile everything else goes on, in both of them.
    let [old, new] = ["a", "b"].map(|name| add(&list, name).number);
    let all = [&numbers[..], &[new]].concat();
    assert!(list.edit(1, |pane| pane.name = "x".into()).unwrap());
    assert!(list.rename_session("a", "b").unwrap().is_err(), "it's taken");
    list.rename_session("b", "c").unwrap_err();
    assert_eq!((named("a"), named("b"), named("c")), (vec![old], all.clone(), vec![]), "one name after the other");

    fs::remove_dir(&obstacle).unwrap();
    list.rename_session("b", "c").unwrap().unwrap();
    list.rename_session("a", "b").unwrap().unwrap();
    fs::remove_file(list.folder().join("renaming")).unwrap();
    assert_eq!((named("a"), named("b"), named("c")), (vec![], vec![old], all), "and it's in their files");
}

#[test]
fn what_says_which_session_got_another_name_may_be_anything_and_no_window_is_lost() {
    let home = Home::new("renaming");
    let list = home.list();
    let numbers = [(); 3].map(|()| add(&list, "a").number);
    let file = list.folder().join("renaming");
    for (turn, said) in
        ["", "{}", r#"{"old": "a", "ne"#, r#"{"old": "", "new": "z", "panes": [1, 2, 3]}"#].iter().enumerate()
    {
        fs::write(&file, said).unwrap();
        let panes = list.read().unwrap();
        assert_eq!(
            (panes.iter().map(|pane| pane.number).collect::<Vec<_>>(), sessions(&panes).len()),
            (numbers.into(), 1)
        );
        assert!(list.edit(2, |pane| pane.name = said.to_string()).unwrap() && list.visit(1).unwrap());
        let [old, new] = [panes[0].session.clone(), format!("b{turn}")];
        list.rename_session(&old, &new).unwrap().unwrap();
        assert_eq!(sessions(&list.read().unwrap()), [&new]);
    }
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(list.read().unwrap().len(), 3);
    list.rename_session("b3", "c").unwrap_err();
    assert_eq!(sessions(&list.read().unwrap()), ["b3"], "all or nothing");
    assert_eq!(add(&list, "b3").number, 4);
}

#[test]
fn a_reader_takes_no_turn_and_misses_no_window() {
    let home = Home::new("reads");
    let list = home.list();
    let numbers: Vec<_> = (0..100).map(|turn| add(&list, &format!("s{}", turn % 10)).number).collect();
    let end = Instant::now() + Duration::from_secs(1);
    thread::scope(|scope| {
        for writer in 0..4 {
            let (list, numbers) = (&list, &numbers);
            scope.spawn(move || {
                for number in numbers.iter().skip(writer * 25).cycle().take_while(|_| Instant::now() < end) {
                    // What a server does there: its files come and go beside the others.
                    fs::write(list.place(*number).log, "x").unwrap();
                    list.visit(*number).unwrap();
                    let _ = fs::remove_file(list.place(*number).log);
                }
            });
        }
        while Instant::now() < end {
            assert_eq!(list.read().unwrap().len(), numbers.len());
        }
    });
}

#[test]
fn who_cannot_wait_is_told_so_and_everybody_can_read() {
    let home = Home::new("turn");
    let list = home.list();
    let pane = add(&list, "a").number;
    let turn = File::open(home.0.join("list.lock")).unwrap();
    turn.lock().unwrap();
    let hurried = list.without_waiting();
    assert_eq!(hurried.visit(pane).unwrap_err().kind(), ErrorKind::WouldBlock);
    assert_eq!(list.read().unwrap().len(), 1);
    drop(turn);
    assert!(hurried.visit(pane).unwrap());
}

#[test]
fn a_file_that_cannot_be_read_stays_and_so_does_what_a_newer_build_wrote() {
    let home = Home::new("odd");
    let list = home.list();
    let [first, second] = [(); 2].map(|()| add(&list, "a").number);
    fs::write(list.place(first).file, "half a fi").unwrap();
    fs::write(list.place(second).file, r#"{"session": "a", "colour": {"of": "a tab"}, "folder": [47, 255]}"#).unwrap();
    assert!(list.edit(second, |pane| pane.name = "x".into()).unwrap());
    assert!(!list.edit(first, |pane| pane.name = "x".into()).unwrap());
    assert_eq!(fs::read_to_string(list.place(first).file).unwrap(), "half a fi");
    let all = list.read_all().unwrap();
    let damaged = |pane: &Pane| (pane.number, pane.damage.is_some());
    assert_eq!(all.iter().map(damaged).collect::<Vec<_>>(), [(second, false), (first, true)], "and is told of");
    assert!(list.is_damaged(first) && !list.is_damaged(second) && !list.is_damaged(9));
    let now: serde_json::Value = serde_json::from_slice(&fs::read(list.place(second).file).unwrap()).unwrap();
    assert_eq!((&now["colour"]["of"], &now["name"]), (&"a tab".into(), &"x".into()));
    assert_eq!(now["folder"], serde_json::json!([47, 255]), "a folder that isn't text");
    assert_eq!(add(&list, "a").number, 3);
}

#[test]
fn nobody_brings_back_one_that_ended() {
    let home = Home::new("ended");
    let list = home.list();
    let pane = add(&list, "a").number;
    list.remove(pane).unwrap();
    assert!(!list.edit(pane, |pane| pane.name = "x".into()).unwrap() && !list.visit(pane).unwrap());
    assert_eq!(list.read().unwrap(), []);
    list.remove(pane).unwrap();
    assert_eq!(add(&list, "a").number, pane + 1, "nor its number");
}

#[test]
fn the_current_window_is_the_one_visited_last_and_indexes_have_no_gaps() {
    let home = Home::new("current");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    add(&list, "b");
    let now = || {
        let panes = list.read().unwrap();
        let indexes: Vec<_> = session(&panes, "a").map(|pane| index(&panes, pane)).collect();
        (current(&panes, "a").unwrap().number, indexes)
    };
    assert_eq!(now(), (one, vec![1, 2, 3]), "the first, before anyone visited any");
    list.visit(three).unwrap();
    list.visit(two).unwrap();
    assert_eq!(now().0, two, "though it was in the same millisecond");
    list.remove(two).unwrap();
    assert_eq!(now(), (three, vec![1, 2]));
}

/// How much a change costs, since the app makes them while its user looks: just test-slow
#[test]
#[ignore = "it measures"]
fn how_long_a_change_takes() {
    let home = Home::new("slow");
    let list = home.list();
    let numbers: Vec<_> = (0..77).map(|_| add(&list, "a").number).collect();
    let mut took: Vec<_> = (0..200)
        .map(|turn| {
            let started = Instant::now();
            list.visit(numbers[turn % 77]).unwrap();
            started.elapsed()
        })
        .collect();
    took.sort_unstable();
    println!("one of 77 windows is visited in {:.2?}, and in {:.2?} at worst", took[100], took[199]);
    let started = Instant::now();
    list.read().unwrap();
    println!("and all are read in {:.2?}", started.elapsed());
}
