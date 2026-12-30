//! The commands that `sofya` has for sessions and windows, for people and scripts. They change the list by
//! themselves, whether or not the app runs, and it sees what changed.
//!
//! The names and the options are tmux's, since those are the ones that everyone knows.

mod attach;
mod bring;
mod come;
mod drive;
mod far;
mod files;
mod format;
mod give;
mod help;
mod keys;
mod options;
mod orders;
mod relay;
mod respawn;
mod talk;

use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, IsTerminal as _, Write as _},
    path::{self, Path, PathBuf},
    process::ExitCode,
};

pub use bring::{TO_REMOVE, There, Why, bring, can_bring, can_go, longest_wait, look_at, renew};
pub use come::receive;
use drive::{capture_pane, send_keys, type_in, wait_window};
pub use far::{Hop, ssh};
pub use files::{Landed, Parcel, Ready};
use format::Format;
use options::Given;
use orders::begin;
pub use orders::{Answer, Beginning, Order, Ordered, cover, cover_again};
use relay::relay;
pub use relay::{BEAT, Greeting, News, Window, WindowStatus, hear};
use respawn::respawn_window;
use rustix::{process::getpgrp, termios::tcgetpgrp};
use sofya_panes::text::quote;
use sofya_panes::{
    Damage, List, Pane, Start, address, check_session, current, entry, find, find_beside, find_from, free_session,
    gives_way, is_plain, last, name_after, only_session, readable, session, sessions, shell,
};

pub const USAGE: &str = include_str!("usage.txt");

/// The size of what no window has shown, nor the others of its session.
const SIZE: [u16; 2] = [80, 24];
/// All that a new shell gets from whoever types the command: an agent has variables that aren't for others,
/// and a program started by one would take itself for a part of it.
const VARIABLES: [&str; 12] = [
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TMPDIR",
    AGENT,
    "XDG_RUNTIME_DIR", // where Linux has what the user's own services answer to
    "DBUS_SESSION_BUS_ADDRESS",
    "WAYLAND_DISPLAY",
    SCREEN,
    "SOFYA_STATE_DIR",
];
/// The keys for ssh. One that came with an ssh leaves with it.
const AGENT: &str = "SSH_AUTH_SOCK";
/// Where X11 shows windows, which an ssh may bring too.
const SCREEN: &str = "DISPLAY";
/// The system's own. A shell adds the user's.
const PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// How a command ended.
#[derive(Debug)]
pub enum Outcome {
    Over(ExitCode),
    /// It's for the app to show this pane now, in the tab of the pane where somebody typed it, if it was in one.
    Show {
        pane: u32,
        from: Option<u32>,
    },
    /// It's for the app to show this machine, in a tab.
    Visit(Hop),
    /// It's for the app to say which keys it has.
    Keys,
}

enum Failure {
    /// It wasn't asked right.
    Usage(String),
    /// There's no such command.
    Unknown(String),
    /// It couldn't be done.
    Other(String),
    /// What was waited for ended badly, as its words said already.
    Bad,
    /// Whoever read what it prints has left, as `head` does.
    Unheard,
    /// Whoever is at the other end of an ssh says nothing any more.
    Silent,
    /// Somebody has a line begun there.
    Held(String),
    /// The program there didn't read all that was typed.
    Unread(String),
    /// The time for it is up.
    Late,
}

/// As ssh leaves when a link is cut.
const CUT: u8 = 255;
/// The codes for those, which whoever asked may try again. The second is the one of `timeout`.
const HELD: u8 = 3;
const LATE: u8 = 124;

impl From<String> for Failure {
    fn from(why: String) -> Self {
        Self::Other(why)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::BrokenPipe { Self::Unheard } else { Self::Other(error.to_string()) }
    }
}

/// None when there's nothing to show.
type Done = Result<Option<u32>, Failure>;

type Command = fn(&List, &[OsString]) -> Done;

/// Each with its name, and its short one if it has one.
const COMMANDS: [(&str, &str, Command); 25] = [
    ("list-sessions", "ls", list_sessions),
    ("list-windows", "lsw", list_windows),
    ("list-panes", "lsp", list_panes),
    ("new-session", "new", new_session),
    ("new-window", "neww", new_window),
    ("rename-session", "rename", rename_session),
    ("rename-window", "renamew", rename_window),
    ("swap-window", "swapw", swap_window),
    ("kill-session", "", kill_session),
    ("kill-window", "killw", kill_window),
    ("kill-pane", "killp", kill_window),
    ("sleep-window", "", sleep_window),
    ("respawn-window", "respawnw", respawn_window),
    ("respawn-pane", "respawnp", respawn_window),
    ("attach-session", "attach", attach),
    ("switch-client", "switchc", attach),
    ("has-session", "has", has_session),
    ("type", "", type_in),
    ("send-keys", "send", send_keys),
    ("wait-window", "", wait_window),
    ("capture-pane", "capturep", capture_pane),
    ("display-message", "display", display_message),
    ("list-keys", "lsk", list_keys),
    ("install", "", install),
    ("relay", "", relay),
];

