//! The commands for sessions and windows, for people and scripts. They change the list on disk whether or not the app
//! runs, and the app sees the change.
//!
//! Names and options are tmux's, since those are the ones that people know.

mod attach;
mod between;
mod bring;
mod come;
mod drive;
mod far;
mod files;
mod first;
mod format;
mod give;
mod help;
mod keys;
mod look;
mod options;
mod orders;
mod owed;
pub mod paint;
mod relay;
mod report;
mod respawn;
mod split;
mod suggested;
mod talk;

use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, IsTerminal as _, Write as _},
    path::{self, Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use between::Pair;
pub use between::{Question, asked};
pub use bring::{TO_REMOVE, There, Why, bring, can_bring, can_go, longest_wait, look_at, renew};
pub use come::receive;
use drive::{activity, capture_pane, send_keys, tone, type_in, wait_window};
pub use far::{Hop, ssh};
pub use files::{Landed, Parcel, Ready};
use format::Format;
pub use look::{NO_ROOM, open_beside};
use options::Given;
use orders::begin;
pub use orders::{Answer, Beginning, Look, Order, Ordered, cover, cover_again, regrow, split};
use paint::{Line, Tone};
use relay::relay;
pub use relay::{BEAT, Greeting, News, Window, WindowStatus, hear, shapes};
pub use report::{asks_for_report, report};
use respawn::respawn_window;
use rustix::{process::getpgrp, termios::tcgetpgrp};
use sofya_panes::text::quote;
use sofya_panes::{
    Damage, Found, List, Pane, Start, Window as Tiles, Windows, check_session, current, free_session, gives_way, last,
    name_after, only_session, readable, session, shell, without_damaged,
};

pub const USAGE: &str = include_str!("usage.txt");

/// How long to wait for a server to say what runs there, only to name it.
const NAMING: Duration = Duration::from_millis(200);
/// The size of a window that was never shown, in a session where none was.
const SIZE: [u16; 2] = [80, 24];
/// A new shell gets only these from whoever types the command. An agent has variables that aren't for others, and a
/// program that got them would take itself for a part of that agent.
const VARIABLES: [&str; 12] = [
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TMPDIR",
    AGENT,
    "XDG_RUNTIME_DIR", // where Linux has the sockets of the user's services
    "DBUS_SESSION_BUS_ADDRESS",
    "WAYLAND_DISPLAY",
    SCREEN,
    "SOFYA_STATE_DIR",
];
/// The keys for ssh. Those that came with an ssh are gone when it ends.
const AGENT: &str = "SSH_AUTH_SOCK";
/// Where X11 shows windows, which may also come with an ssh.
const SCREEN: &str = "DISPLAY";
/// The system's own. A shell adds the user's.
const PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

#[derive(Debug)]
pub enum Outcome {
    Over(ExitCode),
    /// The app has to show this pane, in the tab of `from` if that's where somebody typed the command.
    Show {
        pane: u32,
        from: Option<u32>,
    },
    Visit(Hop),
    /// The app has to print its keys: all of them, or those that answer to these words.
    Keys(Vec<String>),
    /// The app has to show or hide the status line, where it shows this pane or everywhere.
    Status {
        pane: Option<u32>,
        shows: bool,
    },
}

enum Failure {
    /// It was typed wrong.
    Usage(String),
    /// It was no failure: somebody asked for the help of the command.
    Help,
    Unknown(String),
    Other(String),
    /// What was waited for ended badly, and that was printed already.
    Bad,
    /// Whoever read the output has left, as `head` does.
    Unheard,
    /// The other end of the ssh went silent.
    Silent,
    /// Somebody has an unfinished line there.
    Held(String),
    /// The program there didn't read all that was typed.
    Unread(String),
    Late,
}

/// The code of ssh when a connection is cut.
const CUT: u8 = 255;
/// For what may be worth trying again. The second is the code of `timeout`.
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

type Done = Result<Option<u32>, Failure>;

type Command = fn(&List, &[OsString]) -> Done;

/// Each command with its long name, and its short one or an empty string.
const COMMANDS: [(&str, &str, Command); 33] = [
    ("list-sessions", "ls", list_sessions),
    ("list-windows", "lsw", list_windows),
    ("list-panes", "lsp", list_panes),
    ("new-session", "new", new_session),
    ("new-window", "neww", new_window),
    ("split-window", "splitw", split::split_window),
    ("join-pane", "joinp", split::join_pane),
    ("move-pane", "movep", split::join_pane),
    ("break-pane", "breakp", split::break_pane),
    ("resize-pane", "resizep", split::resize_pane),
    ("select-pane", "selectp", split::select_pane),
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
    ("set-option", "set", |list, arguments| status(list, arguments).map(|_| None)),
    ("look", "", look::look),
    ("list-keys", "lsk", |_, arguments| key_words(arguments).map(|_| None)),
    ("install", "", install),
    ("relay", "", relay),
];

/// What tmux has and Sofya doesn't, with what to use instead.
const OTHERS: [(&[&str], &str); 14] = [
    (&["wait-for"], "wait-window waits until a window is done, and says how that went"),
    (
        &[
            "select-window",
            "selectw",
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
    (&["swap-pane", "swapp", "rotate-window", "rotatew"], "join-pane -h -s %18 -t %17 puts %18 at the right of %17"),
    (&["select-layout", "selectl"], "resize-pane -t %17 -x 30% gives a split that much of the room"),
    (&["last-pane", "lastp"], "select-pane -t %17 takes the keyboard of whoever types it there"),
    (&["resize-window", "resizew"], "a window has the size of the tab that shows it"),
    (&["detach-client", "detach"], "Control B d leaves a window that shows in another terminal"),
    (&["list-clients", "lsc"], "list-sessions says which sessions somebody sees"),
    (&["set-environment", "setenv"], "new-window -e NAME=VALUE gives one to a window"),
];

/// The other commands of tmux, so that typing one says that it isn't here instead of calling it a typo.
const MISSING: &str = "
bind-key bind choose-buffer choose-client clear-history clearhist clear-prompt-history clearphist
clock-mode command-prompt confirm-before confirm copy-mode customize-mode delete-buffer deleteb display-menu menu
display-panes displayp display-popup popup if-shell if link-window linkw list-buffers
lsb list-commands lscm lock-client lockc lock-server lock lock-session locks next-layout nextl
previous-layout prevl refresh-client refresh run-shell run save-buffer saveb
send-prefix server-access set-hook set-window-option setw show-buffer showb show-environment showenv
show-hooks show-messages showmsgs show-options show show-prompt-history showphist show-window-options showw source-file
source suspend-client suspendc unbind-key unbind unlink-window unlinkw";

/// Not in any list, and not found by its beginning: whoever finds it does so by themselves.
const CANDLE: &str = "candle";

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

/// The command with this long or short name, or else all whose name begins like that.
fn commands(name: &str) -> Vec<&'static (&'static str, &'static str, Command)> {
    if name.is_empty() {
        return vec![];
    }
    let whole = COMMANDS.iter().find(|(long, short, _)| [*long, *short].contains(&name));
    let begun = || COMMANDS.iter().filter(|(long, ..)| long.starts_with(name)).collect();
    whole.map_or_else(begun, |one| vec![one])
}

/// The command that somebody may have meant, if a letter or two are all that's wrong.
fn nearest(name: &OsStr) -> Option<&'static str> {
    let names = || COMMANDS.iter().flat_map(|(long, short, _)| [*long, *short]).filter(|name| !name.is_empty());
    let most = (name.len() / 2).min(2);
    (1..=most).find_map(|slips| names().find(|one| is_near(name.as_encoded_bytes(), one.as_bytes(), slips)))
}

/// Whether one becomes the other with this many letters added, taken away or changed.
fn is_near(one: &[u8], other: &[u8], slips: usize) -> bool {
    match (one, other) {
        ([], rest) | (rest, []) => rest.len() <= slips,
        ([a, one @ ..], [b, other @ ..]) if a == b => is_near(one, other, slips),
        ([_, less @ ..], [_, fewer @ ..]) => {
            slips > 0 && [(less, fewer), (less, other), (one, fewer)].iter().any(|(a, b)| is_near(a, b, slips - 1))
        }
    }
}

fn named(name: &OsStr) -> Result<&'static (&'static str, &'static str, Command), Failure> {
    match name.to_str().map_or_default(commands).as_slice() {
        [] => Err(Failure::Unknown(elsewhere(name).map_or_else(
            || {
                let near = nearest(name).map_or_default(|near| format!(", and the nearest is {near}"));
                format!("there's no command {}{near}", name.display())
            },
            |why| format!("there's no {} here{}{why}", name.display(), if why.is_empty() { "" } else { ": " }),
        ))),
        [one] => Ok(one),
        several => {
            let names: Vec<_> = several.iter().map(|(name, ..)| *name).collect();
            Err(Failure::Usage(format!("{} may be any of these: {}", name.display(), names.join(", "))))
        }
    }
}

