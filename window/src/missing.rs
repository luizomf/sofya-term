//! What the shell at the end of an ssh says when it knows of no `sofya`: a machine without it can't say so by itself. It's looked
//! for only after its user typed the name there (see `typed.rs`), since a file that somebody prints may have any line in it.

use std::fmt::{self, Display, Formatter};

use sofya_wire::Frame;

const NAME: &str = "sofya";
const NOT_FOUND: [&str; 2] = ["command not found", "comando não encontrado"];

/// The shell knows of none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// None if the prompt where it was typed says nothing like that.
    pub prompt: Option<Prompt>,
}

/// Who somebody is, and where, as in `me@box:~$ sofya`. It's how one tells the shell of this ssh from one in a container there, one of
/// another user, or one an ssh further.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub user: String,
    pub machine: String,
}

impl Display for Prompt {
    fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
        write!(to, "{}@{}", self.user, self.machine)
    }
}

/// How many lines of the screen say that there's no such program. Shells say it in the language of their user, all but the
/// name, and what they put around it.
pub fn refusals(frame: &Frame) -> usize {
    frame.text().lines().filter(|line| is_refusal(line)).count()
}

fn is_refusal(line: &str) -> bool {
    // `bash: sofya: …`, `sh: 1: sofya: not found`.
    let before = line.rsplit_once(": ").map_or("", |(before, _)| before);
    let as_most = before.split(": ").skip(1).any(|part| part == NAME);
    // With no shell before it, as Ubuntu and csh have it, it may also be the `sofya` that is there which says something.
    let alone = line.strip_prefix("sofya: ").map(str::to_lowercase);
    let is_alone = alone.is_some_and(|said| NOT_FOUND.iter().any(|words| said.starts_with(words)));
    // `zsh: command not found: sofya`, `fish: Unknown command: sofya`.
    let at_the_end = ["zsh: ", "fish: "].iter().any(|shell| line.starts_with(shell)) && line.ends_with(": sofya");
    // What Debian and Ubuntu say when something like it could be installed.
    as_most || is_alone || at_the_end || line.contains("'sofya'")
}

/// What the shell said since there were so `many` of those, if it did.
pub fn missing(frame: &Frame, many: usize) -> Option<Missing> {
    (refusals(frame) > many).then(|| Missing { prompt: prompt(frame) })
}

fn prompt(frame: &Frame) -> Option<Prompt> {
    let text = frame.text();
    let lines: Vec<_> = text.lines().collect();
    let answer = lines.iter().rposition(|line| is_refusal(line))?;
    let typed = lines[..answer].iter().rev().find(|line| line.contains(NAME) && !is_refusal(line))?;
    let (before, after) = typed.split_once('@')?;
    let is_around = |one: char| !one.is_alphanumeric() && !"-_.".contains(one);
    let user = before.rsplit(is_around).next().filter(|user| !user.is_empty())?;
    let machine = after.split(is_around).next().filter(|machine| !machine.is_empty())?;
    Some(Prompt { user: user.into(), machine: machine.into() })
}

#[cfg(test)]
mod tests {
    use sofya_wire::Cell;

    use super::*;

    fn frame(lines: &[&str]) -> Frame {
        let row = |line: &&str| {
            let mut letters: Vec<_> =
                line.chars().map(|one| Cell { text: one.to_string().into(), ..Cell::default() }).collect();
            letters.resize_with(80, Cell::default);
            letters
        };
        Frame { cols: 80, cells: lines.iter().flat_map(row).collect(), ..Frame::default() }
    }

    #[test]
    fn a_shell_says_in_its_own_way_that_there_is_none() {
        for line in [
            "bash: sofya: command not found",
            "-bash: sofya: Befehl nicht gefunden",
            "sofya: command not found",
            "sofya: comando não encontrado",
            "sofya: Command not found.",
            "sh: 1: sofya: not found",
            "-ash: sofya: not found",
            "zsh: command not found: sofya",
            "fish: Unknown command: sofya",
            "Command 'sofya' not found, did you mean:",
        ] {
            assert_eq!(refusals(&frame(&["$ sofya", line, "$"])), 1, "{line}");
        }
        for line in [
            "me@box:~$ sofya",
            "sofya",
            "~: sofya",
            "sofya-server: command not found",
            "I like sofya",
            "sofya: the first time on a machine, type sofya and press Enter here",
            "sofya: ssh: connect to host box port 22: Connection refused",
            "",
        ] {
            assert_eq!(refusals(&frame(&[line])), 0, "{line}");
        }
    }

    #[test]
    fn a_prompt_says_who_typed_it_and_on_which_machine() {
        let answer = "bash: sofya: command not found";
        let said = |lines: &[&str]| prompt(&frame(lines)).map(|prompt| prompt.to_string());
        for (line, name) in [
            ("root@3f2a9c1d0b7e:/# sofya", Some("root@3f2a9c1d0b7e")),
            ("[root@box ~]# sofya", Some("root@box")),
            ("me@box.garden.org ~ % sofya", Some("me@box.garden.org")),
            ("(venv) me@box:~$ cd deep; sofya", Some("me@box")),
            ("$ sofya", None),
            ("box:~# sofya", None),
            ("@ sofya", None),
        ] {
            assert_eq!(said(&["me@near:~$ ls", line, answer, "$ "]).as_deref(), name, "{line}");
        }
        let twice = ["me@box:~$ sofya", answer, "me@box:~$ docker exec -it web bash", "root@web:/# sofya", answer];
        assert_eq!(said(&twice).as_deref(), Some("root@web"), "the last one");
        assert_eq!(said(&["me@box:~$ sofya"]), None);
    }
}
