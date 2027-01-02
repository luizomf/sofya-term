//! What a program in front was started to do: whether it's a shell that would run what is typed there.
//!
//! An agent may be the script of a shell, and only the arguments tell it from the shell at its prompt.

use std::{ffi::OsString, path::Path};

/// Shells by their names, more of them than `SHELLS`: here a name too many only costs a script its reports.
const NAMES: [&str; 35] = [
    "ash",
    "bash",
    "bsd-csh",
    "busybox",
    "csh",
    "dash",
    "elvish",
    "es",
    "fish",
    "hush",
    "ion",
    "ksh",
    "ksh93",
    "lksh",
    "login",
    "loksh",
    "mksh",
    "nu",
    "oil",
    "oils-for-unix",
    "oksh",
    "osh",
    "pdksh",
    "posh",
    "pwsh",
    "rbash",
    "rc",
    "rksh",
    "rzsh",
    "sh",
    "tcsh",
    "xonsh",
    "yash",
    "ysh",
    "zsh",
];

/// How one kind of shell is told what to run. Only these kinds are read: any other shell always reads its commands.
struct Kind {
    names: &'static [&'static str],
    /// Letters after a `-` that take no value and leave it running what it's given. So Sofya starts the command of a
    /// new window, with `-lic`. An `i` only counts before a text: some read the terminal after a file then.
    plain: &'static str,
    /// Whether `-o NAME` and `+x` set options, and `-` or `--` ends them, as in `sh`.
    sets: bool,
    /// Words after `--` with no value, and with one.
    long: &'static [&'static str],
    valued: &'static [&'static str],
    /// Words after `--` for `-c`.
    text: &'static [&'static str],
}

const KINDS: [Kind; 4] = [
    Kind {
        names: &[
            "ash", "bash", "dash", "ksh", "ksh93", "lksh", "loksh", "mksh", "oksh", "pdksh", "posh", "rbash", "rksh",
            "rzsh", "sh", "yash", "zsh",
        ],
        plain: "aCefhilnpuvx",
        sets: true,
        long: &["login", "noediting", "noprofile", "norc", "posix", "restricted", "verbose"],
        valued: &["init-file", "rcfile"],
        text: &[],
    },
    Kind {
        names: &["fish"],
        plain: "ilNnP",
        sets: false,
        long: &["interactive", "login", "no-config", "no-execute", "private"],
        valued: &[],
        text: &["command"],
    },
    Kind { names: &["bsd-csh", "csh", "tcsh"], plain: "efnqVvXx", sets: false, long: &[], valued: &[], text: &[] },
    Kind {
        names: &["nu"],
        plain: "iln",
        sets: false,
        long: &["interactive", "login", "no-config-file"],
        valued: &[],
        text: &["commands"],
    },
];

/// What has the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Front {
    /// No shell by its name.
    Program,
    /// A shell that runs a file or a text, and so reads no commands.
    Script,
    /// A shell that takes what is typed there for its commands, as far as anybody can be sure of the opposite.
    Shell,
    /// Nobody can tell: its program or its arguments can't be read, as those of another user, or of a program that
    /// is just taking the place of another.
    Unknown,
}

/// The name that a program was called by, which a login begins with a `-`. A version after it is left out, as in
/// `zsh-5.9`.
fn name(called: &str) -> Option<&str> {
    let name = Path::new(called.trim_start_matches('-')).file_name()?.to_str()?;
    let version = name.split_once('-').filter(|(_, version)| version.starts_with(|first: char| first.is_ascii_digit()));
    Some(version.map_or(name, |(name, _)| name))
}

/// The same of the file of a program. Only its last part has to be text: a folder may have any name.
fn file(program: &Path) -> Option<&str> {
    program.file_name()?.to_str().and_then(name)
}

#[must_use]
pub fn is_shell(program: &Path) -> bool {
    file(program).is_some_and(|name| NAMES.contains(&name))
}