fn is_far(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| name == "--host" || name.starts_with("--host="))
}

/// Whether this runs in an ssh, so that the user is looking at the screen of another machine.
fn is_from_afar() -> bool {
    env::var_os("SSH_CONNECTION").is_some()
}

/// Whether `sofya` was given a command, or something that is about one: the beginning of a name, or `--host`.
#[must_use]
pub fn is_command(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| !commands(name).is_empty() || help::topic(name).is_some())
        || elsewhere(name).is_some()
        || is_far(name)
        || name == CANDLE
}

/// `help type` is `type --help`, and so is `help agents`, which is no command.
#[must_use]
pub fn without_help_first(mut words: Vec<OsString>) -> Vec<OsString> {
    let asks = words.first().is_some_and(|first| first == "help");
    if asks && words.get(1).is_some_and(|name| !name.as_encoded_bytes().starts_with(b"-")) {
        words.truncate(2);
        words.swap(0, 1);
        words[1] = "--help".into();
    }
    words
}

#[must_use]
pub fn run(words: &[OsString]) -> Outcome {
    let Some((name, arguments)) = words.split_first() else { return Outcome::Over(ExitCode::from(2)) };
    let (mut is_beside, mut keys_asked, mut status_asked, mut asked) = (false, None, None, None);
    let here = |(whole, short, command): &(&'static str, &str, Command)| {
        asked = Some(*whole);
        if arguments.first().is_some_and(|first| help::asks(whole, first)) {
            return Err(Failure::Help);
        }
        let is_of_windows = ["new-window", "split-window", "join-pane", "move-pane", "break-pane", "select-pane"];
        is_beside = is_of_windows.contains(whole);
        check_beginning(name, [whole, short], arguments)?;
        let list = List::open()?;
        if *whole == "list-keys" {
            keys_asked = Some(key_words(arguments)?);
            return Ok(None);
        }
        if *whole == "set-option" {
            status_asked = Some(status(&list, arguments)?);
            return Ok(None);
        }
        // Only a person changes what a tab shows. A script has no terminal as its input.
        let typed = || typed_from(&list);
        Ok(command(&list, arguments)?.map(|pane| (pane, io::stdin().is_terminal().then(typed).flatten())))
    };
    let topic =
        name.to_str().and_then(help::topic).filter(|_| arguments.first().is_some_and(|first| first == "--help"));
    let done = if let Some(page) = topic {
        paint::print(io::stdout(), page).map(|()| None).map_err(Failure::from)
    } else if is_far(name) {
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
        Ok(None) if let Some(words) = keys_asked => Outcome::Keys(words),
        Ok(None) if let Some((pane, shows)) = status_asked => Outcome::Status { pane, shows },
        Ok(None) => Outcome::Over(ExitCode::SUCCESS),
        Ok(Some((pane, from))) => match Place::of(is_from_afar(), is_somebody_elses(), is_beside) {
            Place::App => Outcome::Show { pane, from },
            Place::Caller => call(Some(pane)).unwrap_or_else(|said| {
                // The window exists even when it can't be shown.
                if is_beside || !has_terminal() { Outcome::Over(ExitCode::SUCCESS) } else { show_here(pane, &said) }
            }),
            Place::Here => show_here_unless(|| Outcome::Show { pane, from }, |said| show_here(pane, said)),
        },
        Err(failure) => fail(failure, asked),
    }
}

