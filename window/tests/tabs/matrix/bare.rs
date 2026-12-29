//! A machine that has no Sofya, with a shell and an sshd as they come: what the shell says is what brings the question.

use super::*;

#[test]
#[ignore = "only a real ssh has such a machine: just test-far"]
fn a_machine_that_has_none_gets_it_with_a_yes_and_not_for_another_user_there() {
    let (mut app, _way) = open("m-bare");
    let kits = app.folder.join("kits");
    fs::create_dir(&kits).unwrap();
    for file in fs::read_dir(real().join("kits")).unwrap().map(Result::unwrap) {
        fs::copy(file.path(), kits.join(file.file_name())).unwrap();
    }
    let has = |who| on(who, "ls .local/bin 2>/dev/null");
    fs::write(app.folder.join("leave"), "").unwrap(); // a yes, to all that it asks
    let asked = app.folder.join("asked");

    app.say("text ssh bare");
    assert_eq!(app.heard("bare", "whoami"), "root");
    app.say("text su - me");
    assert_eq!(app.heard("bare-me", "whoami"), "me");
    app.say("text sofya");
    thread::sleep(Duration::from_secs(3));
    assert_eq!(
        (app.panes(), asked.exists(), has("bare"), has("bare-me")),
        (vec![1], false, String::new(), String::new())
    );

    app.say("text exit");
    assert_eq!(app.heard("bare", "whoami"), "root");
    app.say("text sofya");
    until("the tab is of that machine", || app.panes() == [far(1, 1)], || app.shows());
    assert_eq!(fs::read_to_string(asked).unwrap(), "Put Sofya on bare?");
    assert_eq!(app.heard("bare", "echo $SOFYA_PANE"), "%1");
    assert_eq!((has("bare").as_str(), has("bare-me").as_str()), ("sofya\nsofya-server", ""));
}
