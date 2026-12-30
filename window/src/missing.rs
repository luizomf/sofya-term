//! What the shell at the end of an ssh says when it knows of no `sofya`: a machine without it can't say so by itself. It's looked
//! for only after its user typed the name there (see `typed.rs`), since a file that somebody prints may have any line in it.

use std::fmt::{self, Display, Formatter};

use sofya_wire::Frame;

const NAME: &str = "sofya";
/// What Ubuntu says after the name, with no shell before it: in English, and as its translations have it.
const NOT_FOUND: [&str; 13] = [
    "command not found",
    "befehl nicht gefunden",
    "comando não encontrado",
    "comando non trovato",
    "commande introuvable",
    "nie znaleziono polecenia",
    "no se encontró la orden",
    "opdracht niet gevonden",
    "команда не найдена",
    "команду не знайдено",
    "コマンドが見つかりません",
    "명령을 찾을 수 없습니다",
    "未找到命令",
];

/// The shell knows of none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// See `Typed::is_alone`.
    pub is_alone: bool,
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
    // French has a space before the colon, and Chinese a colon of its own with none after it.
    let said = line.strip_prefix(NAME).and_then(|rest| rest.trim_start().strip_prefix([':', '\u{ff1a}']));
    let alone = said.map(|said| said.trim_start().to_lowercase());
    let is_alone = alone.is_some_and(|said| NOT_FOUND.iter().any(|words| said.starts_with(words)));
    // `zsh: command not found: sofya`, `fish: Unknown command: sofya`.
    let at_the_end = ["zsh: ", "fish: "].iter().any(|shell| line.starts_with(shell)) && line.ends_with(": sofya");
    // What Debian and Ubuntu say when something like it could be installed.
    as_most || is_alone || at_the_end || line.contains("'sofya'")
}

/// What the shell said since there were so `many` of those, if it did.
pub fn missing(frame: &Frame, many: usize, is_alone: bool) -> Option<Missing> {
    (refusals(frame) > many).then(|| Missing { is_alone, prompt: prompt(frame) })
}

/// The one where it was typed, which may have a row of its own above, as that of many themes.
fn prompt(frame: &Frame) -> Option<Prompt> {
    let text = frame.text();
    let lines: Vec<_> = text.lines().collect();
    let answer = lines.iter().rposition(|line| is_refusal(line))?;
    let typed = lines[..answer].iter().rposition(|line| line.contains(NAME) && !is_refusal(line))?;
    // What's after its end is of the command.
    let line = lines[typed];
    let end = end_of(line).or_else(|| line.find(NAME))?;
    let here = &line[..end];
    if here.contains(char::is_alphanumeric) {
        return words(here).find_map(who);
    }
    // Only one that begins with it and has nothing typed in it, or it's a line of before, or what some program said, as
    // `me@box: Permission denied`.
    let above = lines.get(typed.checked_sub(1)?)?.trim_start_matches(is_around);
    let first = words(above).next()?;
    who(first).filter(|_| end_of(above).is_none() && !above[first.len()..].starts_with(": "))
}

/// What a prompt ends with, before what is typed.
const ENDS: [&str; 5] = ["$ ", "# ", "% ", "> ", "\u{276f} "];
fn end_of(line: &str) -> Option<usize> {
    ENDS.iter().filter_map(|end| line.find(end)).min()
}

/// What Kali has for an @.
const KALI: char = '\u{327f}';

fn is_around(one: char) -> bool {
    !one.is_alphanumeric() && one != KALI && !"-_.+@\\".contains(one)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_around)
}

/// The user may be one of a domain, with an @ of its own.
fn who(word: &str) -> Option<Prompt> {
    let (user, machine) = word.rsplit_once(['@', KALI])?;
    let is_whole = !user.is_empty() && !machine.is_empty();
    is_whole.then(|| Prompt { user: user.into(), machine: machine.into() })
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
            "sofya: Befehl nicht gefunden.",
            "sofya : commande introuvable",
            "sofya\u{ff1a}未找到命令",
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
            "sofya command not found",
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
            ("box:~# ssh git@github.com; sofya", None),
            ("me@box ~> sofya", Some("me@box")),
            ("me@box:~/of@others$ sofya", Some("me@box")),
            ("me@corp.example@box:~$ sofya", Some("me@corp.example@box")),
        ] {
            assert_eq!(said(&["me@near:~$ ls", line, answer, "$ "]).as_deref(), name, "{line}");
        }
        for (above, line, name) in [
            ("\u{250c}\u{2500}\u{2500}(me\u{327f}box)-[~]", "\u{2514}\u{2500}$ sofya", Some("me@box")),
            ("root@3f2a9c1d0b7e /app", "# sofya", Some("root@3f2a9c1d0b7e")),
            ("me@box in ~/deep", "\u{276f} sofya", Some("me@box")),
            ("me@far: Permission denied (publickey).", "$ sofya", None),
            ("mail of me@far", "$ sofya", None),
            ("me@far ~", "box:~# sofya", None),
        ] {
            assert_eq!(said(&[above, line, answer, "$ "]).as_deref(), name, "{above}");
        }
        let twice = ["me@box:~$ sofya", answer, "me@box:~$ docker exec -it web bash", "root@web:/# sofya", answer];
        assert_eq!(said(&twice).as_deref(), Some("root@web"), "the last one");
        assert_eq!(said(&["me@box:~$ sofya"]), None);
    }
}
