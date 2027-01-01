//! A command on another machine: `sofya --host HOST ls` is `sofya ls` there, by the system's ssh and with its user's
//! settings for it.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Seek as _, Write as _},
    os::unix::{fs::OpenOptionsExt as _, process::CommandExt as _},
    path::Path,
    process::{Command, Stdio},
};

use serde::{Deserialize, Serialize};
use sofya_panes::{
    chance, readable,
    text::{quote, words},
};

use crate::{
    Failure,
    bring::{TO_REMOVE, Why, bring},
    drive, help, is_far, named, parse_alone, parse_with,
};

/// Where `sofya` may be, since the `PATH` of a command run by ssh is shorter than a shell's: `~/.local/bin` first, and
/// the app of a Mac last. The quotes end after a name because csh treats a colon there as its own, and fish has no
/// braces.
const PATH: &str = "\"$HOME/.local/bin:$PATH\"':/Applications/Sofya.app/Contents/MacOS:'\"$HOME/Applications/Sofya.app/Contents/MacOS\"";

const INSTALL: &str = "install";

/// Runs what comes after `--host HOST` over there. ssh then replaces this program, so its exit code is the command's,
/// or 255 when ssh itself failed.
///
/// It returns the machine when there's no command, for the app to show it, and None when the command was handled here.
pub fn run(words: &[OsString]) -> Result<Option<Hop>, Failure> {
    let given = parse_with("sofya", words, "", "", &["host="])?;
    // With two of them, one would be ignored in silence.
    let before = &words[..words.len() - given.rest.len()];
    if before.iter().filter(|word| is_far(word)).count() > 1 {
        let why = "one --host at a time: ProxyJump, in ~/.ssh/config, goes to a machine through another";
        return Err(Failure::Usage(why.into()));
    }
    let host = given.word("host").map_err(Failure::Usage)?.unwrap_or_default();
    if host.is_empty() {
        return Err(Failure::Usage("--host needs the name of a machine, as ssh knows it".into()));
    }
    let hop = Hop::to(host.as_ref());
    let Some((name, arguments)) = given.rest.split_first() else { return Ok(Some(hop)) };
    if named(name)?.0 == INSTALL {
        return install(hop, name, arguments).map(|()| None);
    }
    Err(Failure::Other(format!("ssh: {}", prepare(hop, name, arguments)?.exec())))
}

fn install(hop: Hop, name: &OsStr, arguments: &[OsString]) -> Result<(), Failure> {
    // `sofya --host box i` is a slip, or another command cut short.
    if name != INSTALL {
        let name = name.display();
        return Err(Failure::Usage(format!(
            "{name} may be install, which puts programs on a machine: write all of it"
        )));
    }
    let mut out = io::stdout();
    if arguments.first().is_some_and(|first| help::asks(INSTALL, first)) {
        out.write_all(help::about(INSTALL).as_bytes())?;
        return Ok(());
    }
    parse_alone(INSTALL, arguments, "", "")?;
    let host = hop.host();
    let (there, is_new) = bring(&[hop], &[], &[], &Why::Asked)?;
    if !is_new {
        writeln!(out, "{host}: this Sofya is there already, or a newer one")?;
        return Ok(());
    }
    writeln!(out, "{host}: Sofya is there now, two programs in {}/.local/bin: sofya and sofya-server", there.home)?;
    writeln!(out, "To take it out again, once its windows are over: {TO_REMOVE}")?;
    Ok(())
}

fn prepare(hop: Hop, name: &OsString, arguments: &[OsString]) -> Result<Command, Failure> {
    let (command, ..) = named(name)?;
    let mut line = vec![name.clone()];
    // In a loop over hosts, the first ssh would read the rest of the list from the input.
    let mut input = Stdio::null();
    if *command == "relay" {
        input = Stdio::inherit();
    } else if *command == "type" && drive::reads(arguments) {
        let (text, size) = whole(io::stdin())?;
        line.extend(["--bytes".into(), size.to_string().into()]);
        input = text.into();
    }
    line.extend_from_slice(arguments);
    let mut ssh = ssh(&[hop], &[], &[], &line);
    ssh.stdin(input);
    Ok(ssh)
}

