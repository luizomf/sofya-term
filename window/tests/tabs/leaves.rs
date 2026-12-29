//! An agent that leaves, where no shell says what goes on, as at the other end of an ssh: what comes after it there is of any
//! other program.

use super::*;

/// It says how it is, and takes that back as it leaves. What it's done with is in a file. Before that comes what a shell says of
/// the ssh that it runs, whose end it never sees here.
const AGENT: &str = r#"
printf '\033]133;C\a'
say() { printf '\033]7501;%s\a' "$1"; }
say 'state=idle:app=agent'
echo ready >> "$1"
read -r _
say 'state=working'
say 'state=done'
echo answered >> "$1"
read -r _
say 'state=clear'
echo left >> "$1"
"#;

#[test]
fn a_notification_after_an_agent_left_is_not_taken_for_its_answer() {
    let mut app = App::open("leaves");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    let [agent, log, oven] = ["agent", "log", "oven"].map(|name| app.folder.join(name));
    fs::write(&agent, AGENT).unwrap();
    let until_logged = |line: &str| {
        let read = || fs::read_to_string(&log).unwrap_or_default();
        far::until(line, || read().ends_with(&format!("{line}\n")), read);
        thread::sleep(Duration::from_millis(1500)); // so that nothing is in doubt, and the app knows
    };
    app.say("focus");
    app.say(&format!("text /bin/sh {} {}", agent.display(), log.display()));
    until_logged("ready");
    app.say("text go");
    until_logged("answered");
    app.say("text leave");
    until_logged("left");
    let bakes = format!("until [ -e {} ]; do sleep 0.05; done", oven.display());
    app.say(&format!("text {bakes}; printf '\\033]777;notify;Oven;Ready\\a'"));
    app.open_tab();
    app.until_the_shell_answers();
    fs::write(oven, "").unwrap();
    far::until("the oven", || !app.called().is_empty(), || "nothing was said of it".into());
    let called = app.called();
    assert!(called.len() == 1 && called[0].starts_with("1|Oven|") && called[0].ends_with("|Ready"), "{called:?}");
}
