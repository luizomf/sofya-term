//! Windows with several shells side by side: a command does something to one shell, or says which ones there are.

use std::sync::mpsc;

use sofya_cli::{News, hear};
use sofya_panes::{Shape, Side, Spot, Windows};

use super::*;

/// `notes` has a window alone, one of three shells, and another alone. Returns the three.
fn three(name: &str) -> (Home, [String; 3]) {
    let home = Home::new(name);
    home.run(&["new-session", "-d", "-s", "notes", "cat"]).unwrap();
    for _ in 1..3 {
        home.run(&["new-window", "-d", "-t", "notes", "cat"]).unwrap();
    }
    let middle = home.panes()[1].number;
    let second = split(&home, middle, Side::Right);
    let third = split(&home, second, Side::Down);
    (home, [middle, second, third].map(|pane| format!("%{pane}")))
}

/// Another shell beside this one, which runs.
fn split(home: &Home, of: u32, side: Side) -> u32 {
    let spot = Spot { of, whole: false, with: None, side, share: 0.5 };
    let pane = home
        .list
        .split(spot, |beside| Pane { command: vec!["cat".into()], rerun: true, ..beside.clone() })
        .unwrap()
        .unwrap();
    home.run(&["respawn-window", "-k", "-t", &format!("%{}", pane.number)]).unwrap();
    pane.number
}

/// The program that a shell shows: where one program has all the commands, as in `BusyBox`, it's that one.
fn program(home: &Home, pane: &str) -> String {
    let mut program = String::new();
    home.until("a program", || {
        program = home.run(&["display", "-p", "-t", pane, "#{pane_current_command}"]).unwrap();
        ["cat", "busybox"].contains(&program.as_str())
    });
    program
}

#[test]
fn what_is_done_to_one_shell_refuses_a_window_of_several_and_names_them() {
    let (home, [one, two, three]) = three("split-refused");
    let all = [&one, &two, &three].map(|pane| format!("{pane} {}", program(&home, pane))).join(", ");
    let wanted = format!("sofya: notes:2 has 3 splits, say which one: {all}");
    for line in [
        &["type", "-t", "notes:2", "x"][..],
        &["type", "-t", "notes:2", "--enter", "--no-wait", "x"],
        &["send-keys", "-t", "notes:2", "x"],
        &["wait-window", "-t", "notes:2", "--timeout", "1"],
        &["capture-pane", "-p", "-t", "notes:2"],
        &["kill-window", "-t", "notes:2"],
        &["kill-pane", "-t", "notes:2"],
        &["sleep-window", "-t", "notes:2"],
        &["respawn-window", "-k", "-t", "notes:2"],
        &["display", "-p", "-t", "notes:2", "#{pane_id}"],
    ] {
        assert_eq!(home.run(line), Err((1, wanted.clone())), "{line:?}");
    }
    assert_eq!(home.panes().len(), 5);
    assert!(home.panes().iter().all(|pane| home.list.is_awake(pane.number)), "and nothing was done to any");
    // The way to each is its number, or its place in the window.
    assert_eq!(home.run(&["display", "-p", "-t", "notes:2.3", "#{pane_id}"]), Ok(three.clone()));
    home.run(&["type", "-t", "notes:2.2", "--enter", "--no-wait", "hello"]).unwrap();
    home.until("the words", || home.run(&["capture-pane", "-p", "-t", &two]).unwrap().contains("hello"));
    for other in [&one, &three] {
        assert!(!home.run(&["capture-pane", "-p", "-t", other]).unwrap().contains("hello"));
    }
    let (code, why) = home.run(&["capture-pane", "-p", "-t", "notes:2.0"]).unwrap_err();
    assert!(code == 1 && why.contains("notes:2"), "{why}");
}

