//! Crush. It reports the way back to its session itself (OSC 7577): once there's something in it, when another one is
//! open, and that it's over when its user quits.

use super::{Agent, through};

pub const CRUSH: Agent = Agent {
    app: "crush",
    name: "Crush",
    program: "crush",
    is: |name| name == "crush",
    resume: "--session ",
    by_path: true,
    // It also repeats where its files are (`--data-dir`), its server (`--host`) and its prompts (`--prompt`), all of which
    // may be anything.
    alone: &[],
    valued: &[],
    // `--yolo` and `--sysadmin` too, and so it comes back asking.
    unsaid: &["--clean", "--normal"],
    usual: None,
    marks: "",
    files: None,
    input: None,
    aside: None,
    pictures: None,
    only_left_commands: |_| false,
    sign,
};

/// A heart.
fn sign() -> Vec<[[f32; 2]; 2]> {
    let half = [[7.0, 12.0], [2.0, 7.0], [2.0, 4.5], [4.0, 2.8], [6.0, 3.3], [7.0, 5.0]];
    [through(half), through(half.map(|[x, y]| [14.0 - x, y]))].concat()
}
