//! A command on another machine: `sofya --host HOST ls` is `sofya ls` there, by the system's ssh and with its user's
//! settings for it.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Seek as _},
    os::unix::{fs::OpenOptionsExt as _, process::CommandExt as _},
    process::{self, Command, Stdio},
};

use sofya_panes::text::quote;

use crate::{Failure, drive, is_far, named, parse_with};

/// Where `sofya` may be, for an ssh that runs a command and knows less than a shell there would: `~/.local/bin` first,
/// and an app that nobody put in the `PATH` last.
const PATH: &str =
    "$HOME/.local/bin:$PATH:/Applications/Sofya.app/Contents/MacOS:$HOME/Applications/Sofya.app/Contents/MacOS";

/// Runs what comes after `--host HOST` there, and only returns when that can't be. ssh takes the place of this program:
/// whoever ends it ends the ssh, and its code is the one of the command, or 255 when the ssh itself failed.
pub fn run(words: &[OsString]) -> Failure {
    match prepare(words) {
        Ok(mut ssh) => Failure::Other(format!("ssh: {}", ssh.exec())),
        Err(failure) => failure,
    }
}

fn prepare(words: &[OsString]) -> Result<Command, Failure> {
    let usage = |why: &str| Failure::Usage(why.into());
    let alone = "--host HOST is for a command, as in: sofya --host HOST ls";
    let given = parse_with("sofya", words, "", "", &["host="])?;
    let host = given.word("host").map_err(Failure::Usage)?.unwrap_or_default();
    let (name, arguments) = given.rest.split_first().ok_or_else(|| usage(alone))?;
    // Of two, one would be left out in silence.
    let before = &words[..words.len() - given.rest.len()];
    if before.iter().filter(|word| is_far(word)).count() > 1 {
        return Err(usage("one --host at a time: ProxyJump, in ~/.ssh/config, goes to a machine through another"));
    }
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
    let mut ssh = ssh(host.as_ref(), &line);
    ssh.stdin(input);
    Ok(ssh)
}

/// What runs `sofya` with these words there.
#[must_use]
pub fn ssh(host: &OsStr, words: &[OsString]) -> Command {
    let mut line = OsString::from(format!("env PATH=\"{PATH}\" sofya"));
    for word in words {
        line.push(" ");
        line.push(quote(word));
    }
    let mut ssh = Command::new("ssh");
    // As scp: what the settings have for somebody who logs in there has no place here, nor have the keys of this side.
    ssh.args(["-T", "-a", "-o", "RemoteCommand=none", "-o", "ClearAllForwardings=yes"]);
    // A network that's gone says nothing, and a wait would last forever. It's given up after three of these, 15 seconds.
    ssh.args(["-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3"]);
    ssh.arg("--").arg(host).arg(line);
    ssh
}

/// All that comes in, in a file that is on no folder any more, and its size. An ssh that's cut looks like the end of the
/// text at the other side, and half of a command could run: there it's only typed when all of it came.
fn whole(mut from: impl io::Read) -> io::Result<(File, u64)> {
    let path = env::temp_dir().join(format!("sofya-text-{}", process::id()));
    let mut file = File::options().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
    fs::remove_file(path)?;
    let size = io::copy(&mut from, &mut file)?;
    file.rewind()?;
    Ok((file, size))
}
