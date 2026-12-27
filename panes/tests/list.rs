//! The promise of the list: no pane ever disappears from it by itself, whoever changes it at the same time
//! and however they die.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    collections::HashSet,
    env,
    fs::{self, DirBuilder},
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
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
            list.change(|panes| {
                for pane in panes.iter_mut() {
                    pane.session = format!("a session that has another name each time, {turn}");
                }
            })
            .unwrap();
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
        let mut found: Vec<_> = list.read().unwrap().iter().map(|pane| pane.number).collect();
        found.sort_unstable();
        assert_eq!(found, numbers);
        assert!(list.edit(numbers[0], |pane| pane.name = "x".into()).unwrap(), "and the lock is free");
    }
    let renamed = list.read().unwrap().iter().filter(|pane| pane.session != "a").count();
    assert!(renamed > 0, "they died too early to say anything");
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
            let started = std::time::Instant::now();
            list.visit(numbers[turn % 77]).unwrap();
            started.elapsed()
        })
        .collect();
    took.sort_unstable();
    println!("one of 77 windows is visited in {:.2?}, and in {:.2?} at worst", took[100], took[199]);
    let started = std::time::Instant::now();
    list.read().unwrap();
    println!("and all are read in {:.2?}", started.elapsed());
}
