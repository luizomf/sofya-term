//! Shows where a link goes, in a corner of the terminal, while Command points at it: its text may name another place.

use std::fmt::Write;

use crate::{
    painter::Mark,
    row::{Look, rounded, tint, whole},
};

/// In logical pixels: the height, the distance to the edges, and the space around the text.
const HEIGHT: f32 = 22.0;
const MARGIN: f32 = 8.0;
const PADDING: f32 = 8.0;
/// How much of the text's color its background has.
const PLATE: f32 = 0.21;
/// In characters. No window shows more.
const LONGEST: usize = 1000;
const MORE: &str = "…";

/// An address as it's shown. If the name of its site doesn't fit it's cut at the start, since its end says whose it is.
/// The rest may be cut at the end.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    /// Up to the end of the name of the site. Empty if it has none.
    name: String,
    rest: String,
}

/// Makes an address readable, so that nobody takes it for another. The user name before the site is left out, since it
/// may look like a site. If a browser would go to another site than the system does, both are shown.
pub fn readable(address: &str) -> Shown {
    let is_scheme = |scheme: &str| scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte));
    let Some((scheme, after)) = address.split_once("://").filter(|(scheme, _)| is_scheme(scheme)) else {
        return Shown { name: String::new(), rest: plain(address.chars().take(LONGEST)) };
    };
    let (mut site, mut rest) = split(after, &['/', '?', '#']);
    if ["http", "https"].contains(&scheme) {
        // A browser takes a \ for a /, and any number of them before the site.
        let (other, its_rest) = split(after.trim_start_matches(['/', '\\']), &['/', '\\', '?', '#']);
        if site.is_empty() {
            (site, rest) = (other, its_rest);
        } else if site != other {
            site = format!("{other} or {site}"); // no address has a space, so this is no part of it
        }
    }
    let rest = if scheme == "file" { named(rest) } else { plain(rest.chars().take(LONGEST)) };
    Shown { name: format!("{scheme}://{site}"), rest }
}

/// The path of a file as its user knows it, where %41 is an A. What can't be seen stays as its bytes, and so do the two
/// signs that an address has for itself: the file `a#12` isn't line 12 of `a`.
fn named(address: &str) -> String {
    let is_line = |line: &str| !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit());
    let (path, line) = address.rsplit_once('#').filter(|(_, line)| is_line(line)).unzip();
    let path = sofya_panes::address::decoded(path.unwrap_or(address));
    let mut named = String::new();
    for part in path.utf8_chunks() {
        for character in part.valid().chars() {
            if "#%".contains(character) {
                let _ = write!(named, "%{:02X}", u32::from(character));
            } else if is_unseen(character) {
                named.push_str(&plain(std::iter::once(character)));
            } else {
                named.push(character);
            }
        }
        for byte in part.invalid() {
            let _ = write!(named, "%{byte:02X}"); // writing to a string can't fail
        }
    }
    if let Some(line) = line {
        let _ = write!(named, "#{line}");
    }
    named.chars().take(LONGEST).collect()
}

/// Whether it moves others, or looks like nothing or like a space.
fn is_unseen(character: char) -> bool {
    character != ' ' && character.is_whitespace()
        || sofya_panes::readable(character.encode_utf8(&mut [0; 4])) == "?" && character != '?'
        || matches!(character, '\u{ad}' | '\u{115f}' | '\u{1160}' | '\u{200b}'..='\u{200d}' | '\u{2060}'..='\u{2064}')
        || matches!(character, '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}')
        || matches!(character, '\u{34f}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{fff0}'..='\u{fffb}')
        || matches!(character, '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}')
}

/// The name of a site, which ends at one of these, and what comes after it, from the port on.
fn split<'a>(address: &'a str, ends: &[char]) -> (String, &'a str) {
    let (site, _) = address.split_at(address.find(ends).unwrap_or(address.len()));
    let (user, host) = site.rsplit_once('@').map_or(("", site), |(_, host)| ("…@", host));
    let is_port = |port: &str| port.bytes().all(|byte| byte.is_ascii_digit());
    let port = host.rsplit_once(':').filter(|(_, port)| is_port(port)).map_or(0, |(_, port)| port.len() + 1);
    let (name, _) = host.split_at(host.len() - port);
    let (_, rest) = address.split_at(site.len() - port);
    (format!("{user}{}", plain(name.chars().skip(name.chars().count().saturating_sub(LONGEST)))), rest)
}

/// Shows characters that look like others, or can't be seen, as their bytes.
fn plain(text: impl Iterator<Item = char>) -> String {
    let mut plain = String::new();
    for character in text {
        if character.is_ascii_graphic() {
            plain.push(character);
        } else {
            for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                let _ = write!(plain, "%{byte:02X}"); // writing to a string can't fail
            }
        }
    }
    plain
}