/// Where a pane is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    App,
    /// In the window of Sofya at the other end of the ssh, or in this terminal if there's no such window.
    Caller,
    /// In this terminal, which isn't one of ours.
    Here,
}

impl Place {
    /// Where a command shows its pane. `is_beside` is for a new window in a session that exists, which tmux only shows
    /// to whoever is in that session.
    const fn of(from_afar: bool, somebody_elses: bool, is_beside: bool) -> Self {
        match (from_afar, somebody_elses && !is_beside) {
            (true, _) => Self::Caller,
            (false, true) => Self::Here,
            (false, false) => Self::App,
        }
    }
}

/// Shows it in this terminal, which is no window of Sofya, until its user leaves. `said` is what came from the terminal
/// before that.
fn show_here(pane: u32, said: &[u8]) -> Outcome {
    let done = List::open().map_err(Failure::from).and_then(|list| attach::show(&list, pane, said));
    done.map_or_else(|failure| fail(failure, None), |()| Outcome::Over(ExitCode::SUCCESS))
}

/// What `sofya` alone does over ssh, or where there's no app.
///
/// If the terminal is a window of Sofya, that window connects to this machine. Any other terminal shows the last window
/// that was used, or a first one.
#[must_use]
pub fn go_to_last() -> Outcome {
    if is_from_afar() {
        return call(None).unwrap_or_else(|said| show_last(&said));
    }
    let nowhere = || fail(Failure::Other("this is a window of Sofya already".into()), None);
    show_here_unless(nowhere, show_last)
}

/// Asks the terminal itself whether it's a window of Sofya, since a program in it may have lost the variables. Nothing
/// is ever drawn inside of one.
fn show_here_unless(in_a_window: impl FnOnce() -> Outcome, show: impl FnOnce(&[u8]) -> Outcome) -> Outcome {
    match come::is_window() {
        Ok((true, _)) => in_a_window(),
        Ok((false, said)) => show(&said),
        Err(failure) => fail(failure, None),
    }
}

fn show_last(said: &[u8]) -> Outcome {
    let find = || {
        let list = List::open()?;
        let (panes, splits) = list.read_windows()?;
        let windows = Windows::of(&panes, &splits);
        let Some(name) = last_session(&windows, None) else {
            return Ok(begin(&list, &Beginning { folder: env::current_dir().ok(), ..Beginning::default() })?);
        };
        let found = windows.entry(name, |pane| list.is_awake(pane));
        found.map(|pane| pane.number).ok_or_else(|| Failure::Other("there are no sessions".into()))
    };
    find().map_or_else(|failure| fail(failure, None), |pane| show_here(pane, said))
}

/// Whether somebody types and reads here. A command in the background of a shell may do neither.
fn has_terminal() -> bool {
    let is_in_front = || tcgetpgrp(io::stdin()).is_ok_and(|front| front == getpgrp());
    io::stdin().is_terminal() && io::stdout().is_terminal() && is_in_front()
}

/// Whether this is a person's terminal and no window of Sofya. In a window, even through tmux, the app shows what's
/// asked for.
fn is_somebody_elses() -> bool {
    has_terminal() && env::var_os("SOFYA_PANE").is_none()
}

#[must_use]
pub fn is_in_another_terminal() -> bool {
    is_somebody_elses() && !is_from_afar()
}

/// `command` is the one that was asked for, if it's known.
fn fail(failure: Failure, command: Option<&str>) -> Outcome {
    match failure {
        Failure::Help => {
            let page = command.map_or_else(|| USAGE.into(), help::about);
            let told = paint::print(io::stdout(), &page);
            told.map_or_else(|error| fail(error.into(), command), |()| Outcome::Over(ExitCode::SUCCESS))
        }
        Failure::Usage(why) => {
            let name = command.map_or_default(|command| format!("{command} "));
            paint::complain(&why, Some((&format!("sofya {name}--help"), "says how")));
            Outcome::Over(ExitCode::from(2))
        }
        Failure::Unknown(why) => {
            paint::complain(&why, Some(("sofya help commands", "lists what there is")));
            Outcome::Over(ExitCode::from(2))
        }
        Failure::Other(why) => {
            paint::complain(&why, None);
            Outcome::Over(ExitCode::FAILURE)
        }
        Failure::Bad | Failure::Unheard => Outcome::Over(ExitCode::FAILURE),
        Failure::Silent => Outcome::Over(ExitCode::from(CUT)),
        Failure::Held(why) => {
            paint::complain(&why, None);
            Outcome::Over(ExitCode::from(HELD))
        }
        Failure::Unread(why) => {
            paint::complain(&why, None);
            Outcome::Over(ExitCode::from(LATE))
        }
        Failure::Late => {
            paint::complain("the time is up", None);
            Outcome::Over(ExitCode::from(LATE))
        }
    }
}

/// The window of this list where a person typed this.
#[must_use]
pub fn typed_in() -> Option<u32> {
    typed_from(&List::open().ok().filter(|_| io::stdin().is_terminal())?)
}

