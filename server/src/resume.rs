//! What a program reports of how to come back to it: the Program Resume Protocol (OSC 7577), at
//! <https://superlogical.com/rex/docs/build/program-resume>.
//!
//! Whatever prints in the terminal can send this, a file that somebody looks at and the far end of an `ssh` included.
//! So each report is signed with a token that only the programs started here have, in their environment. This tells
//! which reports are true to that, and reads them. It decides nothing about the command, which `sofya_panes` never uses
//! as it came: see `Conversation::reported`.

use std::{collections::HashMap, path::PathBuf};

use sha2::{Digest as _, Sha256};

use crate::image_files::decode;

/// The variable with the token.
pub const TOKEN: &str = "OSC7577_TOKEN";
/// How a report begins, among other sequences of its kind.
pub const NUMBER: &[u8] = b"7577;";
/// The longest one that is read. A program may count on 2048 bytes.
pub const LONGEST: usize = 4096;
/// How far its time may be from now, in seconds. So one that was recorded is soon worth nothing.
const WINDOW: u64 = 60;
/// How many may give a way back for a process that isn't in front before none is read any more, until the next start. Whoever has the
/// token and still has to try who is in front got it far from here, as by an `ssh` that sends its variables along, and
/// there are few enough processes to try them all.
pub const STRANGERS: u8 = 16;
/// The keys that are understood here, for a report that says which ones it needs.
const KEYS: [&str; 7] = ["argv", "clear", "cwd", "mac", "need", "pid", "time"];

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// The program that it's about.
    pub process: i32,
    /// In seconds since 1970.
    pub time: u64,
    /// None when there's no way back any more: the program said so, or reported one that makes no sense. It isn't the
    /// one from before in any case.
    pub way: Option<Way>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Way {
    /// The program and its arguments.
    pub command: Vec<String>,
    pub folder: Option<PathBuf>,
}

/// Reads what comes after the number. None if it isn't signed with this token, isn't of now, or doesn't say who it's
/// about: then it changes nothing.
pub fn read(body: &[u8], token: &str, now: u64) -> Option<Report> {
    let (signed, mac) = str::from_utf8(body).ok()?.rsplit_once(":mac=")?;
    if !is_signature(mac, signed, token) {
        return None;
    }
    let value = |key: &str| signed.split(':').find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='));
    let time = number(value("time")?)?;
    if time.abs_diff(now) > WINDOW {
        return None;
    }
    let process = number(value("pid")?)?.try_into().ok()?;
    Some(Report { process, time, way: way(signed) })
}

fn is_signature(mac: &str, signed: &str, token: &str) -> bool {
    let hash = format!("{:x}", Sha256::digest(format!("{signed}:{token}")));
    // All of it is compared, so that the time it takes tells nothing.
    mac.len() == hash.len() && mac.bytes().zip(hash.bytes()).fold(0, |other, (one, two)| other | (one ^ two)) == 0
}

fn number(text: &str) -> Option<u64> {
    let is_plain = !text.starts_with('0') && text.bytes().all(|byte| byte.is_ascii_digit());
    text.parse().ok().filter(|_| is_plain)
}

fn way(signed: &str) -> Option<Way> {
    let mut values = HashMap::new();
    for pair in signed.split(':') {
        let (key, value) = pair.split_once('=')?;
        let is_key = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_lowercase());
        let is_value = value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_.,+/=-".contains(&byte));
        if !is_key || !is_value || key == "mac" || values.insert(key, value).is_some() {
            return None;
        }
    }
    let knows_all = values.get("need").is_none_or(|need| need.split(',').all(|key| KEYS.contains(&key)));
    if !knows_all || values.contains_key("clear") {
        return None;
    }
    let command = values.get("argv")?.split(',').map(text).collect::<Option<Vec<_>>>()?;
    let program = command.first()?;
    let is_name = !program.is_empty() && !program.starts_with('-') && !program.contains(['/', '\\']);
    if !is_name && !program.starts_with('/') {
        return None;
    }
    let folder = match values.get("cwd") {
        Some(folder) => Some(PathBuf::from(text(folder).filter(|folder| folder.starts_with('/'))?)),
        None => None,
    };
    Some(Way { command, folder })
}

