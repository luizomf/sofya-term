//! The promise of the list: no pane ever disappears from it by itself, whoever changes it at the same time, and however
//! they die.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    collections::HashSet,
    env,
    fs::{self, DirBuilder, File},
    io::{self, ErrorKind, Write},
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use sofya_panes::{Conversation, Damage, List, Pane, Side, Splits, Spot, Windows, current, listen, session};

/// Tells a process of these tests that it's one of many, and what to do.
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

    fn other(&self, role: &str) -> Child {
        let mut other = Command::new(env::current_exe().unwrap());
        other.args(["--exact", "another_process", "--ignored", "--nocapture"]);
        other.env(ROLE, role).env("SOFYA_STATE_DIR", &self.0);
        sofya_kernel::start(other.stdout(Stdio::piped()).stderr(Stdio::inherit())).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn add(list: &List, session: &str) -> Pane {
    list.add(|_| Ok::<_, io::Error>(Pane { session: session.into(), ..Pane::default() })).unwrap()
}

const fn beside(of: u32) -> Spot {
    Spot { of, whole: false, with: None, side: Side::Right, share: 0.5 }
}

fn split(list: &List, of: u32) -> u32 {
    list.split(beside(of), |_| Pane::default()).unwrap().unwrap().number
}

/// The numbers of the panes of each window, in the order of the list.
fn windows((panes, splits): &(Vec<Pane>, Splits)) -> Vec<Vec<u32>> {
    let windows = Windows::of(panes, splits);
    windows.iter().map(|window| window.panes().map(|pane| pane.number).collect()).collect()
}

/// Tries until it succeeds. A `List` only waits as long as somebody would at a screen, and changes nothing after that.
/// With many changes at once on a busy disk it may take longer.
fn sure<T>(mut change: impl FnMut() -> io::Result<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        match change() {
            Err(error) if error.kind() == ErrorKind::WouldBlock && Instant::now() < end => {}
            done => return done.unwrap(),
        }
    }
}

/// The second window of four gets a pane from after it and from before it, and they go back.
fn split_and_join(list: &List) {
    let now = windows(&list.read_windows().unwrap());
    let middle = now.iter().find(|window| window.contains(&2)).unwrap();
    if let Some(other) = middle.iter().find(|number| **number != 2) {
        sure(|| list.break_off(*other)).unwrap();
    }
    for [first, second] in [[1, 3], [4, 1]] {
        sure(|| list.join(first, beside(2))).unwrap();
        sure(|| list.join(second, beside(2))).unwrap();
        sure(|| list.break_off(first)).unwrap();
        sure(|| list.break_off(2)).unwrap();
    }
}

/// What the other processes do. Without a role it does nothing.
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
    if role == "move" {
        for turn in 0..u64::MAX {
            let row: Vec<_> = list.read().unwrap().iter().map(|pane| pane.number).collect();
            let done =
                if turn % 2 == 0 { list.move_after(row[0], &row) } else { list.swap(row[0], row[row.len() - 1]) };
            assert!(done.unwrap());
        }
    }
    if role == "split" {
        for _ in 0..u64::MAX {
            split_and_join(&list);
        }
    }
    let mut made = vec![];
    for turn in 0..125 {
        let pane = sure(|| list.add(|_| Ok(Pane { session: role.clone(), ..Pane::default() }))).number;
        sure(|| list.edit(pane, |pane| pane.name = turn.to_string()));
        sure(|| list.visit(pane));
        // Four of five end.
        if turn % 5 != 0 {
            sure(|| list.remove(pane));
        }
        made.push(pane);
    }
    for pane in made {
        println!("made {pane}");
    }
}

/// Each in a window of its own.
fn alone(panes: &[Pane]) -> Windows<'_> {
    Windows::of(panes, &Splits::default())
}