#[test]
fn only_the_shell_that_is_named_ends_or_sleeps_and_the_others_stay_together() {
    let (home, [one, two, three]) = three("split-ends");
    home.run(&["kill-window", "-t", &one]).unwrap();
    assert_eq!(home.run(&["list-panes", "-t", "notes:2", "-F", "#D"]), Ok(format!("{two}\n{three}")));
    home.run(&["sleep-window", "-t", &two]).unwrap();
    let line = |pane: &str| home.run(&["display", "-p", "-t", pane, "#{window_index}.#{pane_index} #{window_asleep}"]);
    assert_eq!([line(&two), line(&three)], [Ok("2.1 0".into()), Ok("2.2 0".into())], "one of its shells goes on");
    let own = |pane: &str| home.run(&["display", "-p", "-t", pane, "#{pane_asleep}"]);
    assert_eq!([own(&two), own(&three)], [Ok("1".into()), Ok("0".into())]);
    // With no -t it's the one where it was typed.
    let number = three.trim_start_matches('%').parse().ok();
    home.run_in(number, &["kill-window"]).unwrap();
    let left = home.panes();
    assert_eq!(left.len(), 3);
    assert!(left.iter().any(|pane| format!("%{}", pane.number) == two));
    home.run(&["kill-session", "-t", "notes"]).unwrap();
    assert_eq!(home.panes().len(), 0, "and a session ends with all that it has");
}

#[test]
fn what_is_about_a_window_takes_all_of_it() {
    let (home, [one, two, three]) = three("split-whole");
    home.run(&["rename-window", "-t", "notes:2", "three"]).unwrap();
    home.run(&["has-session", "-t", "notes:2"]).unwrap();
    assert_eq!(home.run(&["ls"]), Ok("notes: 3 windows, 3 awake".into()));
    let windows = home.run(&["list-windows", "-t", "notes", "-F", "#I #D #W #{window_panes} #{session_windows}"]);
    let lines: Vec<String> = windows.unwrap().lines().map(Into::into).collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1], format!("2 {one} three 3 3"));
    let panes = home.run(&["list-panes", "-t", "notes:2", "-F", "#{window_index}.#{pane_index} #D #W"]);
    assert_eq!(panes, Ok(format!("2.1 {one} three\n2.2 {two} three\n2.3 {three} three")));
    let plain = home.run(&["list-panes", "-t", &two]).unwrap();
    assert!(plain.starts_with(&format!("notes:2.1 {one} awake ")), "{plain}");
    let plain = home.run(&["list-windows", "-t", "notes"]).unwrap();
    let line = plain.lines().nth(1).unwrap();
    let each = format!(" (three) [3 panes]: {one} working, {two} working, {three} working");
    assert!(line.starts_with(&format!("notes:2 {one} awake ")) && line.ends_with(&each), "{line}");
    home.run(&["swap-window", "-s", "notes:2", "-t", "notes:1"]).unwrap();
    let order = home.run(&["list-panes", "-s", "-t", "notes", "-F", "#{window_index}.#{pane_index} #D"]).unwrap();
    let order: Vec<_> = order.lines().take(4).map(ToOwned::to_owned).collect();
    assert_eq!(order[..3], [format!("1.1 {one}"), format!("1.2 {two}"), format!("1.3 {three}")]);
    assert!(order[3].starts_with("2.1 "));
}

#[test]
fn another_machine_hears_which_windows_are_one_each_time_that_it_changes() {
    let (home, [one, two, three]) = three("split-news");
    let numbers = [&one, &two, &three].map(|pane| pane.trim_start_matches('%').parse::<u32>().unwrap());
    let mut relay = home.command(None, &["relay"]);
    let mut relay = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
    let mut said = relay.stdout.take().unwrap();
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(news) = hear::<News>(&mut said) {
            let Some(splits) = news.splits else { continue };
            let _ = tell.send(splits.shapes().map(Shape::panes).collect::<Vec<_>>());
        }
    });
    let next = || told.recv_timeout(PATIENCE).expect("it never told of a change");
    assert_eq!(next(), [numbers.to_vec()], "from the first line");
    let file = home.list.folder().join("splits");
    let whole = fs::read(&file).unwrap();
    sofya_panes::replace(&file, b"{\"win").unwrap();
    assert_eq!(next(), Vec::<Vec<u32>>::new(), "each is alone there too while the file makes no sense");
    sofya_panes::replace(&file, &whole).unwrap();
    assert_eq!(next(), [numbers.to_vec()]);
    home.list.break_off(numbers[0]).unwrap().unwrap();
    assert_eq!(next(), [numbers[1..].to_vec()]);
    home.list.break_off(numbers[1]).unwrap().unwrap();
    assert_eq!(next(), Vec::<Vec<u32>>::new(), "and when none is left");
    relay.kill().unwrap();
    relay.wait().unwrap();
}