/// Decodes a text without control characters. Its padding may be left out, but not be wrong.
fn text(encoded: &str) -> Option<String> {
    let bare = encoded.trim_end_matches('=');
    let is_whole = match encoded.len() - bare.len() {
        0 => bare.len() % 4 != 1,
        padding => padding <= 2 && encoded.len().is_multiple_of(4),
    };
    let text = String::from_utf8(decode(bare.as_bytes()).filter(|_| is_whole)?).ok()?;
    (!text.contains(char::is_control)).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The examples of the protocol are signed with this one, at this time.
    const EXAMPLE: &str = "dummy-token-replace-me";
    const THEN: u64 = 1_795_543_200;

    fn sign(signed: &str) -> String {
        format!("{signed}:mac={:x}", Sha256::digest(format!("{signed}:{EXAMPLE}")))
    }

    fn read_at(body: &str, now: u64) -> Option<Report> {
        read(body.as_bytes(), EXAMPLE, now)
    }

    fn command(signed: &str) -> Option<Vec<String>> {
        let report = read_at(&sign(&format!("pid=74877:time={THEN}:{signed}")), THEN).expect("it's signed, and of now");
        assert_eq!((report.process, report.time), (74877, THEN));
        report.way.map(|way| way.command)
    }

    #[test]
    fn the_examples_of_the_protocol_are_read() {
        let begin = "pid=74877:time=1795543200";
        let vim = "/home/user/.local/state/nvim/sessions/8f2c1d.vim";
        for (rest, wanted) in [
            (
                "argv=bnZpbQ==,LVM=,L2hvbWUvdXNlci8ubG9jYWwvc3RhdGUvbnZpbS9zZXNzaW9ucy84ZjJjMWQudmlt:\
                 mac=9dbb99bfb856749a87563839d7ce9062818d78cf25909db93f309e0cd3b1909b",
                Some((vec!["nvim", "-S", vim], None)),
            ),
            ("clear=1:mac=c30603369f98fef581a4098be889175b0c74f0641e49f8b25f4326cb38f97c93", None),
            (
                "argv=bGF6eWdpdA==:cwd=L2hvbWUvdXNlci9zcmMvcHJvamVjdA==:\
                 mac=35cb909805c380336efd3689a125acc774a9dec8422a1d21492ebec06ca758e1",
                Some((vec!["lazygit"], Some("/home/user/src/project"))),
            ),
        ] {
            let way = wanted.map(|(command, folder)| Way {
                command: command.into_iter().map(Into::into).collect(),
                folder: folder.map(Into::into),
            });
            let report = Report { process: 74877, time: THEN, way };
            assert_eq!(read_at(&format!("{begin}:{rest}"), THEN), Some(report));
        }
    }

    #[test]
    fn one_that_is_not_signed_here_and_now_changes_nothing() {
        let signed = format!("pid=74877:time={THEN}:argv=bnZpbQ==");
        let good = sign(&signed);
        assert!(read_at(&good, THEN).is_some());
        assert_eq!(read(good.as_bytes(), "another-token-of-another", THEN), None);
        for (body, why) in [
            (format!("{signed}:mac={}", "0".repeat(64)), "another signature"),
            (signed.clone(), "no signature"),
            (format!("{signed}:mac="), "an empty one"),
            (good.to_uppercase(), "in capitals"),
            (format!("{good}0"), "one that is longer"),
            (good.replace("bnZpbQ", "bnZpbg"), "another command"),
            (format!("{}:{signed}", good.rsplit_once(':').unwrap().1), "a signature that isn't last"),
            (format!("{good}:clear=1"), "something after it"),
            (sign("pid=74877:argv=bnZpbQ=="), "no time"),
            (sign(&format!("pid=74877:time=0{THEN}:argv=bnZpbQ==")), "a time that is no number"),
            (sign("pid=74877:time=99999999999999999999999:argv=bnZpbQ=="), "a time too large"),
            (sign(&format!("time={THEN}:argv=bnZpbQ==")), "of nobody"),
            (sign(&format!("pid=0:time={THEN}:argv=bnZpbQ==")), "of no process"),
            (sign(&format!("pid=-1:time={THEN}:argv=bnZpbQ==")), "of all processes"),
            (sign(&format!("pid=4294967297:time={THEN}:argv=bnZpbQ==")), "of a number too large"),
            ("?".into(), "a question"),
            (String::new(), "nothing"),
        ] {
            assert_eq!(read_at(&body, THEN), None, "{why}");
        }
        assert_eq!(read(&[good.as_bytes(), b"\xff"].concat(), EXAMPLE, THEN), None);
        for (now, counts) in [(THEN - 61, false), (THEN - 60, true), (THEN + 60, true), (THEN + 61, false)] {
            assert_eq!(read_at(&good, now).is_some(), counts, "{now}");
        }
    }

    /// The program no longer comes back as it said before, so it doesn't come back at all.
    #[test]
    fn one_that_makes_no_sense_leaves_no_way_back() {
        let long = "bnZpbQ==,".repeat(200);
        for (body, why) in [
            ("clear=1", "it's over"),
            ("clear=2", "no such value"),
            ("argv=", "no program"),
            ("argv=,bnZpbQ==", "an empty program"),
            ("argv=Li9ydW4uc2g=", "a relative path"),
            ("argv=LVM=", "an option for a program"),
            ("argv=bnZpbQ==:clear=1", "both"),
            ("argv=bnZpbQ==:argv=bnZpbQ==", "twice"),
            ("argv=bnZpbQ==:pid=1", "of two"),
            ("argv=bnZpbQ==:mac=0", "two signatures"),
            ("argv=bnZpbQ==:cwd=cHJvamVjdA==", "a relative folder"),
            ("argv=bnZpbQ==:need=later", "a key of later"),
            ("argv=bnZpbQ==:", "an empty pair"),
            ("argv=bnZpbQ==:X=1", "a key in capitals"),
            ("argv=bnZpbQ==:x=\u{e9}", "a value that may not be"),
            ("argv=bnZpbQ=", "wrong padding"),
            ("argv=bnZpbQ===", "more of it"),
            ("argv=bnZpb", "a piece of a letter"),
            ("argv=bnZpbQ==,CmxzCg==", "line breaks"),
            ("argv=bnZpbQ==,G1tB", "an escape"),
            ("argv=bnZpbQ==,wpts", "a control of eight bits"),
            ("argv=bnZpbQ==,//8=", "no text"),
        ] {
            assert_eq!(command(body), None, "{why}");
        }
        for (body, wanted) in [
            ("argv=bnZpbQ", &["nvim"][..]),
            ("argv=bnZpbQ==,,LVM", &["nvim", "", "-S"]),
            ("later=1:argv=bnZpbQ==:need=cwd,argv", &["nvim"]),
        ] {
            assert_eq!(command(body).unwrap(), wanted);
        }
        assert_eq!(command(&format!("argv={long}bnZpbQ==")).unwrap().len(), 201);
    }
}