/// Says what a program is, from its file and its arguments, which are only asked for when it's a shell.
///
/// Only what is sure makes a script of it: a file to run, or `-c` and a text, after nothing but options that are known
/// to leave it at that. Then at worst a script isn't taken for an agent, and nothing is typed for one in a shell.
pub fn front(program: Option<&Path>, arguments: impl FnOnce() -> Option<Vec<OsString>>) -> Front {
    let Some(program) = program else { return Front::Unknown };
    if !is_shell(program) {
        return Front::Program;
    }
    let Some(arguments) = arguments() else { return Front::Unknown };
    let mut words = arguments.iter().map(|word| word.to_str());
    let called = words.next().flatten().and_then(name);
    let mut shell = file(program);
    if shell == Some("busybox") {
        // All the small programs of Alpine are this one file, and the name that it was called by says which.
        shell = called.filter(|called| *called != "busybox").or_else(|| words.next().flatten());
        if !shell.is_some_and(|shell| NAMES.contains(&shell)) {
            // A `sleep` there can't be told from the shell by its file, so it counts for what it's given to run.
            return if shell.is_some() { Front::Script } else { Front::Shell };
        }
    }
    let kind = KINDS.iter().find(|kind| shell.is_some_and(|shell| kind.names.contains(&shell)));
    let runs = called.is_some() && kind.is_some_and(|kind| kind.runs_something(words).unwrap_or(false));
    if runs { Front::Script } else { Front::Shell }
}

/// Options by their names that leave a shell running what it's given. Others have it read the terminal, as `stdin`.
const LEAVE: [&str; 9] =
    ["allexport", "errexit", "noclobber", "noglob", "nounset", "pipefail", "posix", "verbose", "xtrace"];

/// Whether a word names a file to run that isn't the terminal itself, as `/dev/stdin` is.
fn is_file(word: &str) -> bool {
    !word.is_empty() && !word.starts_with(['-', '+']) && !["/dev/", "/proc/"].iter().any(|at| word.starts_with(at))
}

