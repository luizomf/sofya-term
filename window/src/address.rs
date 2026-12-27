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
/// What stands for the part of a name that has no room.
const MORE: &str = "…";

/// An address as it's shown. Its name is whole, or cut at its start with a mark: its end says whose it is.
/// The rest may be cut at its end.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    /// Up to the end of the name of its site. Empty if it has none.
    name: String,
    rest: String,
}

/// So that nobody takes it for another. Whoever's name comes before the site is left out: it may look like
/// a site. Where a browser may read another site than the system does, both are there.
pub fn readable(address: &str) -> Shown {
    let is_scheme = |scheme: &str| scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte));
    let Some((scheme, after)) = address.split_once("://").filter(|(scheme, _)| is_scheme(scheme)) else {
        return Shown { name: String::new(), rest: plain(address.chars().take(LONGEST)) };
    };
    let (mut site, mut rest) = split(after, &['/', '?', '#']);
    if ["http", "https"].contains(&scheme) {
        // To a browser a \ is a /, and there may be any number of them before the site.
        let (other, its_rest) = split(after.trim_start_matches(['/', '\\']), &['/', '\\', '?', '#']);
        if site.is_empty() {
            (site, rest) = (other, its_rest);
        } else if site != other {
            site = format!("{other} or {site}"); // no address has a space
        }
    }
    Shown { name: format!("{scheme}://{site}"), rest: plain(rest.chars().take(LONGEST)) }
}

/// The name of a site, which ends before one of these, and what's after it, from its port on.
fn split<'a>(address: &'a str, ends: &[char]) -> (String, &'a str) {
    let (site, _) = address.split_at(address.find(ends).unwrap_or(address.len()));
    let (user, host) = site.rsplit_once('@').map_or(("", site), |(_, host)| ("…@", host));
    let is_port = |port: &str| port.bytes().all(|byte| byte.is_ascii_digit());
    let port = host.rsplit_once(':').filter(|(_, port)| is_port(port)).map_or(0, |(_, port)| port.len() + 1);
    let (name, _) = host.split_at(host.len() - port);
    let (_, rest) = address.split_at(site.len() - port);
    (format!("{user}{}", plain(name.chars().skip(name.chars().count().saturating_sub(LONGEST)))), rest)
}

/// Letters that pass for others, or can't be seen, are the bytes that they are.
fn plain(text: impl Iterator<Item = char>) -> String {
    let mut plain = String::new();
    for character in text {
        if character.is_ascii_graphic() {
            plain.push(character);
        } else {
            for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                let _ = write!(plain, "%{byte:02X}"); // a string takes anything
            }
        }
    }
    plain
}

impl Shown {
    fn text(&self) -> String {
        format!("{}{}", self.name, self.rest)
    }

    /// Whether not even its name has room, with a mark that says that something is cut.
    fn is_name_cut(&self, room: f64, width: impl Fn(&str) -> f64) -> bool {
        width(&self.text()) > room && width(&self.name) + width(MORE) > room
    }
}

/// Whether the mouse, so far from the top, is where it goes. Then it goes to the top.
pub fn is_under(mouse: f64, window: u32, scale: f32) -> bool {
    mouse >= f64::from(window) - f64::from(2.0f32.mul_add(MARGIN, HEIGHT) * scale)
}

