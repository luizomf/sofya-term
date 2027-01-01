//! Kimi Code. It reports the way back to its session itself (OSC 7577): once there's something in it, when another one is
//! open, and that it's over when its user quits.

use super::Agent;

pub const KIMI: Agent = Agent {
    app: "kimi-code",
    name: "Kimi Code",
    program: "kimi",
    is: |name| name == "kimi",
    resume: "-r session_",
    by_path: false,
    // It never repeats an option, and its process doesn't show them either. The session itself has its mode.
    alone: &[],
    valued: &[],
    unsaid: &[],
    usual: None,
    marks: "",
    files: None,
    input: None,
    aside: None,
    pictures: None,
    only_left_commands: |_| false,
    sign: || vec![[[4.0, 2.5], [4.0, 11.5]], [[10.5, 2.5], [4.0, 7.5]], [[6.3, 6.0], [10.5, 11.5]]],
};
