//! Options as tmux takes them: `-d -t notes`, `-dt notes` and `-tnotes` are the same, and they come before anything
//! else. The ones that tmux doesn't have are words: `--timeout 5` or `--timeout=5`.

use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    time::Duration,
};

/// In place of an error, when somebody asks for the help after other options.
pub const HELP: &str = "--help";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Given {
    set: Vec<(char, Option<OsString>)>,
    words: Vec<(&'static str, Option<OsString>)>,
    /// What isn't an option.
    pub rest: Vec<OsString>,
}

impl Given {
    pub fn parse(command: &str, arguments: &[OsString], flags: &str, valued: &str) -> Result<Self, String> {
        Self::parse_with(command, arguments, flags, valued, &[])
    }

    /// The same with long options too. Those that end in `=` take a value.
    pub fn parse_with(
        command: &str,
        arguments: &[OsString],
        flags: &str,
        valued: &str,
        words: &[&'static str],
    ) -> Result<Self, String> {
        let mut given = Self::default();
        let mut arguments = arguments.iter();
        while let Some(argument) = arguments.next() {
            let letters = argument.to_str().filter(|word| word.len() > 1).and_then(|word| word.strip_prefix('-'));
            let Some(letters) = letters else {
                if argument.as_bytes().starts_with(b"-") && argument != "-" {
                    return Err(format!("{command} doesn't know {}", argument.display()));
                }
                given.rest.push(argument.clone());
                break;
            };
            if letters == "-" {
                break;
            }
            if let Some(word) = letters.strip_prefix('-') {
                let (word, value) = word.split_once('=').map_or((word, None), |(word, value)| (word, Some(value)));
                if word == "help" && value.is_none() {
                    return Err(HELP.into());
                }
                let found = words.iter().map(|one| (one.trim_end_matches('='), one.ends_with('=')));
                let (name, takes) = found
                    .into_iter()
                    .find(|(name, takes)| *name == word && (*takes || value.is_none()))
                    .ok_or_else(|| format!("{command} doesn't know {}", argument.display()))?;
                let mut next = || value.map(OsString::from).or_else(|| arguments.next().cloned());
                let value = if takes { Some(next().ok_or_else(|| format!("--{name} needs a value"))?) } else { None };
                given.words.push((name, value));
                continue;
            }
            for (at, letter) in letters.char_indices() {
                if flags.contains(letter) {
                    given.set.push((letter, None));
                } else if valued.contains(letter) {
                    let here = letters.get(at + letter.len_utf8()..).filter(|rest| !rest.is_empty());
                    let value = here.map(OsString::from).or_else(|| arguments.next().cloned());
                    let value = value.ok_or_else(|| format!("-{letter} needs a value"))?;
                    if letter == 't' {
                        check_target(&value)?;
                        if given.has('t') && ONE_WINDOW.contains(&command) {
                            return Err(format!("{command} takes one -t at a time, and nothing was done"));
                        }
                    }
                    given.set.push((letter, Some(value)));
                    break;
                } else {
                    return Err(format!("{command} doesn't know -{letter}"));
                }
            }
        }
        given.rest.extend(arguments.cloned());
        Ok(given)
    }

    pub fn has(&self, letter: char) -> bool {
        self.set.iter().any(|(one, _)| *one == letter)
    }

    pub fn has_word(&self, name: &str) -> bool {
        self.words.iter().any(|(one, _)| *one == name)
    }

    pub fn word(&self, name: &str) -> Result<Option<&str>, String> {
        let value = self.words.iter().rev().find(|(one, _)| *one == name).and_then(|(_, value)| value.as_deref());
        value.map(|value| value.to_str().ok_or_else(|| format!("--{name} takes text"))).transpose()
    }

    pub fn seconds(&self, name: &str) -> Result<Option<Duration>, String> {
        let parse = |text: &str| Duration::try_from_secs_f64(text.parse().ok()?).ok();
        self.word(name)?.map(|text| parse(text).ok_or_else(|| format!("--{name} takes seconds"))).transpose()
    }

    pub fn all(&self, letter: char) -> impl Iterator<Item = &OsStr> {
        self.set.iter().filter(move |(one, _)| *one == letter).filter_map(|(_, value)| value.as_deref())
    }

    /// The same once for each value of this option, for a command that takes several windows.
    pub fn each(&self, letter: char) -> Vec<Self> {
        let one = |value: &OsStr| Self { set: vec![(letter, Some(value.into()))], ..Self::default() };
        self.all(letter).map(one).collect()
    }

    /// The last value, which wins when an option is repeated.
    pub fn text(&self, letter: char) -> Result<Option<&str>, String> {
        let value = self.all(letter).last();
        value.map(|value| value.to_str().ok_or_else(|| format!("-{letter} takes text"))).transpose()
    }
}

/// In tmux the last `-t` counts. Since `wait-window` takes several, these would leave the others out with no word.
const ONE_WINDOW: [&str; 6] = ["type", "send-keys", "kill-window", "kill-session", "sleep-window", "respawn-window"];

/// A script with an empty variable passes no window, or the next option in its place.
fn check_target(value: &OsStr) -> Result<(), String> {
    let value = value.as_bytes();
    if value.is_empty() {
        return Err("-t takes a window, as %17, and is empty, as from a variable that isn't set".into());
    }
    if value.starts_with(b"--") {
        let value = OsStr::from_bytes(value).display();
        return Err(format!("-t takes a window, as %17, and {value} came instead, as after a variable that isn't set"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Given, String> {
        let words: Vec<_> = line.split(' ').map(OsString::from).collect();
        Given::parse("new", &words, "dP", "tn")
    }

    #[test]
    fn a_window_that_was_left_empty_is_said_to_be() {
        for line in ["-d -t ", "-t --enter x", "-dt --enter"] {
            assert!(parse(line).unwrap_err().ends_with("a variable that isn't set"), "{line}");
        }
        assert_eq!(parse("-n ").unwrap().text('n'), Ok(Some("")), "a name may be");
    }

    #[test]
    fn options_go_together_or_apart_as_in_tmux() {
        for line in ["-d -P -t a b -c", "-dP -t a b -c", "-dPt a b -c", "-dPta b -c", "-dPta -- b -c"] {
            let given = parse(line).unwrap();
            assert!(given.has('d') && given.has('P') && !given.has('n'), "{line}");
            assert_eq!(given.text('t'), Ok(Some("a")), "{line}");
            assert_eq!(given.rest, ["b", "-c"], "{line}: what comes after the command is its own");
        }
        assert_eq!(parse("-t a -t b").unwrap().all('t').collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(parse("- a").unwrap().rest, ["-", "a"]);
    }

    #[test]
    fn whoever_types_in_or_ends_two_windows_at_once_is_told_that_it_is_one() {
        let words = ["-t", "%1", "-t", "%2"].map(OsString::from);
        for command in ONE_WINDOW {
            assert!(Given::parse(command, &words, "", "t").unwrap_err().contains("one -t at a time"), "{command}");
        }
        let given = Given::parse("list-windows", &words, "", "t").unwrap();
        assert_eq!(given.text('t'), Ok(Some("%2")), "the last, as in tmux");
        let each: Vec<_> = given.each('t').iter().map(|one| one.text('t').unwrap().unwrap().to_owned()).collect();
        assert_eq!(each, ["%1", "%2"]);
    }

    #[test]
    fn what_is_unknown_is_said_so() {
        assert_eq!(parse("-d -F x"), Err("new doesn't know -F".into()));
        assert_eq!(parse("--detach"), Err("new doesn't know --detach".into()));
        assert_eq!(parse("-d -t"), Err("-t needs a value".into()));
    }

    #[test]
    fn words_are_options_too() {
        let parse = |line: &str| {
            let words: Vec<_> = line.split(' ').map(OsString::from).collect();
            Given::parse_with("type", &words, "", "t", &["enter", "timeout="])
        };
        for line in ["-t a --enter --timeout 1.5 b --enter", "--timeout=1.5 --enter -ta b --enter"] {
            let given = parse(line).unwrap();
            assert!(given.has_word("enter") && given.has('t'), "{line}");
            assert_eq!(given.seconds("timeout"), Ok(Some(Duration::from_millis(1500))), "{line}");
            assert_eq!(given.rest, ["b", "--enter"], "{line}");
        }
        for (line, why) in [
            ("--wait", "type doesn't know --wait"),
            ("--enter=yes", "type doesn't know --enter=yes"),
            ("--timeout", "--timeout needs a value"),
        ] {
            assert_eq!(parse(line), Err(why.into()));
        }
        for time in ["soon", "-1", "inf", ""] {
            assert!(parse(&format!("--timeout={time}")).unwrap().seconds("timeout").is_err(), "{time}");
        }
    }
}
