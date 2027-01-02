//! A block: the panel, or a terminal with something beside it. It has a border, whose color shows which block has the
//! keyboard. A terminal alone in its window has none. This is only numbers, in pixels except for the constants.

use std::sync::Arc;

use sofya_wire::{Colors, Rgb};

use crate::{
    font::Image,
    painter::{Mark, Part},
    row::{disc, rounded, tint, whole},
    theme::{mix, readable},
};

/// In logical pixels: between two blocks and to the edge of the window, the radius of the corners, which follow those
/// of the window, the width of the border, which is inside of the block, and from the edge to the text of a terminal.
pub const GAP: f32 = 8.0;
pub const RADIUS: f32 = 8.0;
pub const BORDER: f32 = 1.0;
pub const PADDING: f32 = 15.0;
/// The width of the border of where a terminal would land that the mouse carries.
const LANDS: f32 = 2.0;

/// How much of the text's color a border has: at rest, and with the keyboard.
const EDGE: [f32; 2] = [0.14, 0.21];
/// How much of it the border of where a terminal would land has, and its least contrast to the background, which is
/// what a sign that isn't text needs to be found by somebody who sees little.
const LANDS_INK: f32 = 0.8;
const STANDS_OUT: f32 = 3.0;

pub fn edge(lit: bool) -> Rgb {
    tint(EDGE[usize::from(lit)])
}

/// The color of the border of where a terminal would land, in a theme with these colors.
pub fn lands(colors: &Colors) -> Rgb {
    let Colors { background, foreground, .. } = *colors;
    readable(mix(background, foreground, LANDS_INK), foreground, background, STANDS_OUT)
}

pub fn border(scale: f32) -> i32 {
    whole(BORDER * scale).max(1).into()
}

pub struct Look {
    pub scale: f32,
    /// Its quarters are the corners.
    ring: Arc<Image>,
    /// Those of where a terminal would land.
    thick: Arc<Image>,
    disc: Arc<Image>,
}

impl Look {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            ring: Arc::new(ring(whole(RADIUS * scale).unsigned_abs(), whole(BORDER * scale).max(1).unsigned_abs())),
            thick: Arc::new(ring(whole(RADIUS * scale).unsigned_abs(), whole(LANDS * scale).unsigned_abs())),
            disc: Arc::new(disc(whole(RADIUS * scale).unsigned_abs())),
        }
    }

    #[cfg(test)]
    pub fn has(&self, image: &Arc<Image>) -> bool {
        Arc::ptr_eq(&self.ring, image)
    }

    /// What is behind a terminal whose background isn't that of the window. Its border goes over it.
    pub fn fill(&self, [left, top, width, height]: [i32; 4], color: Rgb) -> Vec<Mark> {
        rounded([left, top], [width, height], &self.disc, color)
    }

    pub fn border(&self, area: [i32; 4], color: Rgb) -> Vec<Mark> {
        around(area, &self.ring, border(self.scale), color)
    }

    /// The border of where a terminal would land that the mouse carries. It's all that says so, and goes over what
    /// the programs there show, so that it's the same over one that paints every cell and over an empty shell.
    pub fn lands(&self, area: [i32; 4], color: Rgb) -> Vec<Mark> {
        around(area, &self.thick, whole(LANDS * self.scale).into(), color)
    }
}