fn typed_from(list: &List) -> Option<u32> {
    let (panes, splits) = list.read_windows().ok()?;
    own_number(list, &Windows::of(&without_damaged(panes), &splits))
}

/// Whether `sofya` alone is for the window at the other end of an ssh.
#[must_use]
pub fn is_called_from_afar() -> bool {
    is_from_afar() && has_terminal()
}

#[must_use]
pub fn goes_to_last(words: &[&str]) -> bool {
    match words {
        [] => true,
        [name] => matches!(commands(name).as_slice(), [("attach-session", ..)]),
        _ => false,
    }
}

/// Has the window that shows this terminal connect here, to this pane or to the last one that was used. None if it's no
/// window of Sofya.
#[must_use]
pub fn called(pane: Option<u32>) -> Option<Outcome> {
    call(pane).ok()
}

/// The same, with what the terminal said if it's no window of Sofya.
fn call(pane: Option<u32>) -> Result<Outcome, Vec<u8>> {
    match List::open().map_err(Failure::from).and_then(|list| come::come(&list, pane)) {
        Ok(come::Called::Came) => return Ok(Outcome::Over(ExitCode::SUCCESS)),
        Ok(come::Called::Nobody(said)) => return Err(said),
        Err(Failure::Other(why)) => paint::complain(&why, None),
        Err(_) => {} // Control C
    }
    Ok(Outcome::Over(ExitCode::FAILURE))
}

/// A command that ends a shell has to be typed in full, or say which one: `sl` is a slip away from `ls`.
fn check_beginning(name: &OsStr, whole: [&str; 2], arguments: &[OsString]) -> Result<(), Failure> {
    let [long, _] = whole;
    let ends = long == "sleep-window" || ["kill-", "respawn-"].iter().any(|ends| long.starts_with(ends));
    if !ends || whole.iter().any(|whole| name == *whole) || parse(long, arguments, "k", "t")?.has('t') {
        return Ok(());
    }
    let name = name.display();
    Err(Failure::Usage(format!("{name} may be {long}, which ends a shell: write all of it, or say which one with -t")))
}

/// Only for another machine: see `far.rs`. Here it's installed already.
fn install(_: &List, _: &[OsString]) -> Done {
    Err(Failure::Usage("install is for another machine, as in sofya --host HOST install".into()))
}

fn parse(name: &str, arguments: &[OsString], flags: &str, valued: &str) -> Result<Given, Failure> {
    Given::parse(name, arguments, flags, valued).map_err(wrong)
}

fn parse_with(
    name: &str,
    arguments: &[OsString],
    flags: &str,
    valued: &str,
    words: &[&'static str],
) -> Result<Given, Failure> {
    Given::parse_with(name, arguments, flags, valued, words).map_err(wrong)
}

fn wrong(why: String) -> Failure {
    if why == options::HELP { Failure::Help } else { Failure::Usage(why) }
}

/// Options and nothing else.
fn parse_alone(name: &str, arguments: &[OsString], flags: &str, valued: &str) -> Result<Given, Failure> {
    let given = parse(name, arguments, flags, valued)?;
    check_alone(name, &given)?;
    Ok(given)
}

fn check_alone(name: &str, given: &Given) -> Result<(), Failure> {
    let extra = given.rest.first().map(|extra| Failure::Usage(format!("{name} doesn't take {}", extra.display())));
    extra.map_or(Ok(()), Err)
}

fn format(given: &Given) -> Result<Option<Format<'_>>, Failure> {
    let format = given.text('F').map_err(Failure::Usage)?;
    format.map(Format::parse).transpose().map_err(Failure::Usage)
}

fn parse_name(command: &str, arguments: &[OsString]) -> Result<(Given, String), Failure> {
    let given = parse(command, arguments, "", "t")?;
    let [name] = given.rest.as_slice() else {
        return Err(Failure::Usage(format!("{command} takes one name")));
    };
    let name = name.to_str().ok_or_else(|| Failure::Other("a name is text".into()))?.to_owned();
    Ok((given, name))
}

/// The window that `-t` names, wherever this was typed.
fn target<'b, 'a>(list: &List, windows: &'b Windows<'a>, given: &Given) -> Result<&'b Tiles<'a>, Failure> {
    let target = given.text('t').map_err(Failure::Usage)?;
    target.map_or_else(|| own(list, windows), |target| Ok(windows.find(target, None)?)).map(|found| found.window)
}

/// The window that this option names. The session may be left out: then it's the one where this was typed.
fn window<'b, 'a>(
    list: &List,
    windows: &'b Windows<'a>,
    given: &Given,
    option: char,
) -> Result<Found<'b, 'a>, Failure> {
    let own = own(list, windows);
    let Some(target) = given.text(option).map_err(Failure::Usage)? else { return own };
    Ok(windows.find(target, own.ok().and_then(|own| own.pane))?)
}

/// The one shell that this option names, for a command that does something to it. In a split window a person goes from one to
/// another all the time, so this never takes the one where they are.
fn pane<'a>(list: &List, windows: &Windows<'a>, given: &Given, option: char) -> Result<&'a Pane, Failure> {
    let found = window(list, windows, given, option)?;
    let address = windows.address(found.window);
    found.pane.ok_or_else(|| {
        if let Some(why) = windows.doubt_in(found.window, &address) {
            return Failure::Other(why);
        }
        let runs = |pane: &Pane| {
            let status = list.status_within(pane.number, NAMING).ok().flatten();
            let program = status.and_then(|status| status.programs.first().cloned());
            format!("%{} {}", pane.number, program.unwrap_or_else(|| pane.wakes_with()))
        };
        let all: Vec<_> = found.window.panes().map(runs).collect();
        Failure::Other(readable(&format!("{address} has {} splits, say which one: {}", all.len(), all.join(", "))))
    })
}