/// Then a place may be that of another shell, and only a number is sure.
#[test]
fn while_nobody_can_tell_which_windows_are_split_only_a_number_says_which_shell() {
    let (home, [one, two, _]) = three("split-damage");
    fs::write(home.list.folder().join("splits"), "{\"win").unwrap();
    for target in ["notes:2", "notes:2.1", "notes:1", ".1"] {
        let (_, why) = home.run_in(Some(1), &["kill-window", "-t", target]).unwrap_err();
        assert!(why.contains("can't be read") && why.ends_with("say which one by its %NUMBER"), "{target}: {why}");
    }
    assert_eq!(home.panes().len(), 5);
    assert!(home.run(&["ls"]).unwrap().starts_with("notes: 5 windows"));
    assert_eq!(home.run(&["display", "-p", "-t", &two, "#D #I #{window_panes}"]), Ok(format!("{two} 3 1")));
    home.run(&["kill-window", "-t", &one]).unwrap();
    assert_eq!(home.panes().len(), 4);
    assert_eq!(home.file("panes/splits"), "{\"win", "and the file stays for who can read it");
}

/// A script would take the windows of somebody apart who only went back to an older version for a while.
#[test]
fn only_a_person_begins_again_the_file_of_what_is_split() {
    let (home, [one, ..]) = three("split-again");
    let file = home.list.folder().join("splits");
    let kept = || fs::read_to_string(file.with_extension("unread")).unwrap_or_default();
    for line in [&["split-window", "-d", "-t", &one, "cat"][..], &["join-pane", "-d", "-s", "%1", "-t", &one]] {
        fs::write(&file, "{\"win").unwrap();
        let (_, why) = home.run(line).unwrap_err();
        assert!(why.contains("panes/splits") && why.contains("a person who splits one"), "{why}");
        assert_eq!((home.file("panes/splits"), kept()), ("{\"win".into(), String::new()));
        assert_eq!(home.by_hand(Some(1), line).0, 0);
        assert_eq!(kept(), "{\"win");
        assert!(!home.panes().is_empty() && home.list.read_windows().unwrap().1.damage().is_none());
        fs::remove_file(file.with_extension("unread")).unwrap();
    }
    assert!(drawn(&home, &one).contains("%1"), "{}", drawn(&home, &one));
}

/// The shells of a window as text, with how much of the room each half has.
fn drawn(home: &Home, pane: &str) -> String {
    fn draw(shape: &Shape) -> String {
        match shape {
            Shape::One(number) => format!("%{number}"),
            Shape::Two(two) => {
                let (first, second) = (draw(&two.first), draw(&two.second));
                format!("({first} {:.2}{} {second})", two.share, if two.down { "-" } else { "|" })
            }
        }
    }
    let (panes, splits) = home.list.read_windows().unwrap();
    let windows = Windows::of(&panes, &splits);
    let number = pane.trim_start_matches('%').parse().unwrap();
    draw(&windows.of_pane(number).unwrap().shape)
}

fn open(home: &Home, line: &[&str]) -> String {
    home.run(&[line, &["-dP", "-F", "#{pane_id}", "cat"]].concat()).unwrap()
}

/// Its place in the window is that of another one after the next split beside the same shell.
#[test]
fn what_split_window_prints_is_still_that_shell_after_another_split() {
    let home = Home::new("split-says");
    open(&home, &["new-session", "-s", "notes"]);
    let split = || home.run(&["split-window", "-hdP", "-t", "%1", "cat"]).unwrap();
    let (first, second) = (split(), split());
    assert_eq!(drawn(&home, "%1"), "((%1 0.50| %3) 0.50| %2)", "the second is between them");
    home.run(&["kill-pane", "-t", &first]).unwrap();
    assert_eq!(drawn(&home, "%1"), "(%1 0.50| %3)");
    assert_eq!((first, second), ("%2".into(), "%3".into()));
}

