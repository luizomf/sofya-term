//! What the last command printed, for whoever asks in the same window.

use super::*;

/// The one that asks is the last command by then, and has printed nothing.
#[test]
fn what_asks_for_the_output_in_its_own_window_gets_the_one_before() {
    let home = Home::new("before");
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
    assert_eq!(home.with_zsh(&["new", "-dP", "-s", "a", "-F", "#{pane_id}"]).1, "%1");
    let types = |line: &str| home.with_zsh(&["type", "-t", "%1", "--timeout", "10", "--enter", line]).1;
    let asks = format!("{} capture-pane --output", env!("CARGO_BIN_EXE_sofya-cli"));
    assert_eq!(types(&format!("{asks} 2> why")), "ended 1");
    assert!(home.file("why").contains("no command printed anything here before this one"), "{}", home.file("why"));

    fs::write(home.folder.join("asks"), format!("{asks} > script")).unwrap();
    for (line, file) in [
        (format!("{asks} > got"), "got"),
        (format!("{asks} | cat > piped"), "piped"),
        (format!("said=$({asks}); print -r -- $said > said"), "said"),
        ("sh asks".into(), "script"),
    ] {
        assert_eq!(types("seq 3"), "ended 0");
        assert_eq!(types(&line), "ended 0", "{line}");
        assert_eq!(home.file(file), "1\n2\n3\n", "{line}");
    }
    assert_eq!(types(&format!("echo first; {asks} > same")), "ended 0");
    assert_eq!(home.file("same"), "first\n", "it's a part of the last one, which printed something");

    // Whoever asks from elsewhere wants what is there now.
    home.with_zsh(&["type", "-t", "%1", "--enter", "--no-wait", "sleep 100"]);
    home.until("it runs", || home.run(&["display", "-p", "-t", "%1", "#{pane_status}"]) == Ok("working".into()));
    assert_eq!(home.with_zsh(&["capture-pane", "-t", "%1", "--output"]), (0, String::new()));
}