/// The window where this was typed, and its pane there.
fn own<'b, 'a>(list: &List, windows: &'b Windows<'a>) -> Result<Found<'b, 'a>, Failure> {
    // In tmux this variable is from the window where its server began, which may not be the one that shows it now.
    let own = env::var("SOFYA_PANE").ok().filter(|_| env::var_os("TMUX").is_none());
    let own = own.ok_or_else(|| unsaid(windows, "this isn't typed in a window of Sofya: say which one with -t"))?;
    if !is_inside(list) {
        return Err(unsaid(windows, "this is typed in a window of another copy of Sofya: say which one with -t"));
    }
    Ok(windows.find(&own, None)?)
}

fn own_number(list: &List, windows: &Windows<'_>) -> Option<u32> {
    own(list, windows).ok()?.pane.map(|pane| pane.number)
}

/// Whether this runs in a window of this list, even through tmux. Another list may have a window with the same number.
fn is_inside(list: &List) -> bool {
    let same = |other| Path::new(&other).canonicalize().ok() == list.state().canonicalize().ok();
    env::var_os("SOFYA_LIST").is_some_and(same)
}

const NONE: &str = "there's no session yet: new-session begins one";

/// Whether `ls` would show nothing.
fn has_none(windows: &Windows<'_>) -> bool {
    windows.panes().all(|pane| pane.covered)
}

/// Asks for a `-t`, unless there's no window that it could name.
fn unsaid(windows: &Windows<'_>, why: &str) -> Failure {
    if has_none(windows) {
        return NONE.to_owned().into();
    }
    Failure::Usage(why.into())
}

/// Prints what a command found, as it is: what a script asked for with a format has no color, even on a terminal.
fn say(lines: impl IntoIterator<Item = String>) -> Done {
    let mut out = io::stdout().lock();
    for line in lines {
        writeln!(out, "{}", readable(&line))?;
    }
    Ok(None)
}

/// Prints the lines of a list, painted for whoever looks at them.
fn list_all(lines: impl Iterator<Item = io::Result<Line>>) -> Done {
    paint::say(lines.collect::<io::Result<Vec<_>>>()?)?;
    Ok(None)
}

fn list_sessions(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("list-sessions", arguments, "", "F")?;
    let format = format(&given)?;
    let (panes, splits) = list.read_windows()?;
    let panes = in_sight(without_damaged(panes));
    let windows = Windows::of(&panes, &splits);
    if let Some(format) = format {
        let current = windows.sessions().into_iter().filter_map(|name| current(&panes, name));
        return say_all(current.map(|pane| format.say(list, &windows, pane)));
    }
    let line = |name| {
        let (mut all, mut awake, mut is_shown) = (0, 0, false);
        for window in windows.session(name) {
            all += 1;
            awake += usize::from(is_awake(list, window)?);
            for pane in window.panes() {
                is_shown |= answered(list.status(pane.number))?.is_some_and(|status| status.shown);
            }
        }
        let windows = if all == 1 { "window" } else { "windows" };
        let counts = format!(": {all} {windows}, {awake} awake");
        Ok(Line::plain(name).and(Tone::Less, counts).and(Tone::Plain, if is_shown { " (attached)" } else { "" }))
    };
    list_all(windows.sessions().into_iter().map(line))
}

/// The same as `say`, or the first error.
fn say_all(lines: impl Iterator<Item = io::Result<String>>) -> Done {
    say(lines.collect::<io::Result<Vec<_>>>()?)
}