fn sessions(panes: &[Pane]) -> Vec<&str> {
    alone(panes).sessions()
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

/// Whatever they were doing at that moment.
#[test]
fn whoever_dies_while_it_changes_the_list_takes_nothing_along() {
    let home = Home::new("dies");
    let list = home.list();
    let numbers: Vec<_> = (0..20).map(|_| add(&list, "a").number).collect();
    for turn in 0..60 {
        let mut other = home.other("rename");
        thread::sleep(Duration::from_micros(15_000 + turn * 997));
        other.kill().unwrap();
        other.wait().unwrap();
        let panes = list.read().unwrap();
        assert_eq!(sessions(&panes).len(), 1, "all of them have the new name, or none: {panes:?}");
        assert_eq!(panes.iter().map(|pane| pane.number).collect::<Vec<_>>(), numbers);
        assert!(list.edit(numbers[0], |pane| pane.name = "x".into()).unwrap(), "and the lock is free");
    }
    let renamed = list.read().unwrap().iter().filter(|pane| pane.session != "a").count();
    assert!(renamed > 0, "they died too early to say anything");
}

#[test]
fn whoever_dies_while_it_moves_a_window_takes_nothing_along() {
    let home = Home::new("moves");
    let list = home.list();
    let numbers: HashSet<_> = (0..20).map(|_| add(&list, "a").number).collect();
    let mut rows = HashSet::new();
    for turn in 0..40 {
        let mut other = home.other("move");
        thread::sleep(Duration::from_micros(15_000 + turn * 997));
        other.kill().unwrap();
        other.wait().unwrap();
        let row: Vec<_> = list.read().unwrap().iter().map(|pane| pane.number).collect();
        assert_eq!((row.len(), row.iter().copied().collect::<HashSet<_>>()), (20, numbers.clone()));
        assert!(list.swap(row[3], row[4]).unwrap());
        let now: Vec<_> = list.read().unwrap().iter().map(|pane| pane.number).collect();
        assert_eq!([now[3], now[4]], [row[4], row[3]], "whatever it left there");
        rows.insert(now);
    }
    assert!(rows.len() > 1, "they died too early to say anything");
}

/// As with a full disk: one of the files can't be written.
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

    // Meanwhile everything else works, in both sessions.
    let [old, new] = ["a", "b"].map(|name| add(&list, name).number);
    let all = [&numbers[..], &[new]].concat();
    assert!(list.edit(1, |pane| pane.name = "x".into()).unwrap());
    assert!(list.rename_session("a", "b").unwrap().is_err(), "it's taken");
    list.rename_session("b", "c").unwrap_err();
    assert_eq!((named("a"), named("b"), named("c")), (vec![old], all.clone(), vec![]), "one name after the other");

    fs::remove_dir(&obstacle).unwrap();
    list.rename_session("b", "c").unwrap().unwrap();
    list.rename_session("a", "b").unwrap().unwrap();
    assert!(!list.folder().join("renaming").exists(), "they all have it");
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
    fs::create_dir(&file).unwrap();
    assert_eq!(list.read().unwrap().len(), 3);
    list.rename_session("b3", "c").unwrap_err();
    assert_eq!(sessions(&list.read().unwrap()), ["b3"], "all or nothing");
    assert_eq!(add(&list, "b3").number, 4);
}

/// Readers don't take the lock, so names change while they read.
#[test]
fn a_reader_sees_one_session_while_it_gets_one_name_after_the_other() {
    let home = Home::new("spans");
    let list = home.list();
    let moving: HashSet<_> = (0..30).map(|_| add(&list, "s0").number).collect();
    let still: Vec<_> = (0..10).map(|_| add(&list, "other").number).collect();
    let end = Instant::now() + Duration::from_secs(1);
    thread::scope(|scope| {
        scope.spawn(|| {
            for turn in (0..).take_while(|_| Instant::now() < end) {
                list.rename_session(&format!("s{turn}"), &format!("s{}", turn + 1)).unwrap().unwrap();
            }
        });
        scope.spawn(|| {
            for turn in (0..40).cycle().take_while(|_| Instant::now() < end) {
                list.visit(turn + 1).unwrap();
            }
        });
        while Instant::now() < end {
            let panes = list.read().unwrap();
            let (its, others): (Vec<_>, Vec<_>) = panes.iter().partition(|pane| moving.contains(&pane.number));
            let names: HashSet<_> = its.iter().map(|pane| &pane.session).collect();
            assert_eq!((its.len(), names.len()), (30, 1), "{names:?}");
            assert_eq!(others.iter().map(|pane| pane.number).collect::<Vec<_>>(), still);
            assert!(others.iter().all(|pane| pane.session == "other"));
        }
    });
}

/// Half of the list has been read, and the other half waits in a pipe while the name changes from beginning to end.
#[test]
fn a_reader_that_was_there_for_all_of_a_change_of_name_reads_again() {
    let home = Home::new("pipe");
    let list = home.list();
    let [_, second] = [(); 2].map(|()| add(&list, "a").number);
    let file = list.place(second).file;
    let before = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    assert!(sofya_kernel::output(Command::new("mkfifo").arg(&file)).unwrap().status.success());
    thread::scope(|scope| {
        let reader = scope.spawn(|| list.read_all().unwrap());
        let mut pipe = File::options().write(true).open(&file).unwrap(); // once the reader is there
        fs::remove_file(&file).unwrap();
        fs::write(&file, &before).unwrap();
        list.rename_session("a", "b").unwrap().unwrap();
        pipe.write_all(&before).unwrap();
        drop(pipe);
        let panes = reader.join().unwrap();
        assert_eq!((sessions(&panes), panes.len()), (vec!["b"], 2));
    });
}