/// What tmux has and Sofya hasn't, for the fingers and the agents that know it from there, with what there is instead.
const OTHERS: [(&[&str], &str); 12] = [
    (&["wait-for"], "wait-window waits until a window is done, and says how that went"),
    (&["split-window", "splitw"], "there are no splits, and new-window opens another window"),
    (
        &[
            "select-window",
            "selectw",
            "select-pane",
            "selectp",
            "next-window",
            "next",
            "previous-window",
            "prev",
            "last-window",
            "last",
            "find-window",
            "findw",
            "choose-tree",
        ],
        "every other command takes the window by -t, with no need to go there; for a person, attach -t WINDOW shows one",
    ),
    (
        &["paste-buffer", "pasteb", "load-buffer", "loadb", "set-buffer", "setb"],
        "type takes a text of any size from its input, as in: sofya type -t %17 < FILE",
    ),
    (&["pipe-pane", "pipep"], "capture-pane -S - says all that a window printed"),
    (
        &["move-window", "movew"],
        "a window stays in its session, and swap-window -s 4 -t 2 has two of them change places",
    ),
    (&["kill-server"], "each window has a server of its own, and kill-window or kill-session ends it"),
    (&["start-server", "start"], "each window has a server of its own, which begins with it"),
    (&["resize-pane", "resizep", "resize-window", "resizew"], "a window has the size of the tab that shows it"),
    (&["detach-client", "detach"], "Control B d leaves a window that shows in another terminal"),
    (&["list-clients", "lsc"], "list-sessions says which sessions somebody sees"),
    (&["set-environment", "setenv"], "new-window -e NAME=VALUE gives one to a window"),
];

/// The rest of what tmux has. A person or an agent that types one learns that it isn't here, and not that it was misspelt.
const MISSING: &str = "
bind-key bind break-pane breakp choose-buffer choose-client clear-history clearhist clear-prompt-history clearphist
clock-mode command-prompt confirm-before confirm copy-mode customize-mode delete-buffer deleteb display-menu menu
display-panes displayp display-popup popup if-shell if join-pane joinp last-pane lastp link-window linkw list-buffers
lsb list-commands lscm lock-client lockc lock-server lock lock-session locks move-pane movep next-layout nextl
previous-layout prevl refresh-client refresh rotate-window rotatew run-shell run save-buffer saveb select-layout selectl
send-prefix server-access set-hook set-option set set-window-option setw show-buffer showb show-environment showenv
show-hooks show-messages showmsgs show-options show show-prompt-history showphist show-window-options showw source-file
source suspend-client suspendc swap-pane swapp unbind-key unbind unlink-window unlinkw";

/// In no list, so that whoever finds it does so by themselves: the beginning of it is nothing.
const CANDLE: &str = "candle";

/// Where nobody would see it there's nothing to say.
fn candle() -> Result<(), Failure> {
    if has_terminal() {
        let said = attach::light()?;
        writeln!(io::stdout(), "{said}")?;
    }
    Ok(())
}

fn elsewhere(name: &OsStr) -> Option<&'static str> {
    let instead = OTHERS.iter().find(|(names, _)| names.iter().any(|one| *one == name)).map(|(_, why)| *why);
    instead.or_else(|| MISSING.split_whitespace().any(|one| one == name).then_some(""))
}

/// The command with this name, or with this short one, or else those whose name begins so.
fn commands(name: &str) -> Vec<&'static (&'static str, &'static str, Command)> {
    if name.is_empty() {
        return vec![];
    }
    let whole = COMMANDS.iter().find(|(long, short, _)| [*long, *short].contains(&name));
    let begun = || COMMANDS.iter().filter(|(long, ..)| long.starts_with(name)).collect();
    whole.map_or_else(begun, |one| vec![one])
}

/// The only one with this name.
fn named(name: &OsStr) -> Result<&'static (&'static str, &'static str, Command), Failure> {
    match name.to_str().map_or_default(commands).as_slice() {
        [] => Err(Failure::Unknown(elsewhere(name).map_or_else(
            || format!("there's no command {}", name.display()),
            |why| format!("there's no {} here{}{why}", name.display(), if why.is_empty() { "" } else { ": " }),
        ))),
        [one] => Ok(one),
        several => {
            let names: Vec<_> = several.iter().map(|(name, ..)| *name).collect();
            Err(Failure::Usage(format!("{} may be any of these: {}", name.display(), names.join(", "))))
        }
    }
}

/// Whether what comes next is a machine where to run the rest.
fn is_far(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| name == "--host" || name.starts_with("--host="))
}

/// Whether an ssh brought this command here. Whoever typed it sees another screen than the one of this machine.
fn is_from_afar() -> bool {
    env::var_os("SSH_CONNECTION").is_some()
}

/// Whether `sofya` was given one of the commands, or the beginning of some, or where to run one.
#[must_use]
pub fn is_command(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| !commands(name).is_empty())
        || elsewhere(name).is_some()
        || is_far(name)
        || name == CANDLE
}

