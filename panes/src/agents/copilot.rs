//! GitHub Copilot CLI. It reports the way back to its session itself (OSC 7577): once there's something in it, when another
//! one is open, and that it's over when its user quits.

use super::{Agent, through};

pub const COPILOT: Agent = Agent {
    app: "copilot",
    name: "Copilot",
    program: "copilot",
    is: |name| name == "copilot",
    resume: "--resume=",
    by_path: false,
    // It repeats what limits it and what it may do without asking, and reports nothing if it can't.
    alone: &[
        "--allow-all-paths",
        "--allow-all-tools",
        "--allow-all-urls",
        "--disable-builtin-mcps",
        "--disallow-temp-dir",
        "--no-custom-instructions",
        "--sandbox",
    ],
    valued: &[
        "--allow-tool",
        "--allow-url",
        "--available-tools",
        "--deny-tool",
        "--deny-url",
        "--disable-mcp-server",
        "--excluded-tools",
        "--secret-env-vars",
    ],
    unsaid: &[],
    usual: None,
    marks: "-._:/,*() ", // as in `shell(git push)`
    files: None,
    input: None,
    aside: None,
    pictures: None,
    only_left_commands: |_| false,
    sign,
};

/// Goggles.
fn sign() -> Vec<[[f32; 2]; 2]> {
    let glass = [[2.0, 4.5], [6.0, 4.5], [6.0, 9.5], [2.0, 9.5], [2.0, 4.5]];
    [through(glass), through(glass.map(|[x, y]| [14.0 - x, y])), vec![[[6.0, 7.0], [8.0, 7.0]]]].concat()
}
