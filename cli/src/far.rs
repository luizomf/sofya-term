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

/// Where `sofya` may be, for an ssh that runs a command and knows less than a shell there would: `~/.local/bin` first,
/// and an app that nobody put in the `PATH` last. The quotes end after a name since csh makes something of a colon there, and fish
/// takes no braces.
const PATH: &str = "\"$HOME/.local/bin:$PATH\"':/Applications/Sofya.app/Contents/MacOS:'\"$HOME/Applications/Sofya.app/Contents/MacOS\"";

const INSTALL: &str = "install";

/// Runs what comes after `--host HOST` there. It returns when that can't be, when there's nothing after it and it's for the app
/// to show that machine, or None when it was about that machine and is done. Otherwise ssh takes the place of this program:
/// whoever ends it ends the ssh, and its code is the one of the command, or 255 when the ssh itself failed.
pub fn run(words: &[OsString]) -> Result<Option<Hop>, Failure> {
    let given = parse_with("sofya", words, "", "", &["host="])?;
    // Of two, one would be left out in silence.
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

/// Puts Sofya there, for whoever would rather not wait for the app to offer it.
fn install(hop: Hop, name: &OsStr, arguments: &[OsString]) -> Result<(), Failure> {
    // `sofya --host box i` is some other command that was cut short, or a slip.
    if name != INSTALL {
        let name = name.display();
        return Err(Failure::Usage(format!(
            "{name} may be install, which puts programs on a machine: write all of it"
        )));
    }
    let mut out = io::stdout();
    if arguments.first().is_some_and(|first| help::asks(first)) {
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
    // Whoever calls this in a loop over some hosts would find that the first ssh read all the others.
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

/// The options of ssh that have a value, which may be the next word.
const VALUED: &str = "BbcDEeFIiJLlmOoPpQRSWw";
/// Those that say how to get there, and as whom. The others are for what somebody does there, or for the terminal.
const OF_THE_WAY: &str = "46ABbCcFIiJKklmoPp";

/// How to get to a machine from the one before it: what an ssh was given, up to the host, which is the last word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hop(#[serde(with = "words")] Vec<OsString>);

impl Hop {
    #[must_use]
    pub fn to(host: &OsStr) -> Self {
        Self(vec![host.into()])
    }

    /// The one of an ssh that runs, by what it was started with. None if that's no ssh to anywhere.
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

    /// The words that it's made of.
    #[must_use]
    pub fn into_words(self) -> Vec<OsString> {
        self.0
    }

    /// The other way round.
    #[must_use]
    pub const fn from_words(words: Vec<OsString>) -> Self {
        Self(words)
    }

    /// As its user calls it, without who they are there.
    #[must_use]
    pub fn host(&self) -> String {
        let host = self.0.last().map_or_default(|host| host.to_string_lossy());
        let host = host.strip_prefix("ssh://").unwrap_or(&host);
        readable(host.rsplit_once('@').map_or(host, |(_, host)| host))
    }

    /// All that an ssh needs to run this there. The keys of this side go along only where the next ssh of the way may need them,
    /// as its user has it.
    fn words(&self, line: OsString, more: &[OsString], is_last: bool) -> Vec<OsString> {
        let (host, options) = self.0.split_last().map_or_default(|(host, options)| (host.as_os_str(), options));
        // As scp: what the settings have for somebody who logs in there has no place here.
        let mut words: Vec<OsString> =
            ["-T", "-o", "RemoteCommand=none", "-o", "ClearAllForwardings=yes"].map(Into::into).into();
        // Of an option that comes twice the first one counts, so the user's go after ours.
        words.extend_from_slice(more);
        // A network that's gone says nothing, and a wait would last forever. It's given up after three of these, 15 seconds.
        words.extend(["-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3"].map(Into::into));
        words.extend_from_slice(options);
        words.extend(is_last.then(|| "-a".into()));
        words.extend(["--".into(), host.into(), line]);
        words
    }
}

/// What runs `sofya` with these words at the end of this way. `more` are options for each ssh, and `first` for the one
/// that begins here.
#[must_use]
pub fn ssh(way: &[Hop], more: &[OsString], first: &[OsString], words: &[OsString]) -> Command {
    let mut line = OsString::from(format!("env PATH={PATH} sofya"));
    for word in words {
        line.push(" ");
        line.push(quote(word));
    }
    through(way, more, first, line)
}

/// The same, for any line that a shell there understands.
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

/// All that comes in, in a file that is on no folder any more, and its size. An ssh that's cut looks like the end of the
/// text at the other side, and half of a command could run: there it's only typed when all of it came.
fn whole(mut from: impl io::Read) -> io::Result<(File, u64)> {
    // On Linux everybody has the same folder for these, and could take a name that they guess.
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

    /// On Linux the folder of these is everybody's.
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