/// Runs the first word as a command, with the others. What goes wrong it says by itself.
#[must_use]
pub fn run(words: &[OsString]) -> Outcome {
    let Some((name, arguments)) = words.split_first() else { return Outcome::Over(ExitCode::from(2)) };
    let (mut is_beside, mut is_of_keys, mut help) = (false, false, String::from("sofya --help"));
    let here = |(whole, short, command): &(&str, &str, Command)| {
        help = format!("sofya {whole} --help");
        if arguments.first().is_some_and(|first| help::asks(first)) {
            io::stdout().write_all(help::about(whole).as_bytes())?;
            return Ok(None);
        }
        (is_beside, is_of_keys) = (*whole == "new-window", *whole == "list-keys");
        check_beginning(name, [whole, short], arguments)?;
        let list = List::open()?;
        // Only a person changes what a tab shows: a script has no terminal to type in.
        let typed = || own(&list, &list.read().ok()?).ok().map(|pane| pane.number);
        Ok(command(&list, arguments)?.map(|pane| (pane, io::stdin().is_terminal().then(typed).flatten())))
    };
    let done = if is_far(name) {
        match far::run(words) {
            Ok(Some(hop)) => return Outcome::Visit(hop),
            Ok(None) => Ok(None),
            Err(failure) => Err(failure),
        }
    } else if words == [CANDLE] {
        candle().map(|()| None)
    } else {
        named(name).and_then(here)
    };
    match done {
        Ok(None) if is_of_keys => Outcome::Keys,
        Ok(None) => Outcome::Over(ExitCode::SUCCESS),
        Ok(Some((pane, from))) => match Place::of(is_from_afar(), is_somebody_elses(), is_beside) {
            Place::App => Outcome::Show { pane, from },
            Place::Caller => call(Some(pane)).unwrap_or_else(|said| {
                // It's there all the same.
                if is_beside || !has_terminal() { Outcome::Over(ExitCode::SUCCESS) } else { show_here(pane, &said) }
            }),
            Place::Here => show_here_unless(|| Outcome::Show { pane, from }, |said| show_here(pane, said)),
        },
        Err(failure) => fail(failure, &help),
    }
}

/// Where what a command has to show is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// In the app of this machine.
    App,
    /// In the window of Sofya at the other end of an ssh, and in this terminal if it's in no such window.
    Caller,
    /// In this terminal, which is somebody else's.
    Here,
}

impl Place {
    /// For what was typed in a terminal that's `somebody_elses`, or not. `is_beside` is for a window that opens in a session, which
    /// tmux shows only to whoever is there.
    const fn of(from_afar: bool, somebody_elses: bool, is_beside: bool) -> Self {
        match (from_afar, somebody_elses && !is_beside) {
            (true, _) => Self::Caller,
            (false, true) => Self::Here,
            (false, false) => Self::App,
        }
    }
}

/// Shows it in the terminal where this was typed, which is no window of Sofya, until its user leaves it. `said` is what came from
/// there already.
fn show_here(pane: u32, said: &[u8]) -> Outcome {
    let done = List::open().map_err(Failure::from).and_then(|list| attach::show(&list, pane, said));
    done.map_or_else(|failure| fail(failure, "sofya --help"), |()| Outcome::Over(ExitCode::SUCCESS))
}

/// What `sofya` alone does for whoever came by ssh, or has no app here.
///
/// The window of theirs that shows this terminal goes on with this machine, and any other terminal shows the last window where
/// they were, or a first one.
#[must_use]
pub fn go_to_last() -> Outcome {
    if is_from_afar() {
        return call(None).unwrap_or_else(|said| show_last(&said));
    }
    let nowhere = || fail(Failure::Other("this is a window of Sofya already".into()), "sofya --help");
    show_here_unless(nowhere, show_last)
}

/// Nothing is drawn inside of a window of Sofya: then it's this. A program there may have lost the variable that says where it is.
fn show_here_unless(in_a_window: impl FnOnce() -> Outcome, show: impl FnOnce(&[u8]) -> Outcome) -> Outcome {
    match come::is_window() {
        Ok((true, _)) => in_a_window(),
        Ok((false, said)) => show(&said),
        Err(failure) => fail(failure, "sofya --help"),
    }
}

fn show_last(said: &[u8]) -> Outcome {
    let find = || {
        let list = List::open()?;
        let panes = list.read_all()?;
        let Some(name) = last_session(&panes, None) else {
            return Ok(begin(&list, &Beginning { folder: env::current_dir().ok(), ..Beginning::default() })?);
        };
        let found = entry(&panes, name, |pane| list.is_awake(pane));
        found.map(|pane| pane.number).ok_or_else(|| Failure::Other("there are no sessions".into()))
    };
    find().map_or_else(|failure| fail(failure, "sofya --help"), |pane| show_here(pane, said))
}

/// Whether somebody types and reads here. What runs in the background of a shell may do neither.
fn has_terminal() -> bool {
    let is_in_front = || tcgetpgrp(io::stdin()).is_ok_and(|front| front == getpgrp());
    io::stdin().is_terminal() && io::stdout().is_terminal() && is_in_front()
}

/// Whether somebody types and reads here, and this is no window of any Sofya, not even by a tmux: the app shows what's asked for
/// in those.
fn is_somebody_elses() -> bool {
    has_terminal() && env::var_os("SOFYA_PANE").is_none()
}

/// Whether somebody typed this in a terminal of this machine that's no window of Sofya.
#[must_use]
pub fn is_in_another_terminal() -> bool {
    is_somebody_elses() && !is_from_afar()
}