impl Kind {
    /// Whether these words give it a file or a text to run. None where they end too soon or aren't text.
    fn runs_something<'a>(&self, mut words: impl Iterator<Item = Option<&'a str>>) -> Option<bool> {
        let given = |word: Option<Option<&str>>| word.flatten().is_some_and(|word| !word.starts_with(['-', '+']));
        let mut is_interactive = false;
        while let Some(word) = words.next() {
            let word = word?;
            if self.sets && matches!(word, "-" | "--") {
                return Some(!is_interactive && is_file(words.next()??));
            }
            if let Some(long) = word.strip_prefix("--") {
                let (long, value) = long.split_once('=').map_or((long, None), |(long, value)| (long, Some(value)));
                if self.text.contains(&long) {
                    return Some(value.map_or_else(|| given(words.next()), |text| !text.is_empty()));
                }
                is_interactive |= long == "interactive";
                if self.valued.contains(&long) && value.is_none() {
                    words.next()?;
                } else if !self.long.contains(&long) || value.is_some() {
                    return Some(false);
                }
            } else if let Some(options) = word.strip_prefix(['-', '+']) {
                let sets = word.starts_with('+');
                let plain = if sets { "aCefhnuvx" } else { self.plain };
                let is_known = |option| plain.contains(option) || !sets && option == 'c' || self.sets && option == 'o';
                // With both, only the shell knows which word is the text.
                let is_unclear = options.contains('c') && options.contains('o');
                if sets && !self.sets || options.is_empty() || !options.chars().all(is_known) || is_unclear {
                    return Some(false);
                }
                if options.contains('c') {
                    return Some(given(words.next()));
                }
                is_interactive |= options.contains('i');
                for _ in options.matches('o') {
                    if !LEAVE.contains(&words.next()??) {
                        return Some(false);
                    }
                }
            } else {
                return Some(!is_interactive && is_file(word));
            }
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(program: &str, line: &str) -> Front {
        let words: Vec<OsString> = line.split(' ').map(Into::into).collect();
        front(Some(Path::new(program)), || Some(words))
    }

    /// A folder on the way to it may have a name that is no text.
    #[cfg(unix)]
    #[test]
    fn a_shell_is_one_wherever_its_file_is() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};

        let program = Path::new(OsStr::from_bytes(b"/tmp/\xff/bash"));
        assert!(is_shell(program));
        assert_eq!(front(Some(program), || Some(vec!["bash".into()])), Front::Shell);
        assert_eq!(front(Some(program), || Some(vec!["bash".into(), "agent".into()])), Front::Script);
    }

    /// The program is the first word of the line.
    fn kind(line: &str) -> Front {
        of(line.split(' ').next().unwrap().trim_start_matches('-'), line)
    }

    #[test]
    fn a_shell_with_a_file_or_a_text_to_run_is_a_script() {
        for line in [
            "sh agent",
            "/bin/sh agent",
            "bash -eu /usr/local/bin/agent --model best",
            "zsh -l -x agent",
            "/bin/zsh -f agent",
            "sh - agent",
            "/bin/sh - /usr/local/bin/agent",
            "bash -p agent",
            "zsh -o errexit -o pipefail agent",
            "zsh -ic agent",
            "/bin/zsh -lic agent",
            "sh -c agent",
            "dash -ec agent",
            "bash -euo pipefail -c agent",
            "bash -eu -o pipefail agent",
            "sh +e -o errexit agent",
            "bash --norc agent",
            "bash --noprofile --norc --posix --login agent",
            "bash --rcfile file agent",
            "sh -- agent",
            "mksh agent",
            "/usr/bin/zsh-5.9 agent",
            "fish agent",
            "fish -c agent",
            "fish -N --command agent",
            "fish --command=agent",
            "tcsh -f agent",
            "csh -c agent",
            "nu -c agent",
        ] {
            assert_eq!(kind(line), Front::Script, "{line}");
        }
    }

    /// Among them what `nix develop` starts, and a shell that goes on after its text.
    #[test]
    fn any_other_shell_may_read_its_commands() {
        for line in [
            "sh",
            "-zsh",
            "/bin/bash -l",
            "sh -i",
            "sh -e",
            "sh -s agent",
            "bash --rcfile agent",
            "bash --norc",
            "bash --unknown agent",
            "bash --norc=1 agent",
            "zsh -o errexit",
            "zsh -oc agent",
            "sh +c agent",
            "sh --",
            "sh -c",
            "bash -c -i agent",
            "sh ",
            "bash -i agent",
            "fish -i agent",
            "fish --interactive agent",
            "tcsh -f -i agent",
            "tcsh -ic agent",
            "sh -",
            "sh - -x",
            "zsh -o shinstdin agent",
            "zsh +o noshinstdin agent",
            "bash -o stdin agent",
            "bash -euo vi agent",
            "sh /dev/stdin",
            "sh /dev/tty",
            "bash -- /dev/fd/0",
            "sh /proc/self/fd/0",
            "mksh",
            "yash -l",
            "fish",
            "fish -C agent",
            "fish -f agent",
            "fish --init-command agent",
            "fish -- agent",
            "tcsh -s agent",
            "nu -e agent",
            "nu",
            "pwsh -ex Bypass",
            "pwsh agent",
            "elvish agent",
            "xonsh agent",
            "rc agent",
            "login -f somebody",
        ] {
            assert_eq!(kind(line), Front::Shell, "{line}");
        }
        assert_eq!(front(Some(Path::new("/bin/sh")), || Some(vec![])), Front::Shell);
    }

    /// Sofya gives the command of a new window to the shell of the account, and an agent begun so has to be heard.
    #[test]
    fn what_sofya_starts_a_command_with_is_a_script_in_each_shell() {
        for shell in ["/bin/zsh", "/bin/bash", "/bin/sh", "/usr/bin/fish", "/bin/dash", "/bin/ksh"] {
            assert_eq!(of(shell, &format!("{shell} {} agent", crate::FOR_A_LINE)), Front::Script, "{shell}");
        }
        assert_eq!(of("/bin/busybox", &format!("/bin/sh {} agent", crate::FOR_A_LINE)), Front::Script);
    }

    #[test]
    fn what_is_no_shell_is_a_program_and_what_nobody_can_read_is_unknown() {
        assert_eq!(kind("/usr/bin/node agent"), Front::Program);
        assert_eq!(kind("shell agent"), Front::Program);
        assert_eq!(front(Some(Path::new("/usr/bin/node")), || None), Front::Program);
        // The shell of another user, as after `sudo -s`, and a program that is gone or can't be looked at.
        assert_eq!(front(Some(Path::new("/bin/sh")), || None), Front::Unknown);
        assert_eq!(front(None, || Some(vec!["sh".into(), "agent".into()])), Front::Unknown);
    }

    /// There a shell and a `sleep` are the same file, and only the name that it was called by tells them apart.
    #[test]
    fn one_program_with_all_the_small_ones_is_a_shell_by_the_name_it_was_called_by() {
        let kind = |line: &str| of("/bin/busybox", line);
        assert_eq!([kind("-ash"), kind("/bin/sh -l"), kind("busybox sh"), kind("busybox")], [Front::Shell; 4]);
        for line in ["sh agent", "/bin/sh -lic agent", "busybox sh agent", "sleep 60", "cat", "busybox cat agent"] {
            assert_eq!(kind(line), Front::Script, "{line}");
        }
    }
}