#[test]
fn split_window_puts_a_shell_where_tmux_does() {
    let home = Home::new("split-window");
    let one = open(&home, &["new-session", "-s", "notes"]);
    assert_eq!(open(&home, &["split-window", "-t", "notes"]), "%2");
    assert_eq!(drawn(&home, &one), "(%1 0.50- %2)", "below, unless it says otherwise");
    assert_eq!(open(&home, &["splitw", "-h", "-l", "30%", "-t", "%1"]), "%3");
    assert_eq!(open(&home, &["split-window", "-hb", "-l", "20", "-t", "%2"]), "%4");
    assert_eq!(drawn(&home, &one), "((%1 0.70| %3) 0.50- (%4 0.25| %2))");
    assert_eq!(open(&home, &["split-window", "-hf", "-p", "20", "-t", "%3"]), "%5");
    assert_eq!(drawn(&home, &one), "(((%1 0.70| %3) 0.50- (%4 0.25| %2)) 0.80| %5)", "beside all of them");
    let size = |pane: &str| home.panes().into_iter().find(|one| format!("%{}", one.number) == pane).unwrap().size;
    assert_eq!(
        [size("%1"), size("%2"), size("%3"), size("%4")].map(Option::unwrap),
        [[80, 24], [80, 12], [24, 24], [20, 12]]
    );

    // One that only waits for its user sleeps until they come, and is beside the one where this was typed.
    let typed = home.run_in(Some(2), &["split-window", "-d", "-P"]).unwrap();
    assert_eq!(typed, "%6");
    assert!(!home.list.is_awake(6), "{}", drawn(&home, &one));
    assert!(home.panes().iter().all(|pane| pane.kept), "a command made them, so closing a tab ends none");

    for (line, why) in [
        (&["-t", "notes:1", "-h", "-v"][..], "only one of them"),
        (&["-t", "%3", "-h", "-l", "300"], "there's no room for that beside %3: it has 24 columns"),
        (&["-t", "%3", "-h", "-l", "20"], "there's no room for that beside %3: it has 24 columns"),
        (&["-t", "%3", "-l", "many"], "a size is a number, or as 30%, and not many"),
        (&["-t", "notes:7"], "there's no window 7"),
    ] {
        let (_, said) = home.run(&[&["split-window", "-d"][..], line].concat()).unwrap_err();
        assert!(said.contains(why), "{line:?}: {said}");
    }
    assert_eq!(home.panes().len(), 6, "and nothing began");
}

#[test]
fn a_shell_leaves_its_window_and_goes_beside_another() {
    let (home, [one, two, three]) = three("split-moves");
    assert_eq!(home.run(&["break-pane", "-dP", "-s", &two, "-n", "apart"]), Ok("notes:4".into()));
    assert_eq!((drawn(&home, &one), drawn(&home, &two)), (format!("({one} 0.50| {three})"), two.clone()));
    assert_eq!(home.run(&["display", "-p", "-t", &two, "#W"]), Ok("apart".into()));
    home.run(&["join-pane", "-d", "-h", "-b", "-l", "40%", "-s", &two, "-t", &three]).unwrap();
    assert_eq!(drawn(&home, &one), format!("({one} 0.50| ({two} 0.40| {three}))"));
    for small in [["-h", "1"], ["-v", "1"], ["-h", "99%"]] {
        let (code, why) =
            home.run(&["join-pane", "-d", small[0], "-l", small[1], "-s", "notes:1", "-t", &one]).unwrap_err();
        assert!(code == 1 && why.contains("there's no room"), "{why}");
    }
    home.run(&["move-pane", "-d", "-f", "-s", &one, "-t", &one]).unwrap_err();
    home.run(&["move-pane", "-d", "-f", "-s", &one, "-t", &two]).unwrap();
    assert_eq!(drawn(&home, &one), format!("(({two} 0.40| {three}) 0.50- {one})"), "inside of its window too");
    assert_eq!(home.run(&["list-windows", "-t", "notes", "-F", "#{window_panes}"]), Ok("1\n3\n1".into()));

    let (code, why) = home.run(&["break-pane", "-d", "-s", "notes:1"]).unwrap_err();
    assert!(code == 1 && why.contains("alone in its window"), "{why}");
    home.run(&["new-session", "-d", "-s", "other", "cat"]).unwrap();
}

