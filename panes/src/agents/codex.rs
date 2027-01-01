//! Codex. It reports the way back to its thread itself (OSC 7577): once there's something in it, when another one is open,
//! and that it's over when its user quits.

use std::f32;

use super::Agent;

pub const CODEX: Agent = Agent {
    app: "codex",
    name: "Codex",
    program: "codex",
    is: |name| name == "codex",
    resume: "resume ",
    by_path: true,
    // Once it was started with a sandbox, an approval policy, a profile, a `-c` or other folders, it reports nothing.
    alone: &["--no-daemon"],
    valued: &[],
    unsaid: &[],
    usual: None,
    marks: "",
    files: None,
    input: None,
    aside: None,
    pictures: None,
    only_left_commands: |_| false,
    sign,
};

/// A hexagon with a dot.
fn sign() -> Vec<[[f32; 2]; 2]> {
    let corner = |at: u8| {
        let (sin, cos) = ((f32::from(at) + 0.5) * f32::consts::FRAC_PI_3).sin_cos();
        [cos.mul_add(5.3, 7.0), sin.mul_add(5.3, 7.0)]
    };
    (0..6).map(|at| [corner(at), corner(at + 1)]).chain([[[7.0, 7.0], [7.0, 7.0]]]).collect()
}