/// Says what went wrong.
fn fail(failure: Failure, help: &str) -> Outcome {
    match failure {
        Failure::Usage(why) => {
            eprintln!("sofya: {why}; {help} says how");
            Outcome::Over(ExitCode::from(2))
        }
        Failure::Unknown(why) => {
            eprintln!("sofya: {why}; sofya --help lists what there is");
            Outcome::Over(ExitCode::from(2))
        }
        Failure::Other(why) => {
            eprintln!("sofya: {why}");
            Outcome::Over(ExitCode::FAILURE)
        }
        Failure::Bad | Failure::Unheard => Outcome::Over(ExitCode::FAILURE),
        Failure::Silent => Outcome::Over(ExitCode::from(CUT)),
        Failure::Held(why) => {
            eprintln!("sofya: {why}");
            Outcome::Over(ExitCode::from(HELD))
        }
        Failure::Unread(why) => {
            eprintln!("sofya: {why}");
            Outcome::Over(ExitCode::from(LATE))
        }
        Failure::Late => {
            eprintln!("sofya: the time is up");
            Outcome::Over(ExitCode::from(LATE))
        }
    }
}

/// The window of this list where this was typed, by a person.
#[must_use]
pub fn typed_in() -> Option<u32> {
    let list = List::open().ok().filter(|_| io::stdin().is_terminal())?;
    own(&list, &list.read().ok()?).ok().map(|pane| pane.number)
}

/// Whether `sofya` alone is for the window at the other end of an ssh.
#[must_use]
pub fn is_called_from_afar() -> bool {
    is_from_afar() && has_terminal()
}

/// Whether these words after `sofya` ask for the last window where somebody was, whichever that is, and for nothing else.
#[must_use]
pub fn goes_to_last(words: &[&str]) -> bool {
    match words {
        [] => true,
        [name] => matches!(commands(name).as_slice(), [("attach-session", ..)]),
        _ => false,
    }
}

/// Has the window that shows this terminal come here, to this pane or to where somebody was last. None if it's no window of
/// Sofya.
#[must_use]
pub fn called(pane: Option<u32>) -> Option<Outcome> {
    call(pane).ok()
}

/// The same, with what the terminal said if it's no window of Sofya.
fn call(pane: Option<u32>) -> Result<Outcome, Vec<u8>> {
    match List::open().map_err(Failure::from).and_then(|list| come::come(&list, pane)) {
        Ok(come::Called::Came) => return Ok(Outcome::Over(ExitCode::SUCCESS)),
        Ok(come::Called::Nobody(said)) => return Err(said),
        Err(Failure::Other(why)) => eprintln!("sofya: {why}"),
        Err(_) => {} // Control C
    }
    Ok(Outcome::Over(ExitCode::FAILURE))
}

/// One that ends a shell is not guessed from its beginning, unless it says which: `sl` is a slip away from `ls`.
fn check_beginning(name: &OsStr, whole: [&str; 2], arguments: &[OsString]) -> Result<(), Failure> {
    let [long, _] = whole;
    let ends = long == "sleep-window" || ["kill-", "respawn-"].iter().any(|ends| long.starts_with(ends));
    if !ends || whole.iter().any(|whole| name == *whole) || parse(long, arguments, "k", "t")?.has('t') {
        return Ok(());
    }
    let name = name.display();
    Err(Failure::Usage(format!("{name} may be {long}, which ends a shell: write all of it, or say which one with -t")))
}

/// It's for another machine: see `far.rs`. Here whoever types this has it already.
fn install(_: &List, _: &[OsString]) -> Done {
    Err(Failure::Usage("install is for another machine, as in sofya --host HOST install".into()))
}

fn parse(name: &str, arguments: &[OsString], flags: &str, valued: &str) -> Result<Given, Failure> {
    Given::parse(name, arguments, flags, valued).map_err(Failure::Usage)
}

/// The same, with options that are words.
fn parse_with(
    name: &str,
    arguments: &[OsString],
    flags: &str,
    valued: &str,
    words: &[&'static str],
) -> Result<Given, Failure> {
    Given::parse_with(name, arguments, flags, valued, words).map_err(Failure::Usage)
}

/// One that takes nothing but options.
fn parse_alone(name: &str, arguments: &[OsString], flags: &str, valued: &str) -> Result<Given, Failure> {
    let given = parse(name, arguments, flags, valued)?;
    check_alone(name, &given)?;
    Ok(given)
}

fn check_alone(name: &str, given: &Given) -> Result<(), Failure> {
    let extra = given.rest.first().map(|extra| Failure::Usage(format!("{name} doesn't take {}", extra.display())));
    extra.map_or(Ok(()), Err)
}

/// What `-F` wants said of each, if it was given.
fn format(given: &Given) -> Result<Option<Format<'_>>, Failure> {
    let format = given.text('F').map_err(Failure::Usage)?;
    format.map(Format::parse).transpose().map_err(Failure::Usage)
}

/// One that takes a name.
fn parse_name(command: &str, arguments: &[OsString]) -> Result<(Given, String), Failure> {
    let given = parse(command, arguments, "", "t")?;
    let [name] = given.rest.as_slice() else {
        return Err(Failure::Usage(format!("{command} takes one name")));
    };
    let name = name.to_str().ok_or_else(|| Failure::Other("a name is text".into()))?.to_owned();
    Ok((given, name))
}

/// The one that `-t` names, by its session, or where this was typed.
fn target<'a>(list: &List, panes: &'a [Pane], given: &Given) -> Result<&'a Pane, Failure> {
    let target = given.text('t').map_err(Failure::Usage)?;
    target.map_or_else(|| own(list, panes), |target| Ok(find(panes, target)?))
}

