//! Which files a shell of these tests may open: see tools/fence.sh. The server of another machine might escape that,
//! since it's started as the login on the screen would do it.

use super::{far::until, *};

#[test]
fn a_shell_of_another_machine_dies_where_macos_would_ask() {
    let (mut app, machines) = App::with_machines("fence", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), machines[0].home());
    // In place of the Desktop, so that without a fence nobody is asked about it.
    let fenced = PathBuf::from("/tmp").join(format!("sofya-fenced-{}", std::process::id()));
    fs::write(&fenced, "").unwrap();
    let said = app.folder.join("said");
    app.say(&format!("text cat {}; echo $? > {}", fenced.display(), said.display()));
    let read = || fs::read_to_string(&said).unwrap_or_default();
    until("it tries", || read().ends_with('\n'), read);
    fs::remove_file(fenced).unwrap();
    assert_eq!(read(), "137\n", "killed");
}