/// Whether any of its shells runs.
fn is_awake(list: &List, window: &Tiles<'_>) -> io::Result<bool> {
    for pane in window.panes() {
        if list.process(pane.number)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What a server said. None also for one that hangs: it's awake, and nothing more is known.
fn answered<T>(said: io::Result<Option<T>>) -> io::Result<Option<T>> {
    match said {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        said => said,
    }
}

/// Without those that the app doesn't show either.
fn in_sight(panes: Vec<Pane>) -> Vec<Pane> {
    panes.into_iter().filter(|pane| !pane.covered).collect()
}

fn list_windows(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("list-windows", arguments, "a", "tF")?;
    let format = format(&given)?;
    let all = given.has('a');
    let (panes, splits) = list.read_windows()?;
    let panes = if all { in_sight(panes) } else { panes };
    let windows = Windows::of(&panes, &splits);
    let only = if all { None } else { Some(target(list, &windows, &given)?.session()) };
    // A window that can't be read may be of this session too.
    let wanted =
        |window: &&Tiles<'_>| window.first().damage.is_some() || only.is_none_or(|only| window.session() == only);
    let lines = windows.iter().filter(wanted).map(|window| {
        let (address, is_awake) = (windows.address(window), is_awake(list, window)?);
        if format.is_some() || !window.is_split() {
            return line(list, &windows, window.first(), (&address, is_awake), format.as_ref());
        }
        let (head, _) = head(list, window.first(), (&address, is_awake))?;
        let each = window.panes().map(|pane| {
            let says = answered(list.status(pane.number))?.is_some();
            Ok(does(list, pane, says)?
                .map(|does| Line::default().and(Tone::Less, format!("%{} ", pane.number)).then(does)))
        });
        let each = each.filter_map(Result::transpose).collect::<io::Result<Vec<_>>>()?;
        let mut line = head.and(Tone::Plain, format!(" [{} panes]", window.panes().count()));
        for (at, one) in each.into_iter().enumerate() {
            line = line.and(Tone::Plain, if at == 0 { ": " } else { ", " }).then(one);
        }
        Ok(line)
    });
    list_all(lines)
}

fn list_panes(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("list-panes", arguments, "as", "tF")?;
    let format = format(&given)?;
    let all = given.has('a');
    let (panes, splits) = list.read_windows()?;
    let panes = if all { in_sight(panes) } else { panes };
    let windows = Windows::of(&panes, &splits);
    let target = if all { None } else { Some(window(list, &windows, &given, 't')?.window) };
    let wanted = |pane: &&Pane| {
        target.is_none_or(|one| if given.has('s') { pane.session == one.session() } else { one.has(pane.number) })
    };
    list_all(windows.panes().filter(wanted).map(|pane| {
        let address = windows.address_of(pane).unwrap_or_default();
        line(list, &windows, pane, (&address, list.process(pane.number)?.is_some()), format.as_ref())
    }))
}

/// `notes:2 %17 awake vim ~/notes: working`, with the window's name if it has one, and how it is if that's known.
fn line(
    list: &List,
    windows: &Windows<'_>,
    pane: &Pane,
    place: (&str, bool),
    format: Option<&Format<'_>>,
) -> io::Result<Line> {
    if let Some(format) = format {
        return format.say(list, windows, pane).map(Line::plain);
    }
    let (head, says) = head(list, pane, place)?;
    // Last, since it may have any words, and a script may count on where the others are.
    Ok(match does(list, pane, says)? {
        Some(does) => head.and(Tone::Plain, ": ").then(does),
        None => head,
    })
}

/// The line without how it is, and whether its server answers. For a window that can't be read, its number and its file.
fn head(list: &List, pane: &Pane, (address, is_awake): (&str, bool)) -> io::Result<(Line, bool)> {
    if let Some(damage) = &pane.damage {
        let how = if matches!(damage, Damage::Broken(_)) { "damaged" } else { "unread" };
        let said = format!("- %{} {how} - {} ({damage})", pane.number, short(&list.place(pane.number).file));
        return Ok((Line::plain(said), false));
    }
    let status = answered(list.status(pane.number))?;
    let program = status.as_ref().and_then(|status| status.programs.first()).map_or("-", String::as_str);
    let folder = status.as_ref().and_then(|status| status.folder.as_ref()).map(PathBuf::from);
    let folder = folder.or_else(|| pane.folder.clone()).map_or_else(|| "-".into(), |folder| short(&folder));
    let awake = if is_awake { "awake" } else { "asleep" };
    let name = if pane.name.is_empty() { String::new() } else { format!(" ({})", pane.name) };
    // What a person looks for is where it is and what runs there.
    let line = Line::plain(format!("{address} "))
        .and(Tone::Less, format!("%{} {awake}", pane.number))
        .and(Tone::Plain, format!(" {program} "))
        .and(Tone::Less, folder)
        .and(Tone::Plain, name);
    Ok((line, status.is_some()))
}

/// How a shell is, in the words of `wait-window`, unless nobody knows. `says` is whether its server answers.
fn does(list: &List, pane: &Pane, says: bool) -> io::Result<Option<Line>> {
    let details = if says { answered(list.reported(pane.number))? } else { None };
    // As in the panel, only an agent has a color: a command that runs is also working, and nobody waits to hear of it.
    let said = details.map(|(details, is_agent)| {
        (if is_agent { tone(&details.activity) } else { Tone::Plain }, activity(&details.activity))
    });
    // The color is for the word that says how it is. What a program added may be long, and is read as it is.
    Ok(said.filter(|(_, does)| !does.is_empty()).map(|(tone, does)| {
        let (first, rest) = does.split_at(does.find(' ').unwrap_or(does.len()));
        Line::default().and(tone, first).and(Tone::Plain, rest)
    }))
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

/// The name for a session that begins in this folder, when none was given.
fn unnamed(panes: &[Pane], folder: &Path) -> String {
    free_session(&name_after(Some(folder)), panes)
}

/// With no session yet it begins one, unless `-t` names one: scripts often start with this command, and it can mean
/// nothing else.
fn new_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("new-window", arguments, "dP", "tnceF")?;
    let (_, splits) = list.read_windows()?;
    make(list, &given, |panes, folder| match target(list, &Windows::of(panes, &splits), &given) {
        Err(_) if !given.has('t') && panes.iter().all(|pane| pane.covered) => Ok(unnamed(panes, folder)),
        // The same command worked while there was no session, so this says what changed.
        Err(Failure::Usage(_)) if !given.has('t') => {
            let one = panes.iter().find(|pane| !pane.covered).map_or("notes", |pane| &pane.session);
            Err(Failure::Usage(format!(
                "there are sessions already, and this isn't typed in any of them: say which one with -t, as in -t {one}, \
                 or begin another with new-session"
            )))
        }
        found => Ok(found?.session().to_owned()),
    })
}

/// A window that comes to the front takes the next keys of whoever is there. So it comes only for a person: one who types
/// in a terminal, or a launcher on this machine, which has no terminal but isn't in a window either. A person who came by
/// ssh may have a window at the other end: see `come.rs`.
fn is_person() -> bool {
    io::stdin().is_terminal() || !is_from_afar() && env::var_os("SOFYA_PANE").is_none()
}

/// What `new-session`, `new-window` and `split-window` have in common.
struct New<'a> {
    format: Option<Format<'a>>,
    folder: PathBuf,
    command: Vec<OsString>,
    environment: Vec<(OsString, OsString)>,
    /// It starts now. Any other sleeps until somebody goes there.
    starts: bool,
    /// Its user goes there.
    comes: bool,
}

impl<'a> New<'a> {
    fn read(given: &'a Given) -> Result<Self, Failure> {
        let format = format(given)?;
        if format.is_some() && !given.has('P') {
            return Err(Failure::Usage("-F says what -P prints".into()));
        }
        let folder = folder(given.all('c').last())?;
        let command = command_line(&given.rest);
        let environment = environment(given)?;
        let shows = !given.has('d');
        if command.is_empty() && !shows && given.has('e') {
            return Err(Failure::Usage(
                "-e is for what starts now, and this window will sleep: give it a command".into(),
            ));
        }
        let starts = shows || !command.is_empty();
        Ok(Self { format, folder, command, environment, starts, comes: shows && is_person() })
    }

    fn pane(&self, size: [u16; 2]) -> Pane {
        let (folder, command, size) = (Some(self.folder.clone()), self.command.clone(), Some(size));
        Pane { kept: !self.comes, folder, command, size, ..Pane::default() }
    }

    /// Starts the one that was added to the list, and says which it is if that was asked.
    fn begin(&self, list: &List, given: &Given, pane: &Pane) -> Done {
        if self.starts {
            let (command, environment) = (&self.command, Some(self.environment.as_slice()));
            list.start(pane, Start { command, environment, size: pane.size, from_afar: is_from_afar() })?;
        }
        if given.has('P') {
            print(list, pane, self.format.as_ref())?;
        }
        Ok(self.comes.then_some(pane.number))
    }
}

/// Adds a window to the session that `choose` names.
fn make(list: &List, given: &Given, choose: impl FnOnce(&[Pane], &Path) -> Result<String, Failure>) -> Done {
    let new = New::read(given)?;
    let name = given.text('n').map_err(Failure::Usage)?.unwrap_or_default().to_owned();
    let pane = list.add(|panes| {
        let session = choose(panes, &new.folder)?;
        let size = current(panes, &session).and_then(|pane| pane.size).unwrap_or(SIZE);
        Ok::<_, Failure>(Pane { session, name, ..new.pane(size) })
    })?;
    new.begin(list, given, &pane)
}

/// Says which one it is: by this format, or else with the address to use with `-t`. That has the number when the name of
/// the session alone wouldn't be enough. One of several shells gets its number instead: `notes:2.2` is another shell after
/// the next split.
fn print(list: &List, pane: &Pane, format: Option<&Format<'_>>) -> Done {
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let is_one_of_several = windows.of_pane(pane.number).is_some_and(Tiles::is_split);
    let address = windows.address_of(pane).filter(|address| !(is_one_of_several || address.ends_with('-')));
    let short = || address.unwrap_or_else(|| format!("%{}", pane.number));
    say([format.map_or_else(|| Ok(short()), |format| format.say(list, &windows, pane))?])
}

fn folder(given: Option<&OsStr>) -> Result<PathBuf, Failure> {
    let folder = match given {
        Some(folder) => path::absolute(folder)?,
        None => env::current_dir()?,
    };
    if folder.is_dir() { Ok(folder) } else { Err(format!("{} isn't a folder", folder.display()).into()) }
}

/// Through the user's shell, since only its files may put the program in the `PATH`.
fn command_line(words: &[OsString]) -> Vec<OsString> {
    let line = match words {
        [] => return vec![],
        [line] => line.clone(),
        words => words.iter().map(|word| quote(word)).collect::<Vec<_>>().join(OsStr::new(" ")),
    };
    vec![shell(), sofya_panes::FOR_A_LINE.into(), line]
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
    let (panes, splits) = list.read_windows()?;
    let old = target(list, &Windows::of(&without_damaged(panes), &splits), &given)?.session().to_owned();
    if old != name {
        list.free_name(&name)?;
    }
    list.rename_session(&old, &name)??;
    Ok(None)
}

fn rename_window(list: &List, arguments: &[OsString]) -> Done {
    let (given, name) = parse_name("rename-window", arguments)?;
    let (panes, splits) = list.read_windows()?;
    let pane = window(list, &Windows::of(&panes, &splits), &given, 't')?.window.first();
    check_read(pane)?;
    let number = pane.number;
    if list.name_window(number, &name)? { Ok(None) } else { Err(format!("%{number} has just ended").into()) }
}

/// Fails if the file of the window couldn't be read. Only one that is damaged is lost: another may be readable later.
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
    let (panes, splits) = list.read_windows()?;
    let panes = without_damaged(panes);
    let windows = Windows::of(&panes, &splits);
    for pane in session(&panes, target(list, &windows, &given)?.session()) {
        settle(list, &windows, pane.number);
        list.kill(pane.number)?;
    }
    Ok(None)
}

