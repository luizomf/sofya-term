//! Options as tmux takes them: `-d -t notes`, `-dt notes` and `-tnotes` are the same, and they come before
//! anything else.

use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
};

/// What came with a command.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Given {
    set: Vec<(char, Option<OsString>)>,
    /// What isn't an option.
    pub rest: Vec<OsString>,
}

impl Given {
    /// `flags` are the letters that stand alone, and `valued` those that have a value.
    pub fn parse(command: &str, arguments: &[OsString], flags: &str, valued: &str) -> Result<Self, String> {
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
            for (at, letter) in letters.char_indices() {
                if flags.contains(letter) {
                    given.set.push((letter, None));
                } else if valued.contains(letter) {
                    let here = letters.get(at + letter.len_utf8()..).filter(|rest| !rest.is_empty());
                    let value = here.map(OsString::from).or_else(|| arguments.next().cloned());
                    given.set.push((letter, Some(value.ok_or_else(|| format!("-{letter} needs a value"))?)));
                    break;
                } else if letters.starts_with('-') {
                    return Err(format!("{command} doesn't know -{letters}"));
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

    /// All the values that it was given with.
    pub fn all(&self, letter: char) -> impl Iterator<Item = &OsStr> {
        self.set.iter().filter(move |(one, _)| *one == letter).filter_map(|(_, value)| value.as_deref())
    }

    /// The last one, which is what counts for most.
    pub fn text(&self, letter: char) -> Result<Option<&str>, String> {
        let value = self.all(letter).last();
        value.map(|value| value.to_str().ok_or_else(|| format!("-{letter} takes text"))).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Given, String> {
        let words: Vec<_> = line.split(' ').map(OsString::from).collect();
        Given::parse("new", &words, "dP", "tn")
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
    fn what_is_unknown_is_said_so() {
        assert_eq!(parse("-d -F x"), Err("new doesn't know -F".into()));
        assert_eq!(parse("--detach"), Err("new doesn't know --detach".into()));
        assert_eq!(parse("-d -t"), Err("-t needs a value".into()));
    }
}