/// The window that this option names, which may leave out the session where this was typed.
fn window<'a>(list: &List, panes: &'a [Pane], given: &Given, option: char) -> Result<&'a Pane, Failure> {
    let own = own(list, panes);
    let Some(target) = given.text(option).map_err(Failure::Usage)? else { return own };
    Ok(find_from(panes, target, own.ok().map(|pane| pane.session.as_str()))?)
}

/// Where this was typed.
fn own<'a>(list: &List, panes: &'a [Pane]) -> Result<&'a Pane, Failure> {
    // Inside tmux it's the one where the server of that tmux began, which may be another by now.
    let own = env::var("SOFYA_PANE").ok().filter(|_| env::var_os("TMUX").is_none());
    let own = own.ok_or_else(|| unsaid(panes, "this isn't typed in a window of Sofya: say which one with -t"))?;
    if !is_inside(list) {
        return Err(unsaid(panes, "this is typed in a window of another copy of Sofya: say which one with -t"));
    }
    Ok(find(panes, &own)?)
}

/// Whether this runs in a window of this list, even if by a tmux. Another list has another window with the same number.
fn is_inside(list: &List) -> bool {
    let same = |other| Path::new(&other).canonicalize().ok() == list.state().canonicalize().ok();
    env::var_os("SOFYA_LIST").is_some_and(same)
}

/// What to do where Sofya was just installed.
const NONE: &str = "there's no session yet: new-session begins one";

/// Whether there's no session, as far as `ls` shows.
fn has_none(panes: &[Pane]) -> bool {
    panes.iter().all(|pane| pane.covered)
}

/// Somebody has to say which window it is, and no `-t` can while `ls` shows none.
fn unsaid(panes: &[Pane], why: &str) -> Failure {
    if has_none(panes) {
        return NONE.to_owned().into();
    }
    Failure::Usage(why.into())
}

/// Each in a line of its own, whatever a folder or a window is called.
fn say(lines: impl IntoIterator<Item = String>) -> Done {
    let mut out = io::stdout().lock();
    for line in lines {
        writeln!(out, "{}", readable(&line))?;
    }
    Ok(None)
}

fn list_sessions(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("list-sessions", arguments, "", "F")?;
    let format = format(&given)?;
    let panes = in_sight(list.read()?);
    if let Some(format) = format {
        let current = sessions(&panes).into_iter().filter_map(|name| current(&panes, name));
        return say_all(current.map(|pane| format.say(list, &panes, pane)));
    }
    let line = |name| {
        let (mut all, mut awake, mut is_shown) = (0, 0, false);
        for pane in session(&panes, name) {
            all += 1;
            awake += usize::from(list.process(pane.number)?.is_some());
            is_shown |= answered(list.status(pane.number))?.is_some_and(|status| status.shown);
        }
        let windows = if all == 1 { "window" } else { "windows" };
        Ok(format!("{name}: {all} {windows}, {awake} awake{}", if is_shown { " (attached)" } else { "" }))
    };
    say_all(sessions(&panes).into_iter().map(line))
}

/// The same as `say`, or why nobody can tell what one of them is.
fn say_all(lines: impl Iterator<Item = io::Result<String>>) -> Done {
    say(lines.collect::<io::Result<Vec<_>>>()?)
}

/// What a server said. None for one that hangs too: it's awake, and says nothing more.
fn answered<T>(said: io::Result<Option<T>>) -> io::Result<Option<T>> {
    match said {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        said => said,
    }
}

/// Without those that their user can't see in the app either, unless one is asked for.
fn in_sight(panes: Vec<Pane>) -> Vec<Pane> {
    panes.into_iter().filter(|pane| !pane.covered).collect()
}

fn list_windows(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("list-windows", arguments, "a", "tF")?;
    let format = format(&given)?;
    let all = given.has('a');
    let panes = if all { in_sight(list.read_all()?) } else { list.read_all()? };
    let only = if all { None } else { Some(target(list, &panes, &given)?.session.as_str()) };
    // One that can't be read may be of this session too.
    let wanted = |pane: &&Pane| pane.damage.is_some() || only.is_none_or(|only| pane.session == only);
    say_all(panes.iter().filter(wanted).map(|pane| line(list, &panes, pane, format.as_ref())))
}

fn list_panes(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("list-panes", arguments, "as", "tF")?;
    let format = format(&given)?;
    let all = given.has('a');
    let panes = if all { in_sight(list.read_all()?) } else { list.read_all()? };
    let target = if all { None } else { Some(window(list, &panes, &given, 't')?) };
    let wanted = |pane: &&Pane| {
        target.is_none_or(|one| if given.has('s') { pane.session == one.session } else { pane.number == one.number })
    };
    say_all(panes.iter().filter(wanted).map(|pane| line(list, &panes, pane, format.as_ref())))
}

/// `notes:2 %17 awake vim ~/notes`, and the name of the window if somebody gave it one. Of one that can't be
/// read, its number and its file.
fn line(list: &List, panes: &[Pane], pane: &Pane, format: Option<&Format<'_>>) -> io::Result<String> {
    if let Some(format) = format {
        return format.say(list, panes, pane);
    }
    if let Some(damage) = &pane.damage {
        let how = if matches!(damage, Damage::Broken(_)) { "damaged" } else { "unread" };
        return Ok(format!("- %{} {how} - {} ({damage})", pane.number, short(&list.place(pane.number).file)));
    }
    let is_awake = list.process(pane.number)?.is_some();
    let status = answered(list.status(pane.number))?;
    let program = status.as_ref().and_then(|status| status.programs.first()).map_or("-", String::as_str);
    let folder = status.as_ref().and_then(|status| status.folder.as_ref()).map(PathBuf::from);
    let folder = folder.or_else(|| pane.folder.clone()).map_or_else(|| "-".into(), |folder| short(&folder));
    let awake = if is_awake { "awake" } else { "asleep" };
    let name = if pane.name.is_empty() { String::new() } else { format!(" ({})", pane.name) };
    Ok(format!("{} %{} {awake} {program} {folder}{name}", address(panes, pane), pane.number))
}

