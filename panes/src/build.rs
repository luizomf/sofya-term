//! Which build a running server is, for the report of a bug. It writes that in the second line of its lock file, which
//! older programs don't read.

use std::fs;

use crate::List;

/// The most characters of each part. What is read from a file goes into a report that somebody may paste in public.
const LONGEST: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServerBuild {
    pub version: String,
    pub libghostty: String,
    /// Empty in a build that wasn't given one.
    pub commit: String,
}

impl ServerBuild {
    /// Keeps only what a version is made of.
    #[must_use]
    pub fn new(version: &str, libghostty: &str, commit: &str) -> Self {
        let clean = |text: &str| {
            let of_a_version = |letter: &char| letter.is_ascii_alphanumeric() || ".+-_".contains(*letter);
            text.chars().filter(of_a_version).take(LONGEST).collect()
        };
        Self { version: clean(version), libghostty: clean(libghostty), commit: clean(commit) }
    }

    /// As the lock file has it.
    #[must_use]
    pub fn line(&self) -> String {
        format!("{} {} {}", self.version, self.libghostty, self.commit)
    }

    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        Some(Self::new(words.next()?, words.next()?, words.next().unwrap_or_default()))
    }
}

impl List {
    /// What the server of a pane said that it is, when it last started. None from a server of before it did.
    #[must_use]
    pub fn server_build(&self, pane: u32) -> Option<ServerBuild> {
        let said = fs::read_to_string(self.place(pane).lock).ok()?;
        ServerBuild::parse(said.lines().nth(1)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_comes_back_from_its_line_with_nothing_but_versions() {
        for commit in ["29bd557-dirty", ""] {
            let build = ServerBuild::new("0.1.0", "1.1.0", commit);
            assert_eq!(ServerBuild::parse(&build.line()), Some(build));
        }
        let odd = ServerBuild::parse("/home/somebody 1.1.0\u{1b}[31m somebody@host").unwrap();
        assert_eq!((odd.version.as_str(), odd.commit.as_str()), ("homesomebody", "somebodyhost"));
        assert_eq!(ServerBuild::parse("0.1.0"), None);
    }
}
