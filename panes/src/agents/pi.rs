//! Pi. It reports the way back to its session itself (OSC 7577): once there's something in it, when another one is
//! open, and that it's over when its user quits.

use super::Agent;

pub const PI: Agent = Agent {
    app: "pi",
    name: "Pi",
    program: "pi",
    // As a program of its own. From npm it's one more `node`.
    is: |name| name == "pi",
    resume: "--session",
    // It repeats those of its options that say what a session may do and where that comes from. These only take
    // something away, or name tools and models. Left out: what loads a file (`--extension`, `--skill`), what is any text
    // (`--system-prompt`), other folders (`--agent-dir`), and `--approve`, which trusts a folder for one run.
    alone: &[
        "--no-approve",
        "--no-builtin-tools",
        "--no-context-files",
        "--no-extensions",
        "--no-mcp",
        "--no-prompt-templates",
        "--no-skills",
        "--no-themes",
        "--no-tools",
        "-na",
        "-nbt",
        "-nc",
        "-ne",
        "-np",
        "-ns",
        "-nt",
    ],
    valued: &["--exclude-tools", "--models", "--tools", "-t", "-xt"],
    marks: "-._:/[],*", // as in `read,mcp_*`
    files: None,
    input: None,
    aside: None,
    pictures: None,
    only_left_commands: |_| false,
    sign: || vec![[[2.0, 3.5], [12.0, 3.5]], [[5.0, 3.5], [5.0, 11.5]], [[9.5, 3.5], [9.5, 11.5]]],
};