fn short(folder: &Path) -> String {
    let at_home = env::home_dir().and_then(|home| Some(folder.strip_prefix(home).ok()?.to_owned()));
    match at_home {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

fn new_session(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("new-session", arguments, "dP", "snceF")?;
    let name = given.text('s').map_err(Failure::Usage)?;
    if let Some(name) = name {
        check_session(name)?;
        list.free_name(name)?;
    }
    make(list, &given, |panes, folder| match name {
        Some(name) if session(panes, name).next().is_some() => Err(format!("there's a session {name} already").into()),
        Some(name) => Ok(name.to_owned()),
        None => Ok(unnamed(panes, folder)),
    })
}

/// What a session is called that begins in this folder, when nobody says.
fn unnamed(panes: &[Pane], folder: &Path) -> String {
    free_session(&name_after(Some(folder)), panes)
}

/// With no session yet, and none named, it begins one: it's the first command of many, and there's nothing else that they could mean.
fn new_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("new-window", arguments, "dP", "tnceF")?;
    make(list, &given, |panes, folder| match target(list, panes, &given) {
        Err(_) if !given.has('t') && has_none(panes) => Ok(unnamed(panes, folder)),
        found => Ok(found?.session.clone()),
    })
}

/// Adds a window to the session that `choose` names. It starts if there's something to run in it.
fn make(list: &List, given: &Given, choose: impl FnOnce(&[Pane], &Path) -> Result<String, Failure>) -> Done {
    let format = format(given)?;
    if format.is_some() && !given.has('P') {
        return Err(Failure::Usage("-F says what -P prints".into()));
    }
    let folder = folder(given.all('c').last())?;
    let command = command_line(&given.rest);
    let environment = environment(given)?;
    let shows = !given.has('d');
    if command.is_empty() && !shows && given.has('e') {
        return Err(Failure::Usage("-e is for what starts now, and this window will sleep: give it a command".into()));
    }
    // It would come to the front, where the next keys of whoever is there would go: a program that works in one of
    // these windows, with no terminal to type in, has no reason to. A launcher does, since a person chose it there.
    // Nor has a program that came by ssh. A person who did may have a window there, which comes: see `come.rs`.
    let is_person = io::stdin().is_terminal() || !is_from_afar() && env::var_os("SOFYA_PANE").is_none();
    let comes = shows && is_person;
    let name = given.text('n').map_err(Failure::Usage)?.unwrap_or_default().to_owned();
    let mut size = SIZE;
    let pane = list.add(|panes| {
        let session = choose(panes, &folder)?;
        size = current(panes, &session).and_then(|pane| pane.size).unwrap_or(SIZE);
        let (folder, command, size) = (Some(folder.clone()), command.clone(), Some(size));
        Ok::<_, Failure>(Pane { session, kept: !comes, name, folder, command, size, ..Pane::default() })
    })?;
    if shows || !command.is_empty() {
        let how =
            Start { command: &command, environment: Some(&environment), size: Some(size), from_afar: is_from_afar() };
        list.start(&pane, how)?;
    }
    if given.has('P') {
        // For somebody's -t, which needs its number while the other name says nothing.
        let panes = list.read_all()?;
        let address = address(&panes, &pane);
        let short = || if address.ends_with('-') { format!("%{}", pane.number) } else { address };
        say([format.map_or_else(|| Ok(short()), |format| format.say(list, &panes, &pane))?])?;
    }
    Ok(comes.then_some(pane.number))
}

fn folder(given: Option<&OsStr>) -> Result<PathBuf, Failure> {
    let folder = match given {
        Some(folder) => path::absolute(folder)?,
        None => env::current_dir()?,
    };
    if folder.is_dir() { Ok(folder) } else { Err(format!("{} isn't a folder", folder.display()).into()) }
}

/// Through the user's shell, or a program that only their files put in the `PATH` would not be found.
fn command_line(words: &[OsString]) -> Vec<OsString> {
    let line = match words {
        [] => return vec![],
        [line] => line.clone(),
        words => words.iter().map(|word| quote(word)).collect::<Vec<_>>().join(OsStr::new(" ")),
    };
    vec![shell(), "-lic".into(), line]
}

fn environment(given: &Given) -> Result<Vec<(OsString, OsString)>, Failure> {
    let lasts = |name: &&&str| ![AGENT, SCREEN].contains(name) || !is_from_afar();
    let kept = VARIABLES.iter().filter(lasts).filter_map(|name| Some((OsString::from(name), env::var_os(name)?)));
    let mut environment: Vec<_> = kept.chain([("PATH".into(), PATH.into())]).collect();
    for pair in given.all('e') {
        let pair = pair.to_str().and_then(|pair| pair.split_once('=')).filter(|(name, _)| !name.is_empty());
        let (name, value) = pair.ok_or_else(|| Failure::Usage("-e takes NAME=VALUE".into()))?;
        environment.push((name.into(), value.into()));
    }
    Ok(environment)
}

fn rename_session(list: &List, arguments: &[OsString]) -> Done {
    let (given, name) = parse_name("rename-session", arguments)?;
    let old = target(list, &list.read()?, &given)?.session.clone();
    if old != name {
        list.free_name(&name)?;
    }
    list.rename_session(&old, &name)??;
    Ok(None)
}

fn rename_window(list: &List, arguments: &[OsString]) -> Done {
    let (given, name) = parse_name("rename-window", arguments)?;
    let panes = list.read_all()?;
    let pane = window(list, &panes, &given, 't')?;
    check_read(pane)?;
    let number = pane.number;
    if list.edit(number, |pane| pane.name = name)? { Ok(None) } else { Err(format!("%{number} has just ended").into()) }
}

/// Whether what the list says of it could be read. Only one that's known to be damaged is good for nothing.
fn check_read(pane: &Pane) -> Result<(), Failure> {
    let number = pane.number;
    match &pane.damage {
        None => Ok(()),
        Some(Damage::Broken(_)) => {
            Err(format!("%{number} can't be read: all there is to do with it is kill-window").into())
        }
        Some(Damage::Unread(why)) => {
            Err(format!("%{number} can't be read now, and may be as good as ever: {why}").into())
        }
    }
}

fn kill_session(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("kill-session", arguments, "", "t")?;
    let panes = list.read()?;
    for pane in session(&panes, &target(list, &panes, &given)?.session) {
        list.kill(pane.number)?;
    }
    Ok(None)
}

fn kill_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("kill-window", arguments, "", "t")?;
    list.kill(window(list, &list.read_all()?, &given, 't')?.number)?;
    Ok(None)
}