/// The options of ssh that take a value, which may be the next word.
const VALUED: &str = "BbcDEeFIiJLlmOoPpQRSWw";
/// The options that say how to get there, and as whom. The others are for what is done there, or for the terminal.
const OF_THE_WAY: &str = "46ABbCcFIiJKklmoPp";

/// How to get to a machine from the one before it: the arguments of an ssh up to the host, which comes last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hop(#[serde(with = "words")] Vec<OsString>);

impl Hop {
    #[must_use]
    pub fn to(host: &OsStr) -> Self {
        Self(vec![host.into()])
    }

    /// Read from the command line of an ssh that runs. None if it's no ssh, or goes nowhere.
    #[must_use]
    pub fn of(arguments: &[OsString]) -> Option<Self> {
        let (program, words) = arguments.split_first()?;
        if Path::new(program).file_name()? != "ssh" {
            return None;
        }
        let mut words = words.iter();
        let mut kept = vec![];
        while let Some(word) = words.next() {
            let text = word.to_str()?;
            if text == "--" {
                kept.push(words.next()?.clone());
                return Some(Self(kept));
            }
            let Some(letters) = text.strip_prefix('-') else {
                kept.push(word.clone());
                return Some(Self(kept));
            };
            // `-Cp 22` is `-C -p 22`.
            for (at, letter) in letters.char_indices() {
                let is_kept = OF_THE_WAY.contains(letter);
                if !VALUED.contains(letter) {
                    kept.extend(is_kept.then(|| format!("-{letter}").into()));
                    continue;
                }
                let here = letters.get(at + letter.len_utf8()..).filter(|rest| !rest.is_empty());
                let value = here.map(OsString::from).or_else(|| words.next().cloned())?;
                if is_kept {
                    kept.extend([format!("-{letter}").into(), value]);
                }
                break;
            }
        }
        None
    }

    #[must_use]
    pub fn into_words(self) -> Vec<OsString> {
        self.0
    }

    #[must_use]
    pub const fn from_words(words: Vec<OsString>) -> Self {
        Self(words)
    }

    #[must_use]
    pub fn host(&self) -> String {
        let host = self.0.last().map_or_default(|host| host.to_string_lossy());
        let host = host.strip_prefix("ssh://").unwrap_or(&host);
        readable(host.rsplit_once('@').map_or(host, |(_, host)| host))
    }

    /// The arguments for an ssh that runs `line` there. The keys of this machine are forwarded only where the next ssh
    /// of the way may need them, and as the user's settings say.
    fn words(&self, line: OsString, more: &[OsString], is_last: bool) -> Vec<OsString> {
        let (host, options) = self.0.split_last().map_or_default(|(host, options)| (host.as_os_str(), options));
        // As scp does: what the user's settings run or forward at a login has no place here.
        let mut words: Vec<OsString> =
            ["-T", "-o", "RemoteCommand=none", "-o", "ClearAllForwardings=yes"].map(Into::into).into();
        // ssh takes the first of an option that comes twice, so these go before the user's.
        words.extend_from_slice(more);
        // A dead network says nothing, and ssh would wait forever. Three missing answers, 15 seconds, end it.
        words.extend(["-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3"].map(Into::into));
        words.extend_from_slice(options);
        words.extend(is_last.then(|| "-a".into()));
        words.extend(["--".into(), host.into(), line]);
        words
    }
}

/// The command that runs `sofya` with these words at the end of this way. `more` are options for every ssh, and `first`
/// only for the one that begins here.
#[must_use]
pub fn ssh(way: &[Hop], more: &[OsString], first: &[OsString], words: &[OsString]) -> Command {
    let mut line = OsString::from(format!("env PATH={PATH} sofya"));
    for word in words {
        line.push(" ");
        line.push(quote(word));
    }
    through(way, more, first, line)
}