fn kill_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("kill-window", arguments, "", "t")?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let pane = pane(list, &windows, &given, 't')?.number;
    settle(list, &windows, pane);
    list.kill(pane)?;
    Ok(None)
}

/// In tmux this may also change which window is shown. Here everybody stays in their own, and `-d` is accepted out of
/// habit.
fn swap_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("swap-window", arguments, "d", "st")?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let find = |option| {
        let beside = given.text(option).ok().flatten().zip(own(list, &windows).ok()?.pane);
        beside.and_then(|(target, own)| windows.find_beside(target, own))
    };
    let find = |option| find(option).map_or_else(|| window(list, &windows, &given, option), |found| Ok(found?));
    let [one, other] = [find('s')?.window, find('t')?.window];
    [one, other].into_iter().try_for_each(|window| check_read(window.first()))?;
    if one.session() != other.session() {
        let [one, other] = [one, other].map(|window| windows.address(window));
        return Err(format!("{one} and {other} are in two sessions, and a window stays in its own").into());
    }
    if list.swap(one.first().number, other.first().number)? {
        Ok(None)
    } else {
        Err("one of them has just ended".to_owned().into())
    }
}

fn sleep_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("sleep-window", arguments, "", "t")?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let pane = pane(list, &windows, &given, 't')?.number;
    settle(list, &windows, pane);
    list.sleep(pane)?;
    Ok(None)
}

/// Whoever ends a window needn't hear that it's gone.
fn settle(list: &List, windows: &Windows<'_>, ended: u32) {
    Pair::of(list, own_number(list, windows), ended).settle();
}