/// A tab is a session, so that is how a shell goes to another tab.
#[test]
fn a_shell_goes_beside_one_of_another_session_and_a_session_with_none_left_is_gone() {
    let (home, [one, two, three]) = three("split-sessions");
    home.run(&["new-session", "-d", "-s", "other", "cat"]).unwrap();
    home.run(&["rename-window", "-t", "other", "there"]).unwrap();
    let pane = |number: &str| home.panes().into_iter().find(|pane| format!("%{}", pane.number) == number).unwrap();
    home.list.change(|panes| panes.iter_mut().for_each(|pane| pane.kept = false)).unwrap();
    home.run(&["join-pane", "-d", "-h", "-s", &one, "-t", "other"]).unwrap();
    let last = home.panes().iter().map(|pane| pane.number).max().unwrap();
    assert_eq!(drawn(&home, &one), format!("(%{last} 0.50| {one})"));
    assert_eq!(drawn(&home, &two), format!("({two} 0.50- {three})"), "the others stay together");
    let moved = pane(&one);
    assert_eq!((moved.session.as_str(), moved.name.as_str()), ("other", "there"), "with the name of its window");
    assert!(moved.kept && !pane(&two).kept, "a command took it there, so closing a tab ends it in none");
    assert_eq!(home.run(&["display", "-p", "-t", &one, "#{session_windows}"]), Ok("1".into()));

    for number in [&one, &format!("%{last}")] {
        home.run(&["join-pane", "-d", "-s", number, "-t", "notes:1"]).unwrap();
    }
    assert_eq!(home.run(&["list-sessions", "-F", "#S"]), Ok("notes".into()));
}

#[test]
fn resize_pane_moves_the_line_that_tmux_would() {
    let (home, [one, two, three]) = three("split-resize");
    // As an app shows them, in a window of 100 columns and 40 rows.
    let show = || {
        let (panes, splits) = home.list.read_windows().unwrap();
        let windows = Windows::of(&panes, &splits);
        for (number, [(_, wide), (_, high)]) in windows.of_pane(2).unwrap().shape.places() {
            let size = [100.0 * wide, 40.0 * high].map(|size| format!("{size:.0}").parse().unwrap());
            home.list.edit(number, |pane| pane.size = Some(size)).unwrap();
        }
    };
    let all = |across: &str, down: &str| format!("({one} {across}| ({two} {down}- {three}))");
    let resize = |line: &[&str]| {
        show();
        home.run(&[&["resize-pane"][..], line].concat())
    };
    resize(&["-t", &one, "-R", "10"]).unwrap();
    assert_eq!(drawn(&home, &one), all("0.60", "0.50"));
    resize(&["-t", &three, "-L", "20"]).unwrap();
    assert_eq!(drawn(&home, &one), all("0.40", "0.50"), "the line before the last one goes to the left too");
    resize(&["-t", &three, "-y", "10"]).unwrap();
    assert_eq!(drawn(&home, &one), all("0.40", "0.75"));
    resize(&["-t", &two, "-U"]).unwrap();
    assert_eq!(drawn(&home, &one), all("0.40", "0.72"));
    resize(&["-t", &one, "-x", "30%"]).unwrap();
    assert_eq!(drawn(&home, &one), all("0.30", "0.72"));
    resize(&["-t", &one, "-L", "500"]).unwrap();
    assert_eq!(drawn(&home, &one), all("0.10", "0.72"), "and never to nothing");
    for (line, why) in [
        (&["-t", "notes:1", "-L"][..], "nothing is beside"),
        (&["-t", &one, "-D"], "nothing is above or below"),
        (&["-t", &one, "-Z"], "only a person"),
        (&["-t", &one], "wants a side"),
        (&["-t", &one, "-L", "far"], "and not far"),
        (&["-t", "notes:2", "-L"], "has 3 splits"),
    ] {
        let (_, said) = resize(line).unwrap_err();
        assert!(said.contains(why), "{line:?}: {said}");
    }
}

/// Nobody typed this, and the keyboard is where its user is.
#[test]
fn select_pane_moves_nobody_for_a_script() {
    let (home, [one, ..]) = three("split-select");
    let (code, why) = home.run(&["select-pane", "-t", &one]).unwrap_err();
    assert!(code == 1 && why.contains("the keyboard of a person"), "{why}");
}
