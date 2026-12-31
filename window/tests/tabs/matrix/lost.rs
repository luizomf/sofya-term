//! A connection that goes silent, as when a laptop goes to another network, and what the machine at the other side does
//! meanwhile with the panes of its tabs.

use super::*;

/// Longer than it takes the relay there to give up a silent app, and its ssh to end.
const FOR_LONG: Duration = Duration::from_secs(70);

fn until_there(what: &str, wanted: &(Vec<String>, usize)) {
    let end = Instant::now() + FOR_LONG;
    while there("bash") != *wanted {
        assert!(Instant::now() < end, "{what}: {:?}", there("bash"));
        thread::sleep(Duration::from_millis(500));
    }
}

/// The machine didn't hear that the tab closed, and there's no tab left to press Enter in.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn the_last_tab_of_a_machine_that_closes_in_the_silence_ends_there_once_there_is_a_way() {
    let (mut app, way) = open("m-owed");
    let here = app.names().remove(0);
    // For less time than either side takes to notice, and for more.
    for lasts in [5, 40] {
        app.go(false, "bash", "bash");
        app.until_names("a tab there", &[&here, "home@1"]);
        app.heard("bash", "true");
        way.cut(Cut::Silent);
        thread::sleep(Duration::from_millis(300));
        app.close_tab();
        app.until_names("closed", &[&here]);
        thread::sleep(Duration::from_secs(lasts));
        assert_eq!(there("bash"), (vec!["home".into()], 1), "nobody told it");
        way.mend();
        let mended = Instant::now();
        until_there("the shell of a closed tab goes on there", &(vec![], 0));
        println!("silent for {lasts} s: over {:.0?} after there was a way again", mended.elapsed());
    }
}

/// The app that went through it is gone, and the machine didn't hear that. The last list of tabs that it got still has
/// the pane.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_window_on_the_way_to_a_third_machine_shows_there_once_nobody_is_left_to_go_back_to_it() {
    let (mut app, way) = open("m-lost");
    app.go(true, "bash", "bash");
    app.until_names("the second", &["home@1"]);
    app.heard("bash", "true");
    app.go(true, "zsh", "zsh");
    app.until_names("the third", &["home@2"]);
    app.heard("zsh", "true");
    until_there("the one on the way is out of sight", &(vec![], 1));
    way.cut(Cut::Silent);
    app.process.kill().unwrap();
    app.process.wait().unwrap();
    let began = Instant::now();
    until_there("a window that runs an ssh is in no list", &(vec!["home".into()], 1));
    println!("it shows {:.0?} after the app went", began.elapsed());
    assert_eq!(running("bash", "[s]sh zsh"), 1, "and nothing ended");

    way.mend();
    app.process = App::start(&app.folder);
    until_there("it's as it was once the app is back", &(vec![], 1));
    app.heard("zsh", "true");
    app.back();
    app.until_names("one step back", &["home@1"]);
    until_there("where it shows", &(vec!["home".into()], 1));
    assert_eq!(app.heard("zsh", "echo $SOFYA_PANE"), "", "at the prompt of the ssh there");
}