/// `top` is where the terminal starts if that's where it goes, and otherwise it goes to the bottom.
pub fn marks(address: &Shown, window: [u32; 2], top: Option<i16>, scale: f32, look: &mut Look) -> Vec<Mark> {
    let [wide, high] = window.map(|side| i32::try_from(side).unwrap_or(i32::MAX));
    let [height, margin] = [HEIGHT, MARGIN].map(|length| i32::from(whole(length * scale)));
    let padding = f64::from(PADDING * scale);
    let text = address.text();
    #[expect(clippy::cast_possible_truncation, reason = "it's no wider than the window")]
    let width =
        2.0f64.mul_add(padding, look.labels.width(&text)).ceil().min(f64::from((wide - 2 * margin).max(0))) as i32;
    let top = top.map_or(high - margin - height, |top| i32::from(top) + margin);
    let mut marks = rounded([margin, top], [width, height], &look.disc, tint(PLATE));
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    let baseline =
        (f64::from(top) + f64::from(height) / 2.0 + f64::from(look.labels.cap_height()) / 2.0).round() as i16;
    let room = [f64::from(margin) + padding, f64::from(margin + width) - padding];
    let letters = if address.is_name_cut(room[1] - room[0], |text| look.labels.width(text)) {
        let more = room[0] + look.labels.width(MORE);
        let mut letters = look.labels.tail(MORE, [room[0], more], baseline).0;
        letters.extend(look.labels.tail(&address.name, [more, room[1]], baseline).0);
        letters
    } else {
        look.labels.center(&text, room, baseline)
    };
    marks.extend(letters.into_iter().map(|(at, image)| Mark {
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
        for (address, name, rest) in [
            ("https://a.b/c?d=e@f#g", "https://a.b", "/c?d=e@f#g"),
            ("mailto:me@a.b", "", "mailto:me@a.b"),
            ("mailto:me@bad.com?body=://good.com", "", "mailto:me@bad.com?body=://good.com"),
            ("file:///a/b", "file://", "/a/b"),
            ("https://good.com@bad.com/good.com", "https://…@bad.com", "/good.com"),
            ("https://good.com:x@y@bad.com", "https://…@bad.com", ""),
            ("https://good.com/\\@bad.com", "https://good.com", "/\\@bad.com"),
            ("https://good.com?@bad.com", "https://good.com", "?@bad.com"),
            ("https://g\u{43e}od.com/\u{202e}é d", "https://g%D0%BEod.com", "/%E2%80%AE%C3%A9%20d"),
            // The system goes to the second.
            ("https://good.com\\@bad.com/x", "https://good.com or …@bad.com", "/x"),
            ("https://\\bad.com/x", "https://bad.com or \\bad.com", "/x"),
            // The system finds no site, and hands them to the browser.
            ("https:///bad.com/good.com", "https://bad.com", "/good.com"),
            ("https:////\\good.com@bad.com:1/x", "https://…@bad.com", ":1/x"),
            ("https://bad.com:000443/x", "https://bad.com", ":000443/x"),
            ("https://[::1]:80/x", "https://[::1]", ":80/x"),
            ("https://[::1]/x", "https://[::1]", "/x"),
            ("https://good.com:80.bad.com/x", "https://good.com:80.bad.com", "/x"),
        ] {
            assert_eq!(readable(address), Shown { name: name.into(), rest: rest.into() }, "{address}");
        }
    }

    #[test]
    fn a_long_address_hides_nothing() {
        let long = "a".repeat(100_000);
        let user = readable(&format!("https://{long}.www.good.com@bad.com/x"));
        assert_eq!(user, Shown { name: "https://…@bad.com".into(), rest: "/x".into() });
        assert_eq!(readable(&format!("https:{}bad.com", "/".repeat(100_000))).name, "https://bad.com");
        assert_eq!(readable(&format!("https://bad.com:{}443", "0".repeat(100_000))).name, "https://bad.com");
        assert!(readable(&format!("https://good.com.{long}.bad.com")).name.ends_with("aaa.bad.com"));
        let letters = "é".repeat(100_000);
        assert!(readable(&format!("https://{letters}/{letters}")).text().len() <= 13 * LONGEST);
    }

    #[test]
    fn only_a_name_without_room_loses_its_start() {
        #[expect(clippy::cast_precision_loss, reason = "a few letters")]
        let width = |text: &str| text.chars().count() as f64;
        let is_cut = |address: &str, room| readable(address).is_name_cut(room, width);
        assert!(!is_cut("https://a.bad.com/a/long/path", 18.0) && is_cut("https://a.bad.com/a/long/path", 17.0));
        assert!(!is_cut("https://a.bad.com:000000000443", 18.0));
        assert!(!is_cut("https://a.bad.com", 17.0) && is_cut("https://a.bad.com", 16.0));
        assert!(!is_cut("mailto:someone@somewhere", 5.0));
    }

    #[test]
    fn it_stays_in_the_window_and_out_of_the_way_of_the_mouse() {
        let mut look = Look::new(2.0);
        for text in ["https://a.b", &"https://a.b/".repeat(90), &format!("https://{}/x", "a.b".repeat(90))] {
            for window in [[1920, 1000], [300, 200]] {
                for top in [None, Some(52)] {
                    for mark in marks(&readable(text), window, top, 2.0, &mut look) {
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
