//! Where a terminal goes that its user carries with the mouse: to a side of another, to a whole side of the window, or to
//! the place of another, which comes to its own. Nothing moves before it's let go.

use sofya_panes::{Shape, Side, Spot};

use crate::{
    block::GAP,
    layout::{Layout, Place},
};

/// This near to an edge of the window, in logical pixels, it takes that whole side.
const NEAR: f64 = 22.0;
/// How far from the middle of another it still takes the place of that one, as a part of its width and its height.
const MIDDLE: f64 = 1.0 / 6.0;
/// As much room as it leaves to what it goes beside.
pub const HALF: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Beside(Spot),
    Swap(u32),
}

impl Target {
    /// How the window is once `pane` is there. None if that changes nothing.
    pub fn apply(self, shape: &Shape, pane: u32) -> Option<Shape> {
        let after = match self {
            Self::Beside(spot) => shape.clone().with_only(&mut |one| one != pane)?.with(pane, spot)?,
            Self::Swap(other) => shape.exchanged(pane, other),
        };
        (after.places() != shape.places()).then_some(after)
    }
}

/// Where `pane` would go from here. None over itself, and out of the window. It may come from another tab. `roof` is how
/// much at the top is of the tabs.
pub fn find(layout: &Layout, pane: u32, at: [f64; 2], roof: f64, scale: f64) -> Option<Target> {
    let blocks: Vec<_> = layout.places().map(|place| (place, edges(place))).collect();
    let is_here = blocks.iter().any(|(place, _)| place.pane == pane);
    let other = blocks.iter().map(|(place, _)| place.pane).find(|other| *other != pane)?;
    let mut all = blocks
        .iter()
        .map(|(_, edges)| *edges)
        .reduce(|one, next| [one[0].min(next[0]), one[1].min(next[1]), one[2].max(next[2]), one[3].max(next[3])])?;
    all[1] = all[1].max(roof);
    let (side, far) = nearest(all, at, [1.0; 2]);
    if far < -f64::from(GAP) * scale {
        return None;
    }
    if far < NEAR * scale {
        return Some(Target::Beside(Spot { of: other, whole: true, with: None, side, share: HALF }));
    }
    let is_in = |edges: [f64; 4]| nearest(edges, at, [1.0; 2]).1 >= 0.0;
    let (place, edges) = blocks.into_iter().find(|(_, edges)| is_in(*edges))?;
    if place.pane == pane {
        return None;
    }
    // In parts of its width and its height, or a wide one would have almost no left and right.
    let (side, far) = nearest(edges, at, [edges[2] - edges[0], edges[3] - edges[1]]);
    Some(if far > 0.5 - MIDDLE && is_here {
        Target::Swap(place.pane)
    } else {
        Target::Beside(Spot { of: place.pane, whole: false, with: None, side, share: HALF })
    })
}

/// The left, the top, the right and the bottom.
fn edges(place: &Place) -> [f64; 4] {
    let [left, top, width, height] = place.block.unwrap_or(place.inside).map(f64::from);
    [left, top, left + width, top + height]
}

/// The nearest of these edges, and how far in from it this is. Below zero it's outside.
fn nearest([left, top, right, bottom]: [f64; 4], [x, y]: [f64; 2], [width, height]: [f64; 2]) -> (Side, f64) {
    let all = [
        (Side::Left, (x - left) / width),
        (Side::Right, (right - x) / width),
        (Side::Up, (y - top) / height),
        (Side::Down, (bottom - y) / height),
    ];
    all.into_iter().fold((Side::Left, f64::INFINITY), |least, one| if one.1 < least.1 { one } else { least })
}

#[cfg(test)]
mod tests {
    use sofya_panes::Splits;

    use super::*;
    use crate::layout::Given;

    /// 1 at the left of 2, which is over 3. In logical pixels the window is 960 by 640.
    fn shape() -> Shape {
        let text = r#"{"windows":[{"shape":{"across":0.5,"first":1,"second":{"down":0.5,"first":2,"second":3}}}]}"#;
        serde_json::from_str::<Splits>(text).unwrap().shapes().next().unwrap().clone()
    }