#[test]
fn a_name_that_was_given_does_not_reach_a_window_that_came_later() {
    let home = Home::new("later");
    let list = home.list();
    let [_, second] = [(); 2].map(|()| add(&list, "a").number);
    list.rename_session("a", "b").unwrap().unwrap();
    list.remove(second).unwrap();
    fs::remove_file(home.0.join("next")).unwrap();
    assert_eq!(add(&list, "a").number, second, "the number is given again");
    assert_eq!(sessions(&list.read().unwrap()), ["a", "b"]);
}

/// An older version left this, and one of the windows can't be read for now.
#[test]
fn a_name_waits_for_the_one_that_cannot_be_read() {
    let home = Home::new("waits");
    let list = home.list();
    let numbers = [(); 3].map(|()| add(&list, "b").number);
    let file = list.folder().join("renaming");
    fs::write(&file, r#"{"old":"a","new":"b","panes":[1,2,3]}"#).unwrap();
    let whole = fs::read_to_string(list.place(2).file).unwrap().replace("\"b\"", "\"a\"");
    fs::write(list.place(2).file, &whole[..20]).unwrap();
    list.visit(1).unwrap();
    assert!(file.exists());
    fs::write(list.place(2).file, whole).unwrap(); // its user mended it
    assert_eq!(session(&list.read().unwrap(), "b").map(|pane| pane.number).collect::<Vec<_>>(), numbers);
    list.visit(1).unwrap();
    assert!(!file.exists());
    assert_eq!(sessions(&list.read().unwrap()), ["b"]);
}

#[test]
fn windows_change_places_and_go_to_another() {
    let home = Home::new("places");
    let list = home.list();
    let [one, two, three, four] = [(); 4].map(|()| add(&list, "a").number);
    let other = add(&list, "b").number;
    let row = || -> Vec<_> { session(&list.read().unwrap(), "a").map(|pane| pane.number).collect() };
    assert!(list.swap(four, one).unwrap());
    assert_eq!(row(), [four, two, three, one]);
    assert!(!list.swap(one, other).unwrap() && !list.swap(one, 99).unwrap() && !list.swap(99, one).unwrap());
    assert!(list.swap(two, two).unwrap());
    assert_eq!(row(), [four, two, three, one]);
    for (window, left, wanted) in [
        (one, &[four][..], [four, one, two, three]),
        (four, &[one, two, 99], [one, two, four, three]),
        (three, &[], [three, one, two, four]),
        (three, &[one, two, four], [one, two, four, three]),
        (three, &[one, two, four], [one, two, four, three]),
    ] {
        assert!(list.move_after(window, left).unwrap());
        assert_eq!(row(), wanted);
    }
    assert_eq!(add(&list, "a").number, *row().last().unwrap(), "a new one goes to the end all the same");
    assert_eq!(session(&list.read().unwrap(), "b").count(), 1);
}

/// A move that was stopped half way leaves two in the same place.
#[test]
fn windows_with_the_same_place_change_it_all_the_same() {
    let home = Home::new("same");
    let list = home.list();
    let numbers = [(); 4].map(|()| add(&list, "a").number);
    list.change(|panes| panes.iter_mut().for_each(|pane| pane.order = 7)).unwrap();
    let row = || -> Vec<_> { session(&list.read().unwrap(), "a").map(|pane| pane.number).collect() };
    let [one, two, three, four] = numbers;
    assert_eq!(row(), numbers);
    list.swap(two, three).unwrap();
    assert_eq!(row(), [one, three, two, four]);
    list.swap(one, three).unwrap();
    assert_eq!(row(), [three, one, two, four]);
}

/// Its place has to be free when it can be read again.
#[test]
fn one_that_cannot_be_read_has_its_place_when_the_others_move_around_it() {
    let home = Home::new("around");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    let whole = fs::read(list.place(two).file).unwrap();
    fs::write(list.place(two).file, "half a fi").unwrap();
    assert!(!list.swap(one, two).unwrap());
    assert!(list.swap(one, three).unwrap());
    assert_eq!(fs::read(list.place(two).file).unwrap(), b"half a fi");
    fs::write(list.place(two).file, whole).unwrap();
    let row: Vec<_> = session(&list.read().unwrap(), "a").map(|pane| pane.number).collect();
    assert_eq!(row, [three, two, one]);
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
                    // What a server does: its files come and go beside the others.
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
    turn.unlock().unwrap(); // closing it isn't enough while another test starts a program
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
    assert!(!list.is_gone(first) && !list.is_gone(second) && list.is_gone(9));
    let now: serde_json::Value = serde_json::from_slice(&fs::read(list.place(second).file).unwrap()).unwrap();
    assert_eq!((&now["colour"]["of"], &now["name"]), (&"a tab".into(), &"x".into()));
    assert_eq!(now["folder"], serde_json::json!([47, 255]), "a folder that isn't text");
    assert_eq!(add(&list, "a").number, 3);
}

/// A folder in place of the file, since whoever runs this test may be allowed to read any file.
#[test]
fn a_file_that_this_program_may_not_read_is_no_reason_to_say_that_its_window_is_damaged_or_gone() {
    let home = Home::new("unread");
    let list = home.list();
    let [first, second] = [(); 2].map(|()| add(&list, "a").number);
    let good = fs::read(list.place(first).file).unwrap();
    fs::remove_file(list.place(first).file).unwrap();
    fs::create_dir(list.place(first).file).unwrap();
    let all = list.read_all().unwrap();
    let damage: Vec<_> = all.iter().map(|pane| (pane.number, pane.damage.as_ref())).collect();
    assert!(matches!(damage[..], [(_, None), (_, Some(Damage::Unread(_)))]), "{damage:?}");
    assert!(!list.is_gone(first));
    let edited = list.edit(first, |pane| pane.name = "x".into());
    assert!(edited.is_err(), "it isn't one that ended: {edited:?}");
    assert!(list.edit(second, |pane| pane.name = "x".into()).unwrap(), "and the others are as they were");
    fs::remove_dir(list.place(first).file).unwrap();
    fs::write(list.place(first).file, good).unwrap();
    assert_eq!(list.read().unwrap().len(), 2);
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
        let windows = alone(&panes);
        let indexes: Vec<_> = windows.session("a").map(|window| windows.index(window)).collect();
        (current(&panes, "a").unwrap().number, indexes)
    };
    assert_eq!(now(), (one, vec![1, 2, 3]), "the first, before anyone visited any");
    list.visit(three).unwrap();
    list.visit(two).unwrap();
    assert_eq!(now().0, two, "though it was in the same millisecond");
    list.remove(two).unwrap();
    assert_eq!(now(), (three, vec![1, 2]));
}