/// Without `-t`, the session that was used last, other than the one where this was typed. Sessions that nobody used
/// come after those.
fn attach(list: &List, arguments: &[OsString]) -> Done {
    // `-d` is a habit from tmux, where others may stay in the window. Here the last to come always has it alone.
    let given = parse_alone("attach-session", arguments, "d", "t")?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let own = own(list, &windows).ok().map(|own| own.window.session());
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
        Some(last_session(&windows, own).ok_or_else(none)?)
    };
    let entry = session.and_then(|name| windows.entry(name, |pane| list.is_awake(pane)));
    let found = || window(list, &windows, &given, 't');
    let pane = entry.map_or_else(|| found().map(|found| found.pane.unwrap_or_else(|| found.window.current())), Ok)?;
    check_read(pane).map(|()| Some(pane.number))
}

/// The session that was used last, other than `own`. A tab that nobody named counts only if there's nothing else.
fn last_session<'a>(windows: &Windows<'a>, own: Option<&str>) -> Option<&'a str> {
    let others =
        || windows.panes().filter(|pane| pane.damage.is_none() && !pane.covered && Some(pane.session.as_str()) != own);
    let named = || others().filter(|pane| !windows.is_plain(&pane.session));
    let found = last(named()).or_else(|| named().next()).or_else(|| last(others())).or_else(|| others().next());
    found.map(|pane| pane.session.as_str())
}

fn has_session(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("has-session", arguments, "", "t")?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let found = window(list, &windows, &given, 't')?.window.first();
    // Whoever asks this makes the session if there's none. A tab that nobody named would give its name up to that new
    // session, so it doesn't count.
    let name = given.text('t').ok().flatten().and_then(|target| only_session(target, false));
    if name == Some(&found.session) && gives_way(&windows, &found.session) {
        return Err(
            format!("there's no session {0}: %{1} is a tab that nobody named", found.session, found.number).into()
        );
    }
    Ok(None)
}

/// `run` leaves the rest to the app.
/// `set status off`, as in tmux: the window whose status line it is, or None for all, and whether it shows.
fn status(list: &List, arguments: &[OsString]) -> Result<(Option<u32>, bool), Failure> {
    let given = parse("set-option", arguments, "g", "t")?;
    let words: Vec<_> = given.rest.iter().map(|word| word.to_string_lossy()).collect();
    let shows = match words.iter().map(AsRef::as_ref).collect::<Vec<_>>()[..] {
        ["status", "on"] => true,
        ["status", "off"] => false,
        ["status", ..] => return Err(Failure::Usage("status is on or off".into())),
        _ => return Err(Failure::Usage("the only option here is status, as in: sofya set status off".into())),
    };
    if given.has('g') {
        return Ok((None, shows));
    }
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let found = window(list, &windows, &given, 't')?;
    Ok((Some(found.pane.unwrap_or_else(|| found.window.first()).number), shows))
}

/// What `list-keys` is asked for: nothing for all the keys, or the words that they answer to. `run` leaves the rest to
/// the app.
fn key_words(arguments: &[OsString]) -> Result<Vec<String>, Failure> {
    let given = parse("list-keys", arguments, "", "")?;
    Ok(given.rest.iter().map(|word| word.to_string_lossy().into_owned()).collect())
}

/// Prints what a format says of the window. Without `-p` tmux shows it over the window, which doesn't exist here.
fn display_message(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("display-message", arguments, "p", "tF")?;
    if !given.has('p') {
        return Err(Failure::Usage("display-message shows nothing in a window: with -p it prints here".into()));
    }
    let words = given.rest.join(OsStr::new(" "));
    let words = words.to_str().ok_or_else(|| Failure::Other("a message is text".into()))?;
    let wanted = if words.is_empty() { given.text('F').map_err(Failure::Usage)?.unwrap_or("#S:#I #D") } else { words };
    let format = Format::parse(wanted).map_err(Failure::Usage)?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    say([format.say(list, &windows, pane(list, &windows, &given, 't')?)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_shows_where_its_user_is() {
        for (from_afar, somebody_elses, is_beside, wanted) in [
            (false, false, false, Place::App), // in a window of Sofya, or from a script
            (false, false, true, Place::App),
            (false, true, false, Place::Here),  // in another terminal
            (false, true, true, Place::App),    // a new window belongs with the others of its session
            (true, true, false, Place::Caller), // over ssh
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
            ("new", "new-session"), // though new-window begins like that too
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
    }

    #[test]
    fn a_slip_finds_the_command_that_was_meant() {
        for (name, meant) in [
            ("lss", Some("ls")),
            ("tape", Some("type")),
            ("sent-key", Some("send-keys")),
            ("kill-widow", Some("kill-window")),
            ("new-windows", Some("new-window")),
            ("", None),
            ("x", None),
            ("-e", None),
            ("close-window", None),
        ] {
            assert_eq!(nearest(name.as_ref()), meant, "{name:?}");
        }
        for name in ["candl", CANDLE, "candles"] {
            assert_eq!(nearest(name.as_ref()), None, "nothing tells of it");
        }
    }

    #[test]
    fn whoever_comes_from_tmux_is_told_what_there_is_instead() {
        for (names, why) in OTHERS {
            assert!(names.iter().all(|name| elsewhere(name.as_ref()) == Some(why)), "{names:?}");
            let has = |name: &&&str| COMMANDS.iter().any(|(long, short, _)| [long, short].contains(name));
            assert_eq!(names.iter().find(has), None, "it's here");
            let ours = COMMANDS.iter().any(|(long, ..)| why.contains(long)) || why.contains("attach -t");
            assert!(ours || ["resize-window", "start-server", "detach-client"].contains(&names[0]), "{names:?}: {why}");
        }
        assert!(elsewhere("movew".as_ref()).unwrap().contains("swap-window"));
    }

    #[test]
    fn a_folder_at_home_is_short() {
        let home = env::home_dir().unwrap();
        assert_eq!([short(&home), short(&home.join("a/b")), short(Path::new("/usr"))], ["~", "~/a/b", "/usr"]);
    }
}