/// tmux goes to another window by this, with `-d` or without. Here everybody stays in the one where they are,
/// whatever its place is by then, and `-d` is taken for the fingers that type it.
fn swap_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("swap-window", arguments, "d", "st")?;
    let panes = list.read_all()?;
    let find = |option| {
        let beside = given.text(option).ok().flatten().zip(own(list, &panes).ok());
        let beside = beside.and_then(|(target, own)| find_beside(&panes, target, own));
        beside.map_or_else(|| window(list, &panes, &given, option), |found| Ok(found?))
    };
    let [one, other] = [find('s')?, find('t')?];
    [one, other].into_iter().try_for_each(check_read)?;
    if one.session != other.session {
        let [one, other] = [one, other].map(|pane| address(&panes, pane));
        return Err(format!("{one} and {other} are in two sessions, and a window stays in its own").into());
    }
    if list.swap(one.number, other.number)? { Ok(None) } else { Err("one of them has just ended".to_owned().into()) }
}

fn sleep_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("sleep-window", arguments, "", "t")?;
    list.sleep(window(list, &list.read_all()?, &given, 't')?.number)?;
    Ok(None)
}

/// Without `-t`, the session that somebody was in last, and not the one where this was typed. A session where
/// nobody was yet comes after the others.
fn attach(list: &List, arguments: &[OsString]) -> Done {
    // `-d` is a habit from tmux, where others may stay in the window: here the last to come always has it alone.
    let given = parse_alone("attach-session", arguments, "d", "t")?;
    let panes = list.read_all()?;
    let own = own(list, &panes).ok().map(|pane| pane.session.as_str());
    if is_from_afar() && !is_called_from_afar() {
        return Err("this shows a window in a terminal, and there's none here: ssh -t gives one".to_owned().into());
    }
    if own.is_some() && !io::stdin().is_terminal() {
        let why = "this shows a window to a person, and nobody typed it: -t alone is enough for any other command";
        return Err(why.to_owned().into());
    }
    let session = if let Some(target) = given.text('t').map_err(Failure::Usage)? {
        only_session(target, own.is_some())
    } else {
        let none = || own.map_or_else(|| NONE.into(), |own| format!("{own} is the only session"));
        Some(last_session(&panes, own).ok_or_else(none)?)
    };
    let entry = session.and_then(|name| entry(&panes, name, |pane| list.is_awake(pane)));
    let pane = entry.map_or_else(|| window(list, &panes, &given, 't'), Ok)?;
    check_read(pane).map(|()| Some(pane.number))
}

/// The one that somebody was in last, but for their `own`. Not a tab that nobody made a session of, unless there's nothing else.
fn last_session<'a>(panes: &'a [Pane], own: Option<&str>) -> Option<&'a str> {
    let others =
        || panes.iter().filter(|pane| pane.damage.is_none() && !pane.covered && Some(pane.session.as_str()) != own);
    let named = || others().filter(|pane| !is_plain(panes, &pane.session));
    let found = last(named()).or_else(|| named().next()).or_else(|| last(others())).or_else(|| others().next());
    found.map(|pane| pane.session.as_str())
}

fn has_session(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("has-session", arguments, "", "t")?;
    let panes = list.read_all()?;
    let found = window(list, &panes, &given, 't')?;
    // Who asks this makes one if there's none, and `new-session` would. Otherwise they'd type in somebody's tab.
    let name = given.text('t').ok().flatten().and_then(|target| only_session(target, false));
    if name == Some(&found.session) && gives_way(&panes, &found.session) {
        return Err(
            format!("there's no session {0}: %{1} is a tab that nobody named", found.session, found.number).into()
        );
    }
    Ok(None)
}

