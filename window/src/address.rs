//! Where a link goes, shown over a corner of the terminal while Command points at it: what a program
//! writes on a link may name another place.

use std::fmt::Write;

use crate::{
    painter::{Mark, Part},
    row::{Look, rounded, tint, whole},
};

/// In logical pixels: how tall it is, how far from the edges, and what's around its text.
const HEIGHT: f32 = 22.0;
const MARGIN: f32 = 8.0;
const PADDING: f32 = 8.0;
/// How much of the text's color there is under it.
const PLATE: f32 = 0.21;
/// In characters: no window shows more of one.
const LONGEST: usize = 1000;
/// Of the name of a site.
const LONGEST_SITE: usize = 60;

/// So that nobody takes it for another. Letters that pass for others, or can't be seen, are shown as the
/// bytes that they are, and whoever's name comes before the site is left out: it may look like a site.
pub fn readable(address: &str) -> String {
    let mut plain = String::new();
    for character in address.chars().take(LONGEST) {
        if character.is_ascii_graphic() {
            plain.push(character);
        } else {
            for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                let _ = write!(plain, "%{byte:02X}"); // a string takes anything
            }
        }
    }
    let Some((scheme, rest)) = plain.split_once("://") else { return plain };
    let (site, path) = rest.split_at(rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len()));
    let (user, site) = site.rsplit_once('@').map_or(("", site), |(_, site)| ("…@", site));
    // Its end says whose it is.
    let (cut, site) = match site.len().checked_sub(LONGEST_SITE) {
        Some(more @ 1..) => ("…", site.get(more..).unwrap_or_default()),
        _ => ("", site),
    };
    format!("{scheme}://{user}{cut}{site}{path}")
}

/// Whether the mouse, so far from the top, is where it goes. Then it goes to the top.
pub fn is_under(mouse: f64, window: u32, scale: f32) -> bool {
    mouse >= f64::from(window) - f64::from(2.0f32.mul_add(MARGIN, HEIGHT) * scale)
}

/// `top` is where the terminal starts if that's where it goes, and otherwise it goes to the bottom.
pub fn marks(text: &str, window: [u32; 2], top: Option<i16>, scale: f32, look: &mut Look) -> Vec<Mark> {
    let [wide, high] = window.map(|side| i32::try_from(side).unwrap_or(i32::MAX));
    let [height, margin] = [HEIGHT, MARGIN].map(|length| i32::from(whole(length * scale)));
    let padding = f64::from(PADDING * scale);
    #[expect(clippy::cast_possible_truncation, reason = "it's no wider than the window")]
    let width =
        2.0f64.mul_add(padding, look.labels.width(text)).ceil().min(f64::from((wide - 2 * margin).max(0))) as i32;
    let top = top.map_or(high - margin - height, |top| i32::from(top) + margin);
    let mut marks = rounded([margin, top], [width, height], &look.disc, tint(PLATE));
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    let baseline =
        (f64::from(top) + f64::from(height) / 2.0 + f64::from(look.labels.cap_height()) / 2.0).round() as i16;
    let room = [f64::from(margin) + padding, f64::from(margin + width) - padding];
    marks.extend(look.labels.center(text, room, baseline).into_iter().map(|(at, image)| Mark {
        at,
        size: image.size,
        color: tint(1.0),
        image: Some(Part { image, from: [0, 0] }),
    }));
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_does_not_pass_for_another() {
        for (address, shown) in [
            ("https://a.b/c?d=e@f#g", "https://a.b/c?d=e@f#g"),
            ("mailto:me@a.b", "mailto:me@a.b"),
            ("https://good.com@bad.com/good.com", "https://…@bad.com/good.com"),
            ("https://good.com:x@y@bad.com", "https://…@bad.com"),
            ("https://good.com\\@bad.com", "https://good.com\\@bad.com"),
            ("https://g\u{43e}od.com/\u{202e}é d", "https://g%D0%BEod.com/%E2%80%AE%C3%A9%20d"),
        ] {
            assert_eq!(readable(address), shown);
        }
        let long = readable(&format!("https://good.com.{}.bad.com/x", "a".repeat(200)));
        assert!(long.starts_with("https://…aaa") && long.ends_with("a.bad.com/x"), "{long}");
        assert!(readable(&"é".repeat(100_000)).len() <= 6 * LONGEST);
    }

    #[test]
    fn it_stays_in_the_window_and_out_of_the_way_of_the_mouse() {
        let mut look = Look::new(2.0);
        for text in ["https://a.b", &"https://a.b/".repeat(90)] {
            for window in [[1920, 1000], [300, 200]] {
                for top in [None, Some(52)] {
                    for mark in marks(text, window, top, 2.0, &mut look) {
                        let [x, y] = mark.at.map(i32::from);
                        let [right, below] = [x + i32::from(mark.size[0]), y + i32::from(mark.size[1])];
                        let [wide, high] = window.map(|side| i32::try_from(side).unwrap());
                        assert!(y >= 0 && below <= high, "{mark:?}");
                        assert!(x >= 0 && right <= wide, "{mark:?}");
                        assert_eq!(is_under(y.into(), window[1], 2.0), top.is_none(), "{window:?}");
                    }
                }
            }
        }
        assert!(!is_under(500.0, 1000, 2.0) && is_under(999.0, 1000, 2.0));
    }
}