/// A border this wide, whose corners are the quarters of this ring.
fn around([left, top, width, height]: [i32; 4], ring: &Arc<Image>, line: i32, color: Rgb) -> Vec<Mark> {
    let radius = i32::from(ring.size[0] / 2);
    if width < 2 * radius || height < 2 * radius {
        // There's no room for the corners.
        let [across, down] = [[width, line], [line, height]];
        let corners = [([left, top], across), ([left, top + height - line], across)];
        let sides = [([left, top], down), ([left + width - line, top], down)];
        let fits = width >= 2 * line && height >= 2 * line;
        let lines = corners.into_iter().chain(sides).filter(|_| fits);
        return lines.map(|([x, y], [width, height])| solid([x, y, width, height], color)).collect();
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
        let from = far.map(|far| if far { ring.size[0] / 2 } else { 0 });
        mark([x, y], [radius; 2], Some(Part { image: Arc::clone(ring), from }))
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

pub fn solid([left, top, width, height]: [i32; 4], color: Rgb) -> Mark {
    let at = [left, top].map(|at| i16::try_from(at).unwrap_or(i16::MAX));
    Mark { at, size: [width, height].map(|length| u16::try_from(length).unwrap_or(0)), color, image: None }
}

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
    use crate::{settings, theme::contrast};

    /// How much ink each pixel gets from these, in a picture 500 wide.
    fn inked(marks: Vec<Mark>) -> Vec<u16> {
        let mut ink = vec![0_u16; 500 * 400];
        for Mark { at, size, image, .. } in marks {
            let [x, y] = at.map(|at| usize::try_from(at).unwrap());
            for (row, column) in (0..size[1]).flat_map(|row| (0..size[0]).map(move |column| (row, column))) {
                let inked = image.as_ref().map_or(255, |Part { image, from }| {
                    let at = usize::from(from[1] + row) * usize::from(image.size[0]) + usize::from(from[0] + column);
                    image.pixels[at].into()
                });
                ink[(y + usize::from(row)) * 500 + x + usize::from(column)] += inked;
            }
        }
        ink
    }

    #[test]
    fn where_a_terminal_would_land_has_a_border_of_two_points_and_nothing_inside() {
        for (scale, line) in [(1.0, 2), (1.5, 3), (2.0, 4)] {
            let area @ [left, top, width, height] = [20, 40, 400, 300];
            let ink = inked(Look::new(scale).lands(area, [255; 3]));
            let at = |x: i32, y: i32| ink[usize::try_from(y * 500 + x).unwrap()];
            let [right, bottom] = [left + width - 1, top + height - 1];
            for step in 0..line {
                assert_eq!([at(left + 200, top + step), at(left + 200, bottom - step)], [255; 2], "{scale}");
                assert_eq!([at(left + step, top + 150), at(right - step, top + 150)], [255; 2], "{scale}");
            }
            let within = [at(left + 200, top + line), at(left + line, top + 150), at(left + 200, top + 150)];
            assert_eq!(within, [0; 3], "{scale}: no wider, and the letters inside stay as they are");
            assert_eq!([at(left, top), at(left - 1, top + 150)], [0; 2], "round, and no further");
            assert!(ink.iter().all(|ink| *ink <= 255), "no part of it is over another");
        }
        let small = Look::new(2.0).lands([20, 40, 10, 300], [255; 3]);
        assert!(small.iter().all(|mark| mark.image.is_none() && mark.size.contains(&4)), "with no room for corners");
    }

    /// A sign that isn't text needs 3 to 1 to be found by somebody who sees little.
    #[test]
    fn that_border_is_found_on_a_dark_theme_and_on_a_light_one() {
        let theme = |background, foreground| Colors { background, foreground, ..settings::now().theme.colors.clone() };
        for (background, foreground) in [([0; 3], [221; 3]), ([251, 247, 239], [43, 43, 51]), ([40; 3], [150; 3])] {
            let color = lands(&theme(background, foreground));
            assert!(contrast(color, background) >= STANDS_OUT, "{color:?} on {background:?}");
        }
        let faint = theme([90; 3], [120; 3]);
        assert_eq!(lands(&faint), [120; 3], "where the text itself is hard to read, it's as strong as the text");
    }

    #[test]
    fn a_border_is_one_line_all_around_and_leaves_what_is_inside_alone() {
        for scale in [1.0, 1.5, 2.0, 3.0] {
            let look = Look::new(scale);
            let area @ [left, top, width, height] = [20, 40, 400, 300];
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
            // It's crossed once from the corner to the middle.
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
    fn with_no_room_for_its_corners_a_border_has_none_and_with_hardly_any_room_there_is_no_border() {
        let look = Look::new(2.0);
        for area in [[0; 4], [16, 16, 3, 400], [16, 16, -5, -5]] {
            assert_eq!(look.border(area, [0; 3]), []);
        }
        for area in [[16, 16, 20, 400], [16, 16, 400, 10]] {
            let marks = look.border(area, [0; 3]);
            let edge = |axis: usize| {
                let ends = marks.iter().map(|mark| i32::from(mark.at[axis]) + i32::from(mark.size[axis]));
                [marks.iter().map(|mark| i32::from(mark.at[axis])).min().unwrap(), ends.max().unwrap()]
            };
            assert_eq!([edge(0), edge(1)], [0, 1].map(|axis| [area[axis], area[axis] + area[2 + axis]]));
        }
    }
}