/// The same for any line that a shell there understands.
pub fn through(way: &[Hop], more: &[OsString], first: &[OsString], mut line: OsString) -> Command {
    let mut ssh = Command::new("ssh");
    let Some((near, others)) = way.split_first() else { return ssh };
    for (after, hop) in others.iter().rev().enumerate() {
        let quoted: Vec<_> = hop.words(line, more, after == 0).iter().map(|word| quote(word)).collect();
        line = OsString::from("ssh ");
        line.push(quoted.join(OsStr::new(" ")));
    }
    ssh.args(near.words(line, &[first, more].concat(), others.is_empty()));
    ssh
}

/// Reads all the input into a file that is in no folder, and returns it with its size. When an ssh is cut, the other
/// side sees only an end, and could run half a command: with the size, it types only what came whole.
fn whole(mut from: impl io::Read) -> io::Result<(File, u64)> {
    // On Linux everybody shares this folder, and could take a name that they guess.
    let path = env::temp_dir().join(format!("sofya-text-{}", chance()?));
    let mut file = File::options().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
    fs::remove_file(path)?;
    let size = io::copy(&mut from, &mut file)?;
    file.rewind()?;
    Ok((file, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(Into::into).collect()
    }

    #[test]
    fn a_text_goes_by_no_name_that_another_user_could_have_taken() {
        let guessed = env::temp_dir().join(format!("sofya-text-{}", std::process::id()));
        fs::write(&guessed, "").unwrap();
        let (mut file, size) = whole(&b"a text"[..]).unwrap();
        fs::remove_file(guessed).unwrap();
        assert_eq!((io::read_to_string(&mut file).unwrap().as_str(), size), ("a text", 6));
    }

    #[test]
    fn an_ssh_that_runs_says_how_to_get_there_and_no_more() {
        for (line, kept) in [
            ("ssh box", Some("box")),
            ("/usr/bin/ssh me@box", Some("me@box")),
            ("ssh -p 2222 -i key box sofya", Some("-p 2222 -i key box")),
            ("ssh -p2222 -oUser=me box", Some("-p 2222 -o User=me box")),
            ("ssh -tt -L 80:a:80 -4Cp 22 -fNq box ls -l", Some("-4 -C -p 22 box")),
            ("ssh -J mid -e none -- box", Some("-J mid box")),
            ("ssh", None),
            ("ssh -p", None),
            ("ssh -V", None),
            ("scp a box:b", None),
        ] {
            assert_eq!(Hop::of(&words(line)), kept.map(|kept| Hop(words(kept))), "{line}");
        }
        assert_eq!(["box", "me@box", "ssh://me@box"].map(|host| Hop::to(host.as_ref()).host()), ["box"; 3]);
    }

    #[test]
    fn a_way_through_a_machine_begins_there() {
        let way = [Hop(words("-p 1 near")), Hop(words("-p 2 it's"))];
        let ssh = ssh(&way, &words("-o BatchMode=yes"), &words("-S here"), &words("relay %7"));
        let said: Vec<_> = ssh.get_args().map(|word| word.to_str().unwrap()).collect();
        let place = |word: &str| said.iter().position(|one| *one == word).unwrap();
        assert!(place("here") < place("BatchMode=yes") && place("BatchMode=yes") < place("1"), "{said:?}");
        assert_eq!(said[said.len() - 2], "near");
        let line = said.last().unwrap();
        assert!(line.starts_with("ssh ") && line.contains("'BatchMode=yes'") && !line.contains("here"), "{line}");
        assert!(!said.contains(&"-a") && line.contains("'-a'"), "the keys go as far as the last ssh: {line}");
        assert!(line.contains(r"'it'\''s'") && line.contains("%7"), "{line}");
    }
}
