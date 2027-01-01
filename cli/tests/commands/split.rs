//! Windows with several shells side by side: a command does something to one shell, or says which ones there are.

use sofya_cli::{News, hear};
use sofya_panes::{Side, Spot};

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
    let spot = Spot { of, whole: false, side, share: 0.5 };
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
    let wanted = format!("sofya: notes:2 is 3 shells, say which one: {all}");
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
    assert!(line.starts_with(&format!("notes:2 {one} awake ")) && line.ends_with(" (three) [3 panes]"), "{line}");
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
    let mut next = || loop {
        if let Some(splits) = hear::<News>(&mut said).unwrap().splits {
            return splits.shapes().map(sofya_panes::Shape::panes).collect::<Vec<_>>();
        }
    };
    assert_eq!(next(), [numbers.to_vec()], "from the first line");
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