impl Shown {
    fn text(&self) -> String {
        format!("{}{}", self.name, self.rest)
    }

    /// Whether even the name doesn't fit, with a mark that something is cut.
    fn is_name_cut(&self, room: f64, width: impl Fn(&str) -> f64) -> bool {
        width(&self.text()) > room && width(&self.name) + width(MORE) > room
    }
}

/// Whether the mouse, this far from the top, is where the address goes in a terminal with this bottom. Then it goes to
/// the top.
pub fn is_under(mouse: f64, bottom: i32, scale: f32) -> bool {
    mouse >= f64::from(bottom) - f64::from(2.0f32.mul_add(MARGIN, HEIGHT) * scale)
}

/// What to paint in a terminal with this corner and size, at its top or bottom.
pub fn marks(address: &Shown, terminal: [i32; 4], at_top: bool, scale: f32, look: &mut Look) -> Vec<Mark> {
    let [left, above, wide, high] = terminal;
    let [height, margin] = [HEIGHT, MARGIN].map(|length| i32::from(whole(length * scale)));
    let padding = f64::from(PADDING * scale);
    let text = address.text();
    #[expect(clippy::cast_possible_truncation, reason = "it's no wider than the window")]
    let width =
        2.0f64.mul_add(padding, look.labels.width(&text)).ceil().min(f64::from((wide - 2 * margin).max(0))) as i32;
    let top = if at_top { above + margin } else { above + high - margin - height };
    let left = left + margin;
    let mut marks = rounded([left, top], [width, height], &look.disc, tint(PLATE));
    let (baseline, color) = (look.labels.baseline(top, height), tint(1.0));
    let room = [f64::from(left) + padding, f64::from(left + width) - padding];
    if address.is_name_cut(room[1] - room[0], |text| look.labels.width(text)) {
        let more = room[0] + look.labels.width(MORE);
        marks.extend(look.labels.tail(MORE, [room[0], more], baseline, color).0);
        marks.extend(look.labels.tail(&address.name, [more, room[1]], baseline, color).0);
    } else {
        marks.extend(look.labels.center(&text, room, baseline, color));
    }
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
            // The system goes to the second one.
            ("https://good.com\\@bad.com/x", "https://good.com or …@bad.com", "/x"),
            ("https://\\bad.com/x", "https://bad.com or \\bad.com", "/x"),
            // The system finds no site, and hands it to the browser.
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
    fn a_file_has_the_name_that_its_user_knows() {
        for (address, rest) in [
            ("file:///a/%E6%BC%A2%E5%AD%97.md", "/a/漢字.md"),
            ("file:///%C3%A0%20b%23c.rs#12", "/à b%23c.rs#12"),
            ("file:///x%2312", "/x%2312"),
            ("file:///x#12", "/x#12"),
            ("file:///a%CC%80%F0%9F%8D%B5", "/a\u{300}🍵"),
            ("file:///100%25/%2541", "/100%25/%2541"),
            // It would read as exe.txt
            ("file:///%E2%80%AEtxt.exe", "/%E2%80%AEtxt.exe"),
            ("file:///a%E2%80%8B%0A%1B%C2%A0b", "/a%E2%80%8B%0A%1B%C2%A0b"),
            ("file:///%E1%A0%8E%E1%9E%B4%EF%BF%B9%F0%9D%85%B3", "/%E1%A0%8E%E1%9E%B4%EF%BF%B9%F0%9D%85%B3"),
            ("file:///%FF%C3", "/%FF%C3"),
        ] {
            assert_eq!(readable(address), Shown { name: "file://".into(), rest: rest.into() }, "{address}");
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
            for terminal in [[0, 52, 1920, 948], [0, 52, 300, 148], [18, 70, 400, 700]] {
                for at_top in [false, true] {
                    for mark in marks(&readable(text), terminal, at_top, 2.0, &mut look) {
                        let [x, y] = mark.at.map(i32::from);
                        let [right, below] = [x + i32::from(mark.size[0]), y + i32::from(mark.size[1])];
                        let [left, top, wide, high] = terminal;
                        assert!(y >= top && below <= top + high, "{mark:?}");
                        assert!(x >= left && right <= left + wide, "{mark:?}");
                        assert_eq!(is_under(y.into(), top + high, 2.0), !at_top, "{terminal:?}");
                    }
                }
            }
        }
        assert!(!is_under(500.0, 1000, 2.0) && is_under(999.0, 1000, 2.0));
    }
}