/// `run` leaves the rest to the app.
fn list_keys(_: &List, arguments: &[OsString]) -> Done {
    parse_alone("list-keys", arguments, "", "").map(|_| None)
}

/// Prints here what a format says of the window. Nothing shows there, so without `-p` it's refused.
fn display_message(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("display-message", arguments, "p", "tF")?;
    if !given.has('p') {
        return Err(Failure::Usage("display-message shows nothing in a window: with -p it prints here".into()));
    }
    let words = given.rest.join(OsStr::new(" "));
    let words = words.to_str().ok_or_else(|| Failure::Other("a message is text".into()))?;
    let wanted = if words.is_empty() { given.text('F').map_err(Failure::Usage)?.unwrap_or("#S:#I #D") } else { words };
    let format = Format::parse(wanted).map_err(Failure::Usage)?;
    let panes = list.read_all()?;
    let pane = window(list, &panes, &given, 't')?;
    say([format.say(list, &panes, pane)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_shows_where_its_user_is() {
        for (from_afar, somebody_elses, is_beside, wanted) in [
            (false, false, false, Place::App),  // typed in a window of Sofya, or by a script
            (false, false, true, Place::App),   // the same
            (false, true, false, Place::Here),  // Terminal.app
            (false, true, true, Place::App),    // a new window has its place among those of its session
            (true, true, false, Place::Caller), // an ssh from anywhere
            (true, false, false, Place::Caller),
            (true, true, true, Place::Caller),
        ] {
            assert_eq!(
                Place::of(from_afar, somebody_elses, is_beside),
                wanted,
                "{from_afar} {somebody_elses} {is_beside}"
            );
        }
    }

    #[test]
    fn a_command_goes_to_the_shell_as_it_was_given() {
        let line = |words: &[&str]| {
            let words: Vec<_> = words.iter().map(OsString::from).collect();
            command_line(&words).pop().map(|line| line.into_string().unwrap())
        };
        assert_eq!(line(&[]), None);
        assert_eq!(line(&["make && ls"]).unwrap(), "make && ls", "a line for it to read");
        assert_eq!(line(&["echo", "it's", "a  b", "$HOME", ""]).unwrap(), r"'echo' 'it'\''s' 'a  b' '$HOME' ''");
    }

    #[test]
    fn the_beginning_of_a_command_is_enough_when_no_other_has_it() {
        let found = |name: &str| commands(name).iter().map(|(name, ..)| *name).collect::<Vec<_>>();
        for (name, command) in [
            ("a", "attach-session"),
            ("at", "attach-session"),
            ("attach", "attach-session"),
            ("ls", "list-sessions"),
            ("list-s", "list-sessions"),
            ("new", "new-session"), // though a new-window begins so too
            ("neww", "new-window"),
            ("rename", "rename-session"),
            ("sw", "swap-window or switch-client"),
            ("swap", "swap-window"),
            ("swapw", "swap-window"),
            ("sl", "sleep-window"),
            ("kill-p", "kill-pane"),
            ("n", "new-session or new-window"),
            ("kill", "kill-session or kill-window or kill-pane"),
        ] {
            assert_eq!(found(name).join(" or "), command, "{name}");
            assert!(is_command(name.as_ref()));
        }
        assert!(is_command("--host".as_ref()) && is_command("--host=there".as_ref()));
        assert!(is_command(CANDLE.as_ref()) && !USAGE.contains(CANDLE));
        for name in
            ["", "lss", "x", "can", "candl", "candles", "-", "-e", "--help", "--hosts", "swapww", "new-session-"]
        {
            assert!(!is_command(name.as_ref()), "{name:?}");
        }
        for (long, short, _) in COMMANDS {
            assert!(USAGE.contains(long) && USAGE.contains(short), "{long} is in the help");
        }
    }

    /// Whoever writes a script reads it there, and nowhere else.
    #[test]
    fn the_help_says_each_way_that_a_wait_ends() {
        let ends = USAGE.split("A wait ends with one of: ").nth(1).unwrap().split("The codes").next().unwrap();
        for how in ["ended", "idle", "done", "error", "blocked", drive::FOUND] {
            assert!(ends.contains(how), "{how}");
        }
        assert!(help::about("display-message").contains("[-F] FORMAT"));
    }

    /// One that is said elsewhere, and only there.
    #[test]
    fn whoever_comes_from_tmux_is_told_what_there_is_instead() {
        for (names, why) in OTHERS {
            assert!(names.iter().all(|name| elsewhere(name.as_ref()) == Some(why)), "{names:?}");
            let has = |name: &&&str| COMMANDS.iter().any(|(long, short, _)| [long, short].contains(name));
            assert_eq!(names.iter().find(has), None, "it's here");
            let ours = COMMANDS.iter().any(|(long, ..)| why.contains(long)) || why.contains("attach -t");
            assert!(ours || ["resize-pane", "start-server", "detach-client"].contains(&names[0]), "{names:?}: {why}");
        }
        assert!(elsewhere("movew".as_ref()).unwrap().contains("swap-window"));
    }

    #[test]
    fn a_folder_at_home_is_short() {
        let home = env::home_dir().unwrap();
        assert_eq!([short(&home), short(&home.join("a/b")), short(Path::new("/usr"))], ["~", "~/a/b", "/usr"]);
    }
}
