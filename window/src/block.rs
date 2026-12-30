//! A block: a terminal with something beside it, or the panel. Each is told from what's around it by a border, and the
//! light on it says which has the keyboard. It's only numbers, all of them in pixels but for the constants. A terminal
//! alone in its window is none.

use std::sync::Arc;

use sofya_wire::Rgb;

use crate::{
    font::Image,
    painter::{Mark, Part},
    row::{disc, tint, whole},
};

/// In logical pixels: between two blocks, and from one to the edge of the window; its corners, which go round with the
/// window's; its border, which is inside it; and from its edge to the text of a terminal.
pub const GAP: f32 = 8.0;
pub const RADIUS: f32 = 8.0;
pub const BORDER: f32 = 1.0;
pub const PADDING: f32 = 15.0;

/// How much of the text's color there is in a border: at rest, and with the keyboard.
const EDGE: [f32; 2] = [0.14, 0.21];

/// Of the border of any block.
pub fn edge(lit: bool) -> Rgb {
    tint(EDGE[usize::from(lit)])
}

/// How thick a border is, which is never nothing.
pub fn border(scale: f32) -> i32 {
    whole(BORDER * scale).max(1).into()
}

/// What the borders of a screen are drawn with. It's kept, as the discs of the rows are.
pub struct Look {
    pub scale: f32,
    /// Its quarters are the corners.
    ring: Arc<Image>,
}

impl Look {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            ring: Arc::new(ring(whole(RADIUS * scale).unsigned_abs(), whole(BORDER * scale).max(1).unsigned_abs())),
        }
    }

    #[cfg(test)]
    pub fn has(&self, image: &Arc<Image>) -> bool {
        Arc::ptr_eq(&self.ring, image)
    }

    /// The border of a block that has this corner and this size. What's inside stays as it is.
    pub fn border(&self, [left, top, width, height]: [i32; 4], color: Rgb) -> Vec<Mark> {
        let line = border(self.scale);
        let radius = i32::from(self.ring.size[0] / 2);
        if width < 2 * radius || height < 2 * radius {
            return vec![]; // a window that small has room for nothing
        }
        let mark = |[x, y]: [i32; 2], [width, height]: [i32; 2], image| Mark {
            at: [x, y].map(|at| i16::try_from(at).unwrap_or(i16::MAX)),
            size: [width, height].map(|length| u16::try_from(length).unwrap_or(0)),
            color,
            image,
        };
        let corner = |far: [bool; 2]| {
            let at = [[left, width], [top, height]];
            let [x, y] = [0, 1].map(|axis| at[axis][0] + if far[axis] { at[axis][1] - radius } else { 0 });
            let from = far.map(|far| if far { self.ring.size[0] / 2 } else { 0 });
            mark([x, y], [radius; 2], Some(Part { image: Arc::clone(&self.ring), from }))
        };
        let [across, down] = [[width - 2 * radius, line], [line, height - 2 * radius]];
        vec![
            corner([false, false]),
            corner([true, false]),
            corner([false, true]),
            corner([true, true]),
            mark([left + radius, top], across, None),
            mark([left + radius, top + height - line], across, None),
            mark([left, top + radius], down, None),
            mark([left + width - line, top + radius], down, None),
        ]
    }
}

/// What a disc has and a smaller one inside it hasn't.
fn ring(radius: u16, thick: u16) -> Image {
    let mut ring = disc(radius);
    let inner = disc(radius.saturating_sub(thick));
    let side = usize::from(ring.size[0]);
    let (within, thick) = (usize::from(inner.size[0]), usize::from(thick));
    for (row, line) in inner.pixels.chunks(within.max(1)).enumerate() {
        let from = (row + thick) * side + thick;
        for (all, less) in ring.pixels[from..from + within].iter_mut().zip(line) {
            *all = all.saturating_sub(*less);
        }
    }
    ring
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_border_is_one_line_all_around_and_leaves_what_is_inside_alone() {
        for scale in [1.0, 1.5, 2.0, 3.0] {
            let look = Look::new(scale);
            let area @ [left, top, width, height] = [20, 40, 400, 300];
            // How much ink there is in each pixel.
            let mut ink = vec![0_u16; 500 * 400];
            for Mark { at, size, image, .. } in look.border(area, [255; 3]) {
                let [x, y] = at.map(|at| usize::try_from(at).unwrap());
                for (row, column) in (0..size[1]).flat_map(|row| (0..size[0]).map(move |column| (row, column))) {
                    let inked = image.as_ref().map_or(255, |Part { image, from }| {
                        let at =
                            usize::from(from[1] + row) * usize::from(image.size[0]) + usize::from(from[0] + column);
                        image.pixels[at].into()
                    });
                    ink[(y + usize::from(row)) * 500 + x + usize::from(column)] += inked;
                }
            }
            let at = |x: i32, y: i32| ink[usize::try_from(y * 500 + x).unwrap()];
            let line = border(scale);
            let [right, bottom] = [left + width - 1, top + height - 1];
            for step in 0..line {
                for along in [left + 40, left + 200, right - 40] {
                    assert_eq!([at(along, top + step), at(along, bottom - step)], [255; 2], "{scale}");
                }
                for along in [top + 40, bottom - 40] {
                    assert_eq!([at(left + step, along), at(right - step, along)], [255; 2], "{scale}");
                }
            }
            assert_eq!([at(left, top), at(right, bottom), at(left - 1, top + 40)], [0; 3], "round, and no further");
            assert!(ink.iter().all(|ink| *ink <= 255), "no part of it is over another");
            // From the corner to the middle it's crossed once.
            let crossed: Vec<_> = (0..60).map(|step| at(left + step, top + step)).collect();
            assert!(crossed.iter().any(|ink| *ink > 90), "{crossed:?}");
            assert!(crossed[40..].iter().all(|ink| *ink == 0), "nothing over the text");
        }
    }

    #[test]
    fn the_light_is_the_same_for_every_block() {
        let [rest, lit] = [false, true].map(edge);
        assert_eq!([rest, lit], [[0x22, 0x22, 0x24], [0x32, 0x32, 0x36]]);
    }

    #[test]
    fn a_window_with_no_room_has_no_border() {
        let look = Look::new(2.0);
        for area in [[0; 4], [16, 16, 20, 400], [16, 16, 400, 10], [16, 16, -5, -5]] {
            assert_eq!(look.border(area, [0; 3]), []);
        }
    }
}