    fn layout(shape: &Shape) -> Layout {
        Layout::new(&Given {
            shape,
            front: shape.panes()[0],
            is_split: shape.panes().len() > 1,
            size: [1920, 1280],
            scale: 2.0,
            tabs: 1,
            aside: 0,
            cell: [16, 34],
            capital: [8, 26],
            has_strip: false,
        })
    }

    fn found(pane: u32, at: [f64; 2]) -> Option<Target> {
        find(&layout(&shape()), pane, at.map(|at| at * 2.0), 0.0, 2.0)
    }

    const fn beside(of: u32, whole: bool, side: Side) -> Target {
        Target::Beside(Spot { of, whole, with: None, side, share: 0.5 })
    }

    #[test]
    fn it_goes_to_a_side_of_another_or_of_the_window_or_changes_places() {
        assert_eq!(found(3, [240.0, 320.0]), Some(Target::Swap(1)), "in the middle");
        assert_eq!(found(3, [240.0, 500.0]), Some(beside(1, false, Side::Down)));
        assert_eq!(found(3, [60.0, 320.0]), Some(beside(1, false, Side::Left)));
        assert_eq!(found(3, [430.0, 320.0]), Some(beside(1, false, Side::Right)));
        assert_eq!(found(1, [720.0, 40.0]), Some(beside(2, false, Side::Up)));
        assert_eq!(found(3, [12.0, 320.0]), Some(beside(1, true, Side::Left)), "at the edge of the window");
        assert_eq!(
            found(1, [700.0, 622.0]).map(|target| target.apply(&shape(), 1).unwrap().panes()),
            Some(vec![2, 3, 1])
        );
        assert_eq!(found(3, [720.0, 480.0]), None, "over itself");
        assert_eq!(found(3, [-40.0, 320.0]), None, "out of the window");
        let alone = Shape::One(1);
        assert_eq!(find(&layout(&alone), 1, [900.0, 600.0], 0.0, 2.0), None);
    }

    #[test]
    fn one_from_another_tab_goes_to_a_side_and_the_tabs_are_above_all() {
        let here = |shape: &Shape, at: [f64; 2], roof| find(&layout(shape), 9, at, roof, 2.0);
        assert_eq!(
            here(&shape(), [480.0, 700.0], 0.0),
            Some(beside(1, false, Side::Down)),
            "no place of its own to give"
        );
        assert_eq!(here(&Shape::One(1), [1500.0, 640.0], 0.0), Some(beside(1, false, Side::Right)), "beside one alone");
        assert_eq!(here(&shape(), [480.0, 90.0], 52.0), Some(beside(1, true, Side::Up)));
        assert_eq!(here(&shape(), [480.0, 90.0], 0.0), Some(beside(1, false, Side::Up)), "with no tabs");
    }

    /// Whatever it's over, it lands under the mouse or near it, and all are there once.
    #[test]
    fn wherever_it_is_let_go_all_of_them_are_there_and_nothing_is_done_for_nothing() {
        for pane in 1..=3 {
            for x in (0..1920).step_by(37) {
                for y in (0..1280).step_by(29) {
                    let Some(target) = find(&layout(&shape()), pane, [x, y].map(f64::from), 0.0, 2.0) else { continue };
                    let Some(after) = target.apply(&shape(), pane) else { continue };
                    let mut panes = after.panes();
                    panes.sort_unstable();
                    assert_eq!(panes, [1, 2, 3]);
                    assert_ne!(after.places(), shape().places());
                }
            }
        }
        // 2 is over 3 already, with half of their room.
        assert_eq!(found(2, [720.0, 360.0]), Some(beside(3, false, Side::Up)));
        assert_eq!(found(2, [720.0, 360.0]).and_then(|target| target.apply(&shape(), 2)), None);
    }
}
