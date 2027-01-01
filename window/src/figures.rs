//! Small drawings made of lines: the picture of each agent, and what the buttons of a terminal have.

use std::sync::Arc;

use sofya_panes::agents::{AGENTS, Agent};

use crate::{font::Image, row::whole, signs::from_line};

/// The side of the picture of an agent, in logical pixels.
pub const PICTURE: f32 = 14.0;

/// The picture of each agent, and that of any other program, in one color. With their own colors, pictures would stand
/// out as much as a question.
pub struct Pictures {
    agents: [(&'static Agent, Arc<Image>); AGENTS.len()],
    any: Arc<Image>,
}

impl Pictures {
    pub fn new(scale: f32) -> Self {
        let drawn = |lines: &[_]| Arc::new(drawn(lines, PICTURE, 0.75, scale));
        Self {
            agents: AGENTS.map(|agent| (agent, drawn(&(agent.sign)()))),
            any: drawn(&[[[2.0, 3.5], [5.5, 7.0]], [[5.5, 7.0], [2.0, 10.5]], [[7.5, 11.0], [12.0, 11.0]]]),
        }
    }

    pub fn of(&self, agent: Option<&Agent>) -> &Arc<Image> {
        self.agents.iter().find(|(one, _)| Some(*one) == agent).map_or(&self.any, |(_, picture)| picture)
    }
}

/// Draws these lines with round ends in a square with this side, in logical pixels, `thick` to each side of them.
pub fn drawn(lines: &[[[f32; 2]; 2]], side: f32, thick: f32, scale: f32) -> Image {
    let side = whole(side * scale).unsigned_abs();
    let ink = |x: u16, y: u16| {
        let at = [x, y].map(|at| (f32::from(at) + 0.5) / scale);
        let far = lines.iter().map(|line| from_line(at, *line)).fold(f32::INFINITY, f32::min) - thick;
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's clamped")]
        let ink = (far.mul_add(-scale, 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
        ink
    };
    let pixels = (0..side).flat_map(|y| (0..side).map(move |x| [x, y])).map(|[x, y]| ink(x, y)).collect();
    Image { offset: [0, 0], size: [side, side], colored: false, pixels }
}
