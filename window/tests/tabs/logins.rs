//! How often the app connects to a machine that accepts its user but has no Sofya any more, and to one that is slow to
//! answer. As in far.rs, each machine is a folder.

use super::{far::until, *};

/// Each try is a login in the log of that machine, for as long as the tab is there.
#[test]
fn a_tab_of_a_machine_that_lost_its_sofya_logs_in_a_few_times_and_then_when_its_user_asks() {
    let (mut app, machines) = App::with_machines("lost", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    let server = there.list.process(1).unwrap();

    let logins = app.folder.join("logins");
    let count = || fs::read(&logins).map_or(0, |all| all.len());
    there.take_over(&format!("case \"$*\" in *--orders*) echo >> {}; esac; exit 127", logins.display()));
    there.cut();
    thread::sleep(Duration::from_millis(300));
    there.mend();
    thread::sleep(Duration::from_secs(32));
    let few = count();
    assert!((2..=5).contains(&few), "it may be only a moment, and not for ever: {few}");

    app.enter();
    until("Enter asks at once", || count() == few + 1, || count().to_string());
    thread::sleep(Duration::from_secs(4));
    assert_eq!(count(), few + 1, "and once");
    there.take_over("exec $REAL \"$@\"");
    app.enter();
    assert_eq!(app.place(), there.home(), "it's back once somebody asks");
    assert_eq!(there.list.process(1).unwrap(), server, "with what ran there");
}

/// Each Enter once began another ssh in place of the one that was about to get there.
#[test]
fn enter_while_a_slow_machine_answers_does_not_keep_it_from_coming_back() {
    let (mut app, machines) = App::with_machines("slow", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), there.home());

    there.take_over("sleep 4; exec $REAL \"$@\"");
    there.cut();
    thread::sleep(Duration::from_millis(300));
    there.mend();
    let began = Instant::now();
    // Before there's a connection only Enter does anything, and what is typed after that arrives.
    let came = there.home().join("came");
    while !came.exists() {
        assert!(began.elapsed() < Duration::from_secs(20), "it never came back");
        app.say(&format!("text : > {}", came.display()));
        thread::sleep(Duration::from_secs(1));
    }
}

/// A machine whose Sofya says its first line and leaves let the ssh in for nothing, as one that has none.
#[test]
fn a_machine_that_answers_and_leaves_at_once_gets_a_few_logins_and_not_one_each_second() {
    let (mut app, machines) = App::with_machines("brief", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);

    let logins = app.folder.join("logins");
    let count = || fs::read(&logins).map_or(0, |all| all.len());
    let brief = "case \"$*\" in *--orders*) echo >> {}; $REAL \"$@\" < /dev/null; exit 0;; esac; exit 127";
    there.take_over(&brief.replace("{}", &logins.display().to_string()));
    there.cut();
    thread::sleep(Duration::from_millis(300));
    there.mend();
    thread::sleep(Duration::from_secs(32));
    let few = count();
    assert!((2..=6).contains(&few), "a few times, and not for ever: {few}");
}
