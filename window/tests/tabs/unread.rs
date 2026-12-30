//! How the app begins when nobody can tell what its file of the tabs says.

use super::{far::until, *};

#[test]
fn a_file_of_the_tabs_that_makes_no_sense_is_kept_and_what_runs_has_a_tab() {
    let mut app = App::open("unread");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.open_tab();
    app.until("another", &[&first, &format!("{first}-2")], 2);
    app.until_the_shell_answers();
    let (file, aside) = (app.folder.join("windows.json"), app.folder.join("windows.unread"));
    // How many tabs each of its windows has, by the file.
    let tabs = || {
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap_or_default()).unwrap_or_default();
        let windows = saved["windows"].as_array().cloned().unwrap_or_default();
        windows.iter().map(|window| window["tabs"].as_array().unwrap().len()).collect::<Vec<_>>()
    };
    for can_keep in [true, false] {
        app.process.kill().unwrap();
        app.process.wait().unwrap();
        fs::write(&file, "{\"windows\": [{").unwrap();
        if !can_keep {
            fs::remove_file(&aside).unwrap();
            fs::create_dir(&aside).unwrap(); // nothing takes the place of that
        }
        app.process = App::start(&app.folder);
        until("a tab for each", || tabs() == [1, 1], || format!("{:?}", tabs()));
        if can_keep {
            assert_eq!(fs::read_to_string(&aside).unwrap(), "{\"windows\": [{");
        }
    }
    assert_eq!(app.list(), [1, 2]);
}
