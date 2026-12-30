//! A link that goes silent, as when a laptop goes to another network, and what the machine at the other side keeps meanwhile of the
//! tabs that came there.

use super::*;

/// Longer than a relay there takes to give up whoever says nothing, and than its ssh takes to end.
const FOR_LONG: Duration = Duration::from_secs(70);

fn until_there(what: &str, wanted: &(Vec<String>, usize)) {
    let end = Instant::now() + FOR_LONG;
    while there("bash") != *wanted {
        assert!(Instant::now() < end, "{what}: {:?}", there("bash"));
        thread::sleep(Duration::from_millis(500));
    }
}

/// No tab is left to press Enter in, and nobody there heard that it closed.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn the_last_tab_of_a_machine_that_closes_in_the_silence_ends_there_once_there_is_a_way() {
    let (mut app, way) = open("m-owed");
    let here = app.names().remove(0);
    // For less than either side takes to notice, and for more.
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