/// How long a change takes, since the app makes them while its user looks: `just test-slow`.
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

/// Nobody who never splits has anything new on disk.
#[test]
fn without_a_split_there_is_no_file_for_them_and_each_pane_is_a_window() {
    let home = Home::new("none");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    list.swap(one, three).unwrap();
    list.move_after(two, &[]).unwrap();
    assert!(list.name_window(one, "x").unwrap() && !list.name_window(99, "x").unwrap());
    assert_eq!(list.break_off(one).unwrap().unwrap_err(), format!("%{one} is alone in its window"));
    list.join(one, beside(one)).unwrap().unwrap_err();
    list.join(one, beside(99)).unwrap().unwrap_err();
    list.split(beside(99), |_| Pane::default()).unwrap().unwrap_err();
    list.share(one, two, 0.3).unwrap().unwrap_err();
    list.set_splits_aside().unwrap();
    assert_eq!(windows(&list.read_windows().unwrap()), [[two], [three], [one]]);
    let names = fs::read_dir(list.folder()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    assert_eq!(names, ["1.json", "2.json", "3.json"]);
}

#[test]
fn a_pane_splits_goes_beside_another_and_breaks_off_to_the_end() {
    let home = Home::new("splits");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    let other = add(&list, "b").number;
    assert!(list.name_window(two, "x").unwrap());
    let new = split(&list, two);
    let now = || windows(&list.read_windows().unwrap());
    assert_eq!(now(), [vec![one], vec![two, new], vec![three], vec![other]]);
    let name = |number: u32| list.read().unwrap().into_iter().find(|pane| pane.number == number).unwrap().name;
    assert_eq!([name(two), name(new)], ["x", "x"]);

    list.break_off(two).unwrap().unwrap();
    assert_eq!(now(), [vec![one], vec![new], vec![three], vec![two], vec![other]], "no other moved");
    assert_eq!([name(two), name(new)], ["", "x"]);

    list.join(one, Spot { side: Side::Up, ..beside(new) }).unwrap().unwrap();
    list.join(two, Spot { whole: true, with: None, side: Side::Left, ..beside(new) }).unwrap().unwrap();
    assert_eq!(now(), [vec![two, one, new], vec![three], vec![other]]);
    assert_eq!([name(one), name(two)], ["x", "x"]);

    // Any of them stands for the window.
    assert!(list.swap(three, one).unwrap() && list.name_window(new, "y").unwrap());
    list.exchange(two, new).unwrap().unwrap();
    assert_eq!(now(), [vec![three], vec![new, one, two], vec![other]]);
    assert_eq!([name(one), name(two), name(new)], ["y", "y", "y"]);
    assert!(list.move_after(two, &[]).unwrap());
    assert_eq!(now(), [vec![new, one, two], vec![three], vec![other]]);
}

/// Each tab is a session. What nobody gave a name stays so, and what somebody named takes the shell in as its own.
#[test]
fn a_pane_goes_to_another_session_or_to_one_of_its_own() {
    let home = Home::new("sessions");
    let list = home.list();
    let plain = |name: &str| {
        let folder = Some("/some/notes".into());
        let pane = Pane { session: name.into(), automatic: Some(name.into()), folder, ..Pane::default() };
        list.add(|_| Ok::<_, io::Error>(pane)).unwrap().number
    };
    let (one, two) = (plain("a"), plain("notes"));
    let three = add(&list, "c").number;
    let folder = Some("/some/notes".into());
    let new = list.split(beside(one), |_| Pane { folder, ..Pane::default() }).unwrap().unwrap().number;
    let now = || windows(&list.read_windows().unwrap());
    let pane = |number: u32| list.read().unwrap().into_iter().find(|pane| pane.number == number).unwrap();
    let of = |number: u32| (pane(number).session, pane(number).automatic);

    assert!(list.name_window(one, "x").unwrap());
    list.join(new, beside(two)).unwrap().unwrap();
    assert_eq!(now(), [vec![one], vec![three], vec![two, new]]);
    assert_eq!((of(new), pane(new).name.as_str()), (of(two), ""), "as plain as that one");
    assert_eq!((pane(one).name.as_str(), pane(new).order), ("x", pane(two).order));
    list.join(new, beside(three)).unwrap().unwrap();
    assert_eq!(of(new), ("c".into(), None), "somebody asked for this session");

    list.alone(new).unwrap().unwrap();
    assert_eq!(of(new), ("notes-2".into(), Some("notes-2".into())), "named after its folder");
    assert_eq!(now(), [[one], [three], [two], [new]]);
    assert_eq!(list.alone(new).unwrap().unwrap_err(), format!("%{new} is alone in its session"));
    list.join(new, beside(one)).unwrap().unwrap();
    assert_eq!(list.read().unwrap().iter().filter(|pane| pane.session == "notes-2").count(), 0, "with none it's gone");
    list.join(three, beside(two)).unwrap().unwrap();
    assert_eq!([new, three].map(|number| pane(number).kept), [false, true], "the last one of a session with a name");
}

/// A crash, or a file that can't be read, leaves a change of name unfinished. A pane that goes to a session with the old
/// name isn't one of those that still wait for the new one.
#[test]
fn a_pane_that_goes_to_a_session_with_a_name_that_another_had_stays_there() {
    let home = Home::new("old-name");
    let list = home.list();
    let [one, two, unread] = [(); 3].map(|()| add(&list, "b").number);
    let file = list.folder().join("renaming");
    fs::write(&file, r#"{"old":"a","new":"b","panes":[1,2,3]}"#).unwrap();
    fs::write(list.place(unread).file, "{").unwrap();
    let other = add(&list, "a").number;
    list.join(one, beside(other)).unwrap().unwrap();
    assert!(file.exists(), "one of them still waits");
    let session = |number: u32| list.read().unwrap().into_iter().find(|pane| pane.number == number).unwrap().session;
    assert_eq!([one, two, other].map(session), ["a", "b", "a"]);
    list.visit(one).unwrap();
    assert_eq!([one, two, other].map(session), ["a", "b", "a"], "also after the next change");
}

/// The servers are ended a moment after the shells, so all files stay, and for that moment all panes are gone.
#[test]
fn the_splits_are_there_after_the_machine_was_turned_off() {
    let home = Home::new("off");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    let [new, newer] = [split(&list, one), split(&list, two)];
    let before = windows(&list.read_windows().unwrap());
    assert_eq!(before, [vec![one, new], vec![two, newer], vec![three]]);
    // This process is the server of all but the last.
    let over = [one, new, two, newer];
    let servers = over.map(|number| (number, retire(&list, number)));
    assert_eq!(windows(&list.read_windows().unwrap()), [[three]]);
    let newest = split(&list, three);
    list.move_after(three, &[]).unwrap();
    list.break_off(newest).unwrap().unwrap();
    for (number, server) in servers {
        back(&list, number, server);
    }
    let mut now = windows(&list.read_windows().unwrap());
    now.sort_unstable();
    assert_eq!(now, [vec![one, new], vec![two, newer], vec![three], vec![newest]]);
}

/// It knows of no splits, and sees a window for each pane.
#[test]
fn an_older_version_ends_names_and_moves_one_of_them_and_no_pane_is_lost() {
    let home = Home::new("older");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    let [new, newer] = [split(&list, two), split(&list, two)];
    let now = || windows(&list.read_windows().unwrap());
    let name = |number: u32| list.read().unwrap().into_iter().find(|pane| pane.number == number).unwrap().name;
    assert_eq!(now(), [vec![one], vec![two, newer, new], vec![three]]);

    list.edit(two, |pane| pane.name = "x".into()).unwrap();
    // It moved the last of the row to the second place, and wrote a place for each.
    for (order, number) in (0..).zip([one, two, three, newer, new]) {
        list.edit(number, |pane| pane.order = order).unwrap();
    }
    assert_eq!(now(), [vec![one], vec![two, newer, new], vec![three]], "where its first is");
    list.break_off(two).unwrap().unwrap();
    assert_eq!(now(), [vec![one], vec![newer, new], vec![three], vec![two]]);
    assert_eq!([name(two), name(newer), name(new)], ["", "x", "x"], "the window still has the name");

    list.remove(newer).unwrap();
    assert_eq!(now(), [vec![one], vec![new], vec![three], vec![two]]);
    list.join(one, beside(new)).unwrap().unwrap();
    let (_, splits) = list.read_windows().unwrap();
    assert!(splits.shapes().all(|shape| !shape.has(newer)), "its file is gone: {splits:?}");
    fs::remove_file(home.0.join("next")).unwrap();
    list.remove(new).unwrap();
    assert_eq!(add(&list, "a").number, new + 1, "only the splits tell of it, and it isn't given again");
}

#[test]
fn splits_that_cannot_be_read_stay_as_they_are_until_their_user_splits_again() {
    let home = Home::new("damage");
    let list = home.list();
    let [one, two] = [(); 2].map(|()| add(&list, "a").number);
    let new = split(&list, one);
    let file = list.folder().join("splits");
    for contents in [Some("{\"windows\":[{\"sha"), Some(r#"{"windows":[{"shape":{"stack":[1,3]}}]}"#), None] {
        fs::remove_file(&file).unwrap();
        // A folder in its place, since whoever runs this test may be allowed to read any file.
        contents.map_or_else(|| fs::create_dir(&file), |contents| fs::write(&file, contents)).unwrap();
        let now = list.read_windows().unwrap();
        assert!(now.1.damage().is_some());
        assert_eq!(windows(&now), [[one], [new], [two]]);
        let found = |target| Windows::of(&now.0, &now.1).find(target, None).map(|found| found.pane.unwrap().number);
        assert_eq!((found("%3"), found("a:2").is_err()), (Ok(3), true), "its place may be another");
        list.split(beside(one), |_| Pane::default()).unwrap().unwrap_err();
        list.join(one, beside(two)).unwrap().unwrap_err();
        assert!(list.swap(one, two).unwrap() && list.swap(one, two).unwrap() && list.visit(one).unwrap());
        list.retire(one).unwrap();
        list.wake(one).unwrap();
        list.remove(add(&list, "a").number).unwrap();
        match contents {
            Some(contents) => assert_eq!(fs::read_to_string(&file).unwrap(), contents),
            None => assert!(file.is_dir()),
        }
        list.set_splits_aside().unwrap();
        assert!(!file.exists() && file.with_extension("unread").exists());
        if contents.is_none() {
            return;
        }
        fs::remove_file(file.with_extension("unread")).unwrap(); // no folder can take its place
        list.join(new, beside(one)).unwrap().unwrap();
        assert_eq!(windows(&list.read_windows().unwrap()), [vec![one, new], vec![two]]);
    }
}

/// Each of four windows is in the same place all the time, or one further up while another shares one.
#[test]
fn whoever_dies_while_it_splits_takes_nothing_along() {
    let home = Home::new("dies-splitting");
    let list = home.list();
    (0..4).for_each(|_| drop(add(&list, "a")));
    let mut left = HashSet::new();
    for turn in 0..40 {
        let mut other = home.other("split");
        thread::sleep(Duration::from_micros(15_000 + turn * 997));
        other.kill().unwrap();
        other.wait().unwrap();
        let now = windows(&list.read_windows().unwrap());
        let mut all = now.concat();
        all.sort_unstable();
        assert_eq!(all, [1, 2, 3, 4], "{now:?}");
        left.insert(now);
        // The next one begins from anywhere.
    }
    assert!(left.len() > 1, "they died too early to say anything");
}

/// Readers don't take the lock, so panes come and go while they read.
#[test]
fn a_reader_sees_each_window_in_its_place_while_others_split_and_join() {
    let home = Home::new("looks");
    let list = home.list();
    let [first, moving, other, fourth] = [(); 4].map(|()| add(&list, "a").number);
    let end = Instant::now() + Duration::from_secs(1);
    let mut seen = HashSet::new();
    thread::scope(|scope| {
        scope.spawn(|| {
            while Instant::now() < end {
                sure(|| list.join(moving, beside(other))).unwrap();
                sure(|| list.join(fourth, beside(other))).unwrap();
                sure(|| list.break_off(moving)).unwrap();
                sure(|| list.break_off(fourth)).unwrap();
                sure(|| list.swap(moving, fourth));
                sure(|| list.move_after(moving, &[first]));
            }
        });
        while Instant::now() < end {
            let now = windows(&list.read_windows().unwrap());
            let mut all = now.concat();
            all.sort_unstable();
            assert_eq!(all, [first, moving, other, fourth], "{now:?}");
            assert_eq!(now[0], [first], "{now:?}");
            seen.insert(now);
        }
    });
    assert!(seen.len() > 3, "{seen:?}");
}

/// The reader waits in a pipe with the splits as they were, while a window is split from beginning to end.
#[test]
fn a_reader_that_was_there_for_all_of_a_split_reads_again() {
    let home = Home::new("split-pipe");
    let list = home.list();
    let [one, two] = [(); 2].map(|()| add(&list, "a").number);
    let new = split(&list, one);
    let file = list.folder().join("splits");
    let before = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    assert!(sofya_kernel::output(Command::new("mkfifo").arg(&file)).unwrap().status.success());
    thread::scope(|scope| {
        let reader = scope.spawn(|| windows(&list.read_windows().unwrap()));
        let mut pipe = File::options().write(true).open(&file).unwrap(); // once the reader is there
        fs::remove_file(&file).unwrap();
        fs::write(&file, &before).unwrap();
        let newer = split(&list, two);
        pipe.write_all(&before).unwrap();
        drop(pipe);
        assert_eq!(reader.join().unwrap(), [vec![one, new], vec![two, newer]]);
    });
}

/// This process says that it's the server of a pane, whose shell is over. The window is hidden until `back`.
fn retire(list: &List, number: u32) -> impl Sized + use<> {
    let place = list.place(number);
    fs::write(&place.lock, format!("{} 1 1", std::process::id())).unwrap();
    assert!(list.retire(number).unwrap());
    listen(&place.socket).unwrap()
}

fn back(list: &List, number: u32, server: impl Sized) {
    drop(server);
    fs::remove_file(list.place(number).socket).unwrap();
    list.wake(number).unwrap();
}

fn now(list: &List) -> Vec<Vec<u32>> {
    windows(&list.read_windows().unwrap())
}

fn pane(list: &List, number: u32) -> Pane {
    list.read_all().unwrap().into_iter().find(|pane| pane.number == number).unwrap()
}

/// As when a window with no width is divided.
#[test]
fn a_share_that_is_no_number_leaves_all_windows_as_they_are() {
    let home = Home::new("share");
    let list = home.list();
    let [one, two] = [(); 2].map(|()| add(&list, "a").number);
    let new = split(&list, one);
    list.share(one, new, f64::NAN).unwrap().unwrap();
    let newer = list.split(Spot { share: f64::NAN, ..beside(two) }, |_| Pane::default()).unwrap().unwrap().number;
    assert_eq!(now(&list), [[one, new], [two, newer]]);
}

#[test]
fn a_pane_that_is_over_while_others_come_and_go_has_their_name_and_place_when_it_is_back() {
    let home = Home::new("half-over");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    let new = split(&list, one);
    let server = retire(&list, new);
    assert_eq!(now(&list), [[one], [two], [three]]);
    list.join(three, beside(one)).unwrap().unwrap();
    assert!(list.swap(one, two).unwrap() && list.name_window(three, "y").unwrap());
    back(&list, new, server);
    assert_eq!(now(&list), [vec![two], vec![one, three, new]]);
    let [here, over] = [one, new].map(|number| pane(&list, number));
    assert_eq!((here.name, here.order), (over.name, over.order));
    assert_eq!(pane(&list, new).name, "y");
}

/// The file may say so after an older version gave a name to the session of only one of them.
#[test]
fn panes_of_two_sessions_are_two_windows_and_the_next_change_says_so() {
    let home = Home::new("strays");
    let list = home.list();
    let [one, two, other] = ["a", "a", "b"].map(|session| add(&list, session).number);
    let new = split(&list, one);
    let second = format!(r#"{{"down":0.5,"first":{other},"second":{new}}}"#);
    let text = format!(r#"{{"windows":[{{"shape":{{"across":0.5,"first":{one},"second":{second}}}}}]}}"#);
    fs::write(list.folder().join("splits"), text).unwrap();
    assert_eq!(now(&list), [vec![one, new], vec![two], vec![other]]);
    list.join(two, beside(new)).unwrap().unwrap();
    assert_eq!(now(&list), [vec![one, new, two], vec![other]]);
    let (_, splits) = list.read_windows().unwrap();
    assert!(!splits.shapes().any(|shape| shape.has(other)));
}

/// Whatever showed with it would be out of sight too.
#[test]
fn a_pane_that_is_out_of_sight_shares_no_window_until_it_is_back() {
    let home = Home::new("out-of-sight");
    let list = home.list();
    // A plain terminal, as the one that an ssh began in.
    let plain = Pane { session: "a".into(), automatic: Some("a".into()), ..Pane::default() };
    let one = list.add(|_| Ok::<_, io::Error>(plain)).unwrap().number;
    assert!(list.cover(one, true).unwrap());
    let two = add(&list, "a").number;
    let why = [
        list.split(beside(one), |_| Pane::default()).unwrap().unwrap_err(),
        list.join(two, beside(one)).unwrap().unwrap_err(),
        list.join(one, beside(two)).unwrap().unwrap_err(),
        list.alone(one).unwrap().unwrap_err(),
    ];
    assert!(why.iter().all(|why| why.contains("out of sight")), "{why:?}");
    assert_eq!(now(&list), [[one], [two]]);
    assert!(pane(&list, one).covered);
}

#[test]
fn a_pane_that_cannot_be_read_is_not_said_to_be_gone_and_stays_in_its_window() {
    let home = Home::new("lost");
    let list = home.list();
    let [one, two, three] = [(); 3].map(|()| add(&list, "a").number);
    let new = split(&list, one);
    let file = list.place(new).file;
    let before = fs::read(&file).unwrap();
    fs::write(&file, "{\"sess").unwrap();
    let unread = format!("%{new} can't be read");
    assert_eq!(list.name_window(new, "x").unwrap_err().to_string(), unread);
    assert_eq!(list.break_off(new).unwrap().unwrap_err(), unread);
    assert_eq!(list.join(new, beside(two)).unwrap().unwrap_err(), unread);
    list.join(three, beside(one)).unwrap().unwrap();
    assert!(list.swap(one, two).unwrap());
    fs::write(&file, before).unwrap();
    assert_eq!(now(&list), [vec![two], vec![one, three, new]]);
}

#[test]
fn a_new_shell_has_nothing_of_the_one_that_it_was_copied_from() {
    let home = Home::new("copy");
    let list = home.list();
    let one = add(&list, "a").number;
    let conversation = Some(Conversation::default());
    let old = |pane: &mut Pane| {
        (pane.covered, pane.way, pane.visited, pane.ended) = (true, true, 9, Some(1));
        pane.conversation.clone_from(&conversation);
    };
    assert!(list.edit(one, old).unwrap());
    let new = list.split(beside(one), Clone::clone).unwrap().unwrap();
    let Pane { covered, way, holder, visited, ended, conversation: its, .. } = pane(&list, new.number);
    assert_eq!((covered, way, holder, visited, ended, its), (false, false, None, 0, None, None));
    assert_eq!(pane(&list, one).conversation, conversation, "and that one keeps its own");
}

/// The ssh that goes on from there would be out of sight with whatever comes back beside it.
#[test]
fn a_pane_that_shares_a_window_is_never_covered_even_while_the_other_is_over() {
    let home = Home::new("cover-beside");
    let list = home.list();
    let plain = Pane { session: "a".into(), automatic: Some("a".into()), ..Pane::default() };
    let one = list.add(|_| Ok::<_, io::Error>(plain)).unwrap().number;
    let new = split(&list, one);
    assert!(!list.cover(one, true).unwrap());
    let server = retire(&list, new);
    assert!(!list.cover(one, true).unwrap() && !list.cover_again(one).unwrap());
    back(&list, new, server);
    assert_eq!(now(&list), [[one, new]]);
    list.remove(new).unwrap();
    assert!(list.cover(one, true).unwrap() && list.cover_again(one).unwrap(), "it's alone now");
}
