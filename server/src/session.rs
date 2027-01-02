//! One shell, its terminal and the windows that show it, all in one thread that sleeps in `poll`.

mod commands;
mod offer;
mod taken;

use std::{
    borrow::Cow,
    env,
    error::Error,
    ffi::{OsStr, OsString},
    fs::File,
    hint,
    io::{self, ErrorKind, Read},
    iter, mem,
    os::{
        fd::AsFd,
        unix::{
            net::{UnixListener, UnixStream},
            process::ExitStatusExt,
        },
    },
    path::{Path, PathBuf},
    sync::{
        Once,
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use libghostty_vt::{
    Terminal,
    color::{PaletteIndex, Rgb as VtRgb},
    effect::{
        ClipboardMime, ClipboardWrite, ConformanceLevel, DesktopNotification, DeviceAttributeFeature, DeviceAttributes,
        DeviceType, OnBell, OnClipboardWrite, OnColorScheme, OnDesktopNotification, OnDeviceAttributes,
        OnProgramStatus, OnProgressReport, OnPtyWrite, OnReset, OnSemanticPrompt, OnSize, OnTitleChanged,
        OnUnknownSequence, OnXtversion, PrimaryDeviceAttributes, ProgramStatus, ProgramStatusKind, ProgramStatusState,
        ProgressReport, ProgressState, PromptKind, Replied, SecondaryDeviceAttributes, SemanticPrompt,
        SemanticPromptKind, TertiaryDeviceAttributes, UnknownSequence,
    },
    focus,
    grid_ref::TrackedGridRef,
    key::{Encoder, KittyKeyFlags},
    kitty::graphics::{Image, ImageFormat},
    mode::Mode,
    paste,
    report::{ColorScheme, SizeReportSize},
    screen::Screen,
    terminal::ScrollViewport,
};
use pty_process::blocking::{Command, Pts, Pty};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    io::Errno,
    process::{Pid, test_kill_process_group},
    termios::{tcgetpgrp, ttyname},
};
use sofya_panes::{
    agents::{Says, Titled},
    chance, files, own_program, shell,
};
use sofya_wire::{
    Colors, IMAGES, Key, Matches, Notice, Progress, Reply, Request, Rgb, Scroll, Scrolled, Size, State, Status,
};

use crate::{
    Outcome,
    ahead::Ahead,
    client::{Client, Errand, Reader},
    conversation::Talk,
    direct::Direct,
    draft::Draft,
    erases::Erases,
    fit::Fit,
    hands::Hands,
    image_files::ImageFiles,
    kept::Kept,
    keys::{chooses, encode, gives, lets_go, stops, takes_command, types},
    linger::{LINGER, Linger},
    marks,
    mouse::{self, Mouse},
    outgoing::{Given, Outgoing},
    paths::Looker,
    resume,
    screen::{GridChanges, GridReader},
    search::Search,
    stretch::stretch,
    turn::{Mark, Record, Report, Runs, Turn},
    watched::Watched,
    words::{self, Printed},
};

use taken::Taken;

/// The shortest time between two frames. Nobody would see more of them.
const FRAME: Duration = Duration::from_millis(8);
/// A program that asks for no drawing yet and then dies must not freeze the window.
const LONGEST_HOLD: Duration = Duration::from_secs(1);
/// A program that dies leaves its progress behind, and one that lives reports it again.
const LONGEST_PROGRESS: Duration = Duration::from_secs(15);
/// What a program may ask to be told of from then on: the theme, the size and the focus.
const REPORTS: [Mode; 3] = [Mode::COLOR_SCHEME_REPORT, Mode::IN_BAND_RESIZE, Mode::FOCUS_EVENT];
const CELL: [u16; 2] = [8, 16];
/// Every machine has a description of this one.
const TERM: &str = "xterm-256color";
pub const SCROLLBACK_LINES: usize = 30_000;
/// How long nothing was printed before rows go ahead of time. An agent that works draws some ten times a second.
const QUIET: Duration = Duration::from_millis(30);
/// The exit code of a shell that found no such command.
const NOT_FOUND: i32 = 127;
/// Undoes what a program that died may have left: a frame that never ends, a part of the screen that scrolls alone,
/// colors, a hidden cursor, `REPORTS`, and its own modes for the mouse and the keys. The cursor goes to the first cell:
/// see `tidy`.
const TIDY: &str =
    "\x1b[?2026l\x1b[r\x1b[0m\x1b[?7;25h\x1b[?1;6;1000;1002;1003;1004;2004;2031;2048l\x1b>\x1b[=0u\x1b[>4;0m";
/// A program that printed nothing for this long isn't in the middle of something.
const STILL: Duration = Duration::from_millis(5);
/// Variables of a terminal, a tmux or an editor that Sofya may have been started from. They aren't true in here: tmux
/// would refuse to start, as it does inside another tmux. A name that ends in `_` stands for all that begin so.
const OTHERS: [&str; 26] = [
    "ALACRITTY_",
    "COLORFGBG",
    "GHOSTTY_",
    "GNOME_TERMINAL_",
    "INSIDE_EMACS",
    "ITERM_",
    "KITTY_",
    "KONSOLE_",
    "LC_TERMINAL",
    "LC_TERMINAL_VERSION",
    "MallocLargeCache", // the window that started the server set it for the server alone
    "OMXTERM_",
    files::NAME,
    resume::TOKEN,
    "STY",
    "TERMCAP",
    "TERMINFO",
    "TERM_",
    "TMUX",
    "TMUX_PANE",
    "VSCODE_",
    "VTE_VERSION",
    "WEZTERM_",
    "WINDOWID",
    "ZELLIJ",
    "ZELLIJ_",
];

/// Between the end of a shell and that of its pane. When a Mac is turned off, the shell and the server end some
/// milliseconds apart, or more if it's busy. A tab stays for this long only if its shell ended without a key.
const GRACE: Duration = Duration::from_secs(3);
/// A key pressed this shortly before the shell ended may have ended it.
const JUST_NOW: Duration = Duration::from_secs(2);
/// Between two tries at something that the system had no room for.
const PAUSE: Duration = Duration::from_millis(100);
/// How long a server that has begun nothing waits for a window. Whoever starts one stays connected until its window
/// comes, and then this doesn't pass.
const LONGEST_WAIT: Duration = Duration::from_secs(5);

/// Runs until the shell ends or the command goes well, and the pane leaves the list. An error means that it was ended
/// from outside, or never began: then the pane stays in the list, asleep. It also does, without an error, if no window
/// comes. With a size it starts without waiting for one.
pub fn run(listener: &UnixListener, command: &[OsString], size: Option<[u16; 2]>, kept: &mut Kept) -> Outcome<()> {
    let mut clients = vec![];
    let comes = size.is_none();
    let (size, colors) = match size {
        Some([cols, rows]) => (Size { cols, rows, cell: CELL }, None),
        None => match first_window(listener, &mut clients)? {
            Some((size, colors)) => (size, Some(colors)),
            None => return Ok(()),
        },
    };
    let (pty, mut pts) = open_pty(size)?;
    let runs = match command {
        [] => marks::runs(&shell()),
        _ => Runs::Command,
    };
    let mut session = Session::new(pty, size, colors.as_ref(), clients, kept, runs)?;
    // With a size it was opened by a command, and not by somebody who goes there.
    session.talk = Talk::new(session.kept.list.conversation(session.kept.pane), comes && command.is_empty());
    while let Some(trouble) = session.play(listener, command, pts)? {
        match session.ask(listener, &trouble)? {
            Some(next) => pts = next,
            None => break,
        }
    }
    session.say_goodbye(command.is_empty());
    session.kept.finish(); // or its writer could have the lock that the pane needs to leave the list
    // A shell that ends with nobody at it may be the first to go as the machine shuts down, and closing its tab would
    // lose it. So this pane stays in sight until it leaves the list. The windows aren't told before that, or they would
    // find this server still here, connect again, and be sent away without end.
    let mut clients = vec![];
    if command.is_empty() && !session.is_ended_by_a_key() {
        clients = mem::take(&mut session.clients);
    } else if let Err(error) = session.kept.list.retire(session.kept.pane) {
        // Before the clients go: they read the list as soon as they hear that it's over.
        eprintln!("the window seems asleep until it goes: {error}");
    }
    drop(session);
    wait_for_the_end(listener);
    let removed = kept.list.remove(kept.pane);
    drop(clients); // they read the list too
    Ok(removed?)
}

/// Accepts connections and says nothing more. A caller learns from that that the pane is ending, and that a command
/// that was over at once did run.
fn wait_for_the_end(listener: &UnixListener) {
    let end = Instant::now() + GRACE;
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        if sleep(&mut [PollFd::new(listener, PollFlags::IN)], Some(left)).is_err() {
            return;
        }
        if !welcome(listener, &mut vec![]) {
            thread::sleep(PAUSE.min(left));
        }
    }
}

/// Waits for a window before anything starts, so that the program has the right size from the first moment. None when
/// no window came, as when a link was cut too soon: the pane would seem awake with no shell.
fn first_window(listener: &UnixListener, clients: &mut Vec<Client>) -> Outcome<Option<(Size, Colors)>> {
    let began = Instant::now(); // not since the last one left, or clients that only look would keep this here
    loop {
        let comes = clients.iter().any(Client::may_attach);
        // One that came late would find nobody if its first word, that it watches, ended the wait.
        let since = clients.iter().filter_map(Client::only_watches_since).fold(began, Instant::max);
        let left = (!comes).then(|| LONGEST_WAIT.saturating_sub(since.elapsed()));
        if left.is_some_and(|left| left.is_zero()) {
            return Ok(None);
        }
        let mut waiting = vec![PollFd::new(listener, PollFlags::IN)];
        waiting.extend(clients.iter().map(|client| PollFd::new(&client.stream, client.waiting_for())));
        sleep(&mut waiting, left)?;
        drop(waiting);
        if !welcome(listener, clients) {
            thread::sleep(PAUSE);
        }
        let mut found = None;
        for mut client in mem::take(clients) {
            // Only the first request. The session takes the others.
            match client.listen().and_then(|()| client.request()) {
                Ok(Some(Request::Attach { size, colors })) if found.is_none() => {
                    client.attached = Some(Instant::now());
                    clients.insert(0, client);
                    // A terminal needs at least one cell. The right size may still come.
                    let size = Size { cols: size.cols.max(1), rows: size.rows.max(1), ..size };
                    found = Some((size, *colors));
                }
                Ok(request) => {
                    if client.watches {
                        client.inform(&Status::default(), None);
                    }
                    if let Some(request) = request {
                        client.put_back(request);
                    }
                    clients.push(client);
                }
                Err(_) => {}
            }
        }
        if found.is_some() {
            return Ok(found);
        }
    }
}

/// Lets in everybody at the door. False when the system has no file or memory for the next one: `poll` would wake this
/// for them again and again.
fn welcome(listener: &UnixListener, clients: &mut Vec<Client>) -> bool {
    loop {
        match sofya_kernel::room().and_then(|()| listener.accept()) {
            Ok((stream, _)) => clients.extend(Client::new(stream)),
            Err(error) => return error.kind() == ErrorKind::WouldBlock,
        }
    }
}

fn sleep(waiting: &mut [PollFd<'_>], timeout: Option<Duration>) -> io::Result<()> {
    let timeout = timeout.map(|timeout| Timespec::try_from(timeout).unwrap_or_default());
    match poll(waiting, timeout.as_ref()) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        // The kernel has no memory for it now. A shell is worth another try.
        Err(Errno::AGAIN | Errno::NOMEM) => {
            thread::sleep(PAUSE);
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn program(command: &[OsString], kept: &Kept, token: Option<&str>) -> Command {
    let mut program = match command {
        [] => marks::start(&shell(), &kept.list),
        [name, arguments @ ..] => Command::new(name).args(arguments),
    };
    program = program.env("SHELL", shell()); // for programs that read it, if nothing set it
    // An app that was opened from the desktop starts in /.
    if env::current_dir().is_ok_and(|dir| dir.parent().is_none())
        && let Some(home) = env::home_dir()
    {
        program = program.current_dir(home);
    }
    // Such an app has no locale either, and programs without one take letters for bytes. Every Mac has this one, and so
    // do most machines that ssh passes it on to.
    if cfg!(target_os = "macos") && env::var_os("LANG").is_none_or(|lang| lang.is_empty()) {
        program = program.env("LANG", "en_US.UTF-8");
    }
    // So that `sofya` works when it's typed there. At the end, so that any other program of that name comes first.
    let own = own_program().ok().and_then(|own| Some(own.parent()?.to_owned()));
    if let Some(path) = env::var_os("PATH").zip(own).and_then(|(path, own)| with_folder(&path, &own)) {
        program = program.env("PATH", path);
    }
    for (name, _) in env::vars_os().filter(|(name, _)| is_of_another(name)) {
        program = program.env_remove(name);
    }
    if let Some(token) = token {
        program = program.env(resume::TOKEN, token);
    }
    program
        .env("TERM", TERM)
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "sofya")
        .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"))
        // For a `sofya` typed there, which may be another build with another list.
        .env("SOFYA_PANE", format!("%{}", kept.pane))
        .env("SOFYA_LIST", kept.list.state())
}

fn with_folder(path: &OsStr, folder: &Path) -> Option<OsString> {
    let mut folders: Vec<_> = env::split_paths(path).collect();
    if folders.iter().any(|one| one == folder) {
        return None;
    }
    folders.push(folder.into());
    env::join_paths(folders).ok()
}

fn is_of_another(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    OTHERS
        .iter()
        .any(|other| if other.ends_with('_') { name.starts_with(other.as_bytes()) } else { name == other.as_bytes() })
}

fn open_pty(size: Size) -> Outcome<(Pty, Pts)> {
    let (pty, pts) = sofya_kernel::open_pty()?;
    fcntl_setfl(&pty, fcntl_getfl(&pty)? | OFlags::NONBLOCK)?;
    pty.resize(pty_size(size))?;
    Ok((pty, pts))
}

fn tty_name(pts: &Pts) -> String {
    ttyname(pts, vec![]).map_or_default(|name| name.to_string_lossy().into_owned())
}

fn pty_size(size: Size) -> pty_process::Size {
    let [width, height] = size.cell;
    pty_process::Size::new_with_pixel(
        size.rows,
        size.cols,
        size.cols.saturating_mul(width),
        size.rows.saturating_mul(height),
    )
}

/// A thread that will wait for something: see `Session::watch`.
struct Waiter<T> {
    /// Closes when that wait is over. The PTY may stay open, since programs that a shell left behind still have it.
    over: UnixStream,
    waits: Sender<Box<dyn FnOnce() -> T + Send>>,
    thread: JoinHandle<Option<T>>,
}

impl<T: Send + 'static> Waiter<T> {
    fn new() -> io::Result<Self> {
        let (over, end) = UnixStream::pair()?;
        let (waits, waited) = mpsc::channel::<Box<dyn FnOnce() -> T + Send>>();
        let thread = thread::Builder::new().spawn(move || {
            let result = waited.recv().ok().map(|wait| wait());
            drop(end);
            result
        })?;
        Ok(Self { over, waits, thread })
    }
}

/// What it takes to ask the user something: a terminal, both ends of it, what they type there, and a thread to wait for
/// that.
fn terminal_to_ask_in<T: Send + 'static>(size: Size) -> Outcome<(Pty, Pts, File, Waiter<T>)> {
    let (pty, pts) = open_pty(size)?;
    let typed = File::from(pts.as_fd().try_clone_to_owned()?);
    Ok((pty, pts, typed, Waiter::new()?))
}

struct Ready {
    shell: bool,
    over: bool,
    door: bool,
    clients: Vec<bool>,
}

/// What the terminal wants done, collected until it is, and what it asks about its window.
struct Effects {
    size: Size,
    scheme: ColorScheme,
    /// For the program: pastes, and answers to what it asks the terminal, such as where the cursor is.
    say: Vec<u8>,
    /// What a program wrote to the clipboard. One that wants to read it gets no answer.
    copy: Option<String>,
    /// A bell since a window was last told, however many came.
    rang: bool,
    /// The last notification since then.
    notice: Option<Notice>,
    progress: Option<(Progress, Instant)>,
    /// The last title that was set outside of the alternate screen.
    title: Vec<u8>,
    told: Vec<Told>,
}

enum Told {
    Mark(Mark),
    Report(Report, String),
    /// Drops a report by its id, with its parts.
    Clear(String),
    /// This shell expands a `!` typed at the prompt.
    Expands,
    /// This shell can't mark its commands.
    Silent,
    /// A program asked for the name of this terminal, as many do when they begin.
    Begins,
    /// A `sofya` at the end of an ssh asks for the window, with this word: see `Reply::Asks`.
    Asks(String),
    /// How to come back to a program, as it reported that: see `resume`.
    WayBack(Vec<u8>),
    /// What a new title says, if it's one that an agent sets that says how it is only there.
    Title(Option<(&'static Titled, Says)>),
}

impl OnBell for Effects {
    fn on_bell(&mut self, _: &Terminal<'_>) {
        self.rang = true;
    }
}

impl OnDesktopNotification for Effects {
    fn on_desktop_notification<'t>(&mut self, _: &'t Terminal<'_>, notice: DesktopNotification<'t>) {
        let [title, body] = [notice.title(), notice.body()].map(|text| String::from_utf8_lossy(text).into_owned());
        self.notice = Some(Notice { title, body });
    }
}

impl OnProgressReport for Effects {
    fn on_progress_report<'t>(&mut self, _: &'t Terminal<'_>, report: ProgressReport<'t>) {
        let state = match report.state() {
            Ok(ProgressState::Set | ProgressState::Indeterminate) => State::Going,
            Ok(ProgressState::Error) => State::Failed,
            Ok(ProgressState::Pause) => State::Paused,
            _ => return self.progress = None,
        };
        self.progress = Some((Progress { state, percent: report.progress() }, Instant::now()));
    }
}

impl OnSemanticPrompt for Effects {
    fn on_semantic_prompt<'t>(&mut self, _: &'t Terminal<'_>, prompt: SemanticPrompt<'t>) {
        let mark = match prompt.kind() {
            Ok(SemanticPromptKind::PromptStart) if matches!(prompt.prompt_kind(), Ok(PromptKind::Primary)) => {
                Mark::Prompt
            }
            Ok(SemanticPromptKind::OutputStart) => Mark::Output,
            Ok(SemanticPromptKind::CommandEnd) => Mark::End(prompt.exit_code()),
            _ => return,
        };
        self.told.push(Told::Mark(mark));
    }
}

impl OnProgramStatus for Effects {
    fn on_program_status<'t>(&mut self, _: &'t Terminal<'_>, status: ProgramStatus<'t>) {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let id = text(status.id());
        let record = match status.state() {
            Ok(ProgramStatusState::Idle) => Record::Idle,
            Ok(ProgramStatusState::Working) => Record::Working,
            Ok(ProgramStatusState::Done) => Record::Done,
            Ok(ProgramStatusState::Error) => Record::Error,
            Ok(ProgramStatusState::Blocked) => {
                let kind = match status.kind() {
                    Ok(ProgramStatusKind::Permission) => "permission",
                    Ok(ProgramStatusKind::Question) => "question",
                    Ok(ProgramStatusKind::Auth) => "auth",
                    _ => "",
                };
                Record::Blocked(kind.into())
            }
            Ok(ProgramStatusState::Clear) if id == EXPANDS => return self.told.push(Told::Expands),
            Ok(ProgramStatusState::Clear) if id == SILENT => return self.told.push(Told::Silent),
            Ok(ProgramStatusState::Clear) if id == REST => return self.told.push(Told::Mark(Mark::Rest)),
            Ok(ProgramStatusState::Clear) => {
                let asks = id.strip_prefix(COME).map(|token| Told::Asks(token.into()));
                return self.told.push(asks.unwrap_or(Told::Clear(id)));
            }
            _ => return,
        };
        let [title, message] = [status.title(), status.message()].map(text);
        self.told.push(Told::Report(Report { id, record, title, message }, text(status.app())));
    }
}

impl OnUnknownSequence for Effects {
    fn on_unknown_sequence<'t>(&mut self, _: &'t Terminal<'_>, sequence: UnknownSequence<'t>) {
        if let UnknownSequence::Osc { content, truncated: false, .. } = sequence
            && let Some(body) = content.strip_prefix(resume::NUMBER)
        {
            self.told.push(Told::WayBack(body.into()));
        }
    }
}

impl OnTitleChanged for Effects {
    fn on_title_changed(&mut self, terminal: &Terminal<'_>) {
        let Ok(title) = terminal.title() else { return };
        if matches!(terminal.active_screen(), Ok(Screen::Primary)) {
            title.clone_into(&mut self.title);
        }
        // In either screen. One that says nothing counts too: it may be of an agent that said something before. Not an
        // empty one, which a program leaves as it ends, and so does one that starts itself again: what comes next says
        // more, and that an agent was here has to be known once it left. The price is one that empties its title and
        // never sets another, as when it's hidden in its settings: its last sign stays until it ends.
        if !title.is_empty() {
            self.told.push(Told::Title(str::from_utf8(title).ok().and_then(Titled::of)));
        }
    }
}

impl OnReset for Effects {
    fn on_reset(&mut self, _: &Terminal<'_>) {
        self.title.clear();
    }
}

impl OnPtyWrite for Effects {
    fn on_pty_write(&mut self, _: &Terminal<'_>, data: &[u8]) {
        self.say.extend_from_slice(data);
    }
}

impl OnXtversion for Effects {
    /// The terminal in here is Ghostty's, and programs know what that one can do. With that name tmux passes links,
    /// progress and whole frames on, and others show images. A name of our own would tell them nothing. `TERM_PROGRAM`
    /// tells the two apart.
    fn on_xtversion<'t>(&mut self, _: &'t Terminal<'_>) -> Option<&'t [u8]> {
        self.told.push(Told::Begins);
        Some(concat!("ghostty 1.4.0 (sofya ", env!("CARGO_PKG_VERSION"), ")").as_bytes())
    }
}

impl OnSize for Effects {
    fn on_size(&mut self, _: &Terminal<'_>) -> Option<SizeReportSize> {
        let Size { cols, rows, cell: [width, height] } = self.size;
        Some(SizeReportSize { rows, columns: cols, cell_width: width.into(), cell_height: height.into() })
    }
}

impl OnColorScheme for Effects {
    fn on_color_scheme(&mut self, _: &Terminal<'_>) -> Option<ColorScheme> {
        Some(self.scheme)
    }
}

impl OnDeviceAttributes for Effects {
    /// What Ghostty answers. The library's own answer doesn't say that programs may copy, and some, such as tmux, only
    /// do it if told.
    fn on_device_attributes(&mut self, _: &Terminal<'_>) -> Option<DeviceAttributes> {
        const PRIMARY: PrimaryDeviceAttributes = PrimaryDeviceAttributes::new(
            ConformanceLevel::LEVEL_2,
            &[DeviceAttributeFeature::ANSI_COLOR, DeviceAttributeFeature::CLIPBOARD],
        );
        Some(DeviceAttributes {
            primary: PRIMARY,
            secondary: SecondaryDeviceAttributes {
                device_type: DeviceType::VT220,
                firmware_version: 10,
                rom_cartridge: 0,
            },
            tertiary: TertiaryDeviceAttributes::default(),
        })
    }
}

impl OnClipboardWrite for Effects {
    fn on_clipboard_write<'t>(&mut self, _: &'t Terminal<'_>, write: ClipboardWrite<'t>) -> Replied {
        let text = write.contents().find(|content| content.mime.starts_with(b"text/plain"));
        // An empty text asks to clear the clipboard, which may hold something that the program knows nothing of.
        if let Some(text) = text.filter(|text| !text.data.is_empty()) {
            self.copy = Some(String::from_utf8_lossy(text.data).into_owned());
        }
        write.reply(Ok(())).finish()
    }
}

fn is_gone(group: Pid) -> bool {
    test_kill_process_group(group) == Err(Errno::SRCH)
}

/// Who asked for a report, or took the screen or the keys.
#[derive(Clone, Copy)]
struct Asker {
    /// The process group in front at that time.
    group: Pid,
    /// The one in front before that: the shell that started it, which may run inside another.
    before: Option<Pid>,
}

/// What `zshenv` and `bashenv` report, written as the end of a report that never began. In this order: this prompt
/// expands a `!`; this prompt is for the rest of a line, which the terminal takes for a new one; this shell can't mark
/// its commands.
const EXPANDS: &str = "sofya/expands";
const REST: &str = "sofya/rest";
const SILENT: &str = "sofya/silent";
/// Begins what `sofya` says at the end of an ssh, before its word: see `come.rs` in `cli`.
const COME: &str = "sofya/come/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Giver {
    Window,
    Command,
}

/// What was typed by hand since the last Enter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Line {
    #[default]
    None,
    /// A line for the shell, which is there again after the program that runs.
    Begun,
    /// The program that runs read it, letter by letter.
    Taken,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Session<'a> {
    pty: Pty,
    terminal: Terminal<'static>,
    reader: GridReader,
    encoder: Encoder<'static>,
    mouse: Mouse,
    size: Size,
    clients: Vec<Client>,
    outgoing: Outgoing,
    /// Since when the text on its way waits for the program to read what went before, and when some of that was last
    /// seen unread.
    waits_since: Option<(Instant, Instant)>,
    /// How much an agent hasn't read of what it's being told, how much isn't even written, and since when it's as much.
    stuck: Option<(u64, usize, Instant)>,
    turn: Turn,
    direct: Direct,
    hands: Hands,
    shown: Option<Instant>,
    printed: Instant,
    /// The same by the calendar, to show to people: the other clock stops while a computer sleeps. Nothing is decided
    /// by this one.
    printed_at: SystemTime,
    given: Option<TrackedGridRef<'static>>,
    /// The same for a program that draws what's typed by itself. What others print begins at `given`.
    drawn: Option<commands::Drawn>,
    output: Printed,
    /// The same for the command before that one.
    before: Printed,
    line: Line,
    draft: Draft,
    /// A command typed something, without an Enter yet.
    has_text: bool,
    /// The shell would expand a `!` that is typed now.
    expands: bool,
    /// Since when there's a prompt, and whether the shell tells pastes apart, which it says once it reads.
    prompt: Instant,
    pastes: bool,
    tty: String,
    /// When to check again what the clients wait for.
    next_look: Option<Instant>,
    next_details: Instant,
    /// Since when the shell is as it is, by both clocks: the calendar may be set meanwhile, and an `Instant` means
    /// nothing in another process.
    so: (Instant, u64),
    image_files: ImageFiles,
    erases: Erases,
    linger: Linger,
    parsing: Duration,
    ahead: Ahead,
    /// There may be rows to send ahead of time.
    goes_ahead: bool,
    stale: bool,
    held_since: Option<Instant>,
    fit: Fit,
    /// The process group of the shell, or of the command that runs instead of one.
    leader: Option<Pid>,
    /// The group in front when a program last reported how it is, and its first program.
    reporter: Option<(Pid, Option<PathBuf>)>,
    /// The agent whose title was last taken as its report, if what it reported still stands.
    titled: Option<&'static Titled>,
    /// The group in front when something was last printed, and the one before it that is still alive.
    fronts: [Option<Pid>; 2],
    /// Who asked for each of `REPORTS` that is on. The leader isn't noted, and neither is one that nobody can tell any
    /// more.
    askers: [Option<Asker>; REPORTS.len()],
    taken: Taken,
    next_frame: Instant,
    next_tick: Instant,
    /// For animated images: when they began, and when the next picture is due, counted from there.
    born: Instant,
    next_picture: Option<Duration>,
    search: Option<Search>,
    too_many: bool,
    /// Until when nobody is let in, since the system had no room for one more.
    shut_until: Option<Instant>,
    /// What clients that don't show the screen are told.
    watched: Watched,
    looker: Looker,
    talk: Talk,
    /// What the programs that were started here sign the way back with, new for each start, and the time of the last
    /// one that was signed with it. None once too many of those were about `strangers`: see `resume::STRANGERS`.
    token: Option<String>,
    reported: u64,
    strangers: u8,
    /// When something was last typed here, by hand or by a command.
    typed_at: Instant,
    /// Whether something other than the shell was in front since then, as far as the looks tell.
    is_busy: bool,
    kept: &'a mut Kept,
}

impl<'a> Session<'a> {
    #[expect(clippy::too_many_lines, reason = "one for each field")]
    fn new(
        pty: Pty,
        size: Size,
        colors: Option<&Colors>,
        clients: Vec<Client>,
        kept: &'a mut Kept,
        runs: Runs,
    ) -> Outcome<Self> {
        let now = Instant::now();
        let mut terminal = Terminal::new(size.cols, size.rows)?;
        // The only way to tell it the size of a cell, which images depend on.
        terminal.resize(size.cols, size.rows, size.cell[0].into(), size.cell[1].into())?;
        // The first limit that is reached wins, and the default one for bytes holds only a few hundred lines.
        terminal.set_scrollback_max_bytes(Some(usize::MAX))?;
        terminal.set_scrollback_max_lines(SCROLLBACK_LINES)?;
        terminal.set_terminfo_name(TERM.as_bytes())?;
        // From everywhere that Ghostty takes them. A program may only name the file of an image, and waits for an
        // answer: `image_files` decides which files are read.
        terminal.set_kitty_image_storage_limit(Some(IMAGES as u64))?.allow_kitty_image_from_shared_mem(true)?;
        terminal.set_unknown_max_bytes(resume::LONGEST)?;
        terminal.set_default_mode(Mode::GRAPHEME_CLUSTER, true)?;
        terminal.enable_default_cursor_blink(true)?;
        terminal.vt_write(b"\x1b[0 q"); // the default applies once the cursor is reset
        terminal
            .register_effects(Effects {
                size,
                scheme: ColorScheme::Dark,
                say: vec![],
                copy: None,
                rang: false,
                notice: None,
                progress: None,
                title: vec![],
                told: vec![],
            })?
            .with_on_bell()?
            .with_on_desktop_notification()?
            .with_on_progress_report()?
            .with_on_program_status()?
            .with_on_unknown_sequence()?
            .with_on_semantic_prompt()?
            .with_on_title_changed()?
            .with_on_reset()?
            .with_on_pty_write()?
            .with_on_clipboard_write()?
            .with_on_size()?
            .with_on_color_scheme()?
            .with_on_device_attributes()?
            .with_on_xtversion()?;
        let mut session = Self {
            pty,
            terminal,
            reader: GridReader::new()?,
            ahead: Ahead::default(),
            goes_ahead: false,
            encoder: Encoder::new()?,
            mouse: Mouse::new()?,
            size,
            clients,
            outgoing: Outgoing::default(),
            waits_since: None,
            stuck: None,
            turn: Turn::new(runs, now),
            direct: Direct::default(),
            hands: Hands::default(),
            shown: None,
            printed: now,
            printed_at: SystemTime::now(),
            given: None,
            drawn: None,
            output: Printed::default(),
            before: Printed::default(),
            line: Line::None,
            draft: Draft::default(),
            has_text: false,
            expands: false,
            prompt: now,
            pastes: false,
            tty: String::new(),
            next_look: None,
            next_details: now,
            so: (now, commands::since_1970(SystemTime::now())),
            image_files: ImageFiles::default(),
            erases: Erases::default(),
            linger: Linger::default(),
            parsing: Duration::ZERO,
            stale: true,
            held_since: None,
            fit: Fit::default(),
            leader: None,
            reporter: None,
            titled: None,
            fronts: [None; 2],
            askers: [None; REPORTS.len()],
            taken: Taken::default(),
            next_frame: Instant::now(),
            next_tick: Instant::now(),
            born: Instant::now(),
            next_picture: None,
            search: None,
            too_many: false,
            shut_until: None,
            watched: Watched::default(),
            looker: Looker::default(),
            typed_at: now,
            is_busy: false,
            talk: Talk::default(),
            token: None,
            reported: 0,
            strangers: 0,
            kept,
        };
        if let Some(colors) = colors {
            session.paint(colors)?;
        }
        Ok(session)
    }

    /// Runs the command until it ends, and returns what went wrong. For a shell, no exit code is wrong.
    fn play(&mut self, listener: &UnixListener, command: &[OsString], pts: Pts) -> Outcome<Option<String>> {
        let program_name = command.first().cloned().unwrap_or_else(shell);
        let name = program_name.display();
        self.tty = tty_name(&pts);
        (self.token, self.reported, self.strangers) = (chance().ok(), 0, 0);
        // The thread that waits comes first: if there's no room for it, a shell that has begun would end with this
        // server.
        let started = Waiter::new().map_err(Into::into).and_then(|waiter| {
            let child = files::as_before(|| program(command, self.kept, self.token.as_deref()).spawn(pts))?;
            Ok::<_, Box<dyn Error>>((waiter, child))
        });
        let (waiter, mut child) = match started {
            Ok(started) => started,
            Err(error) if command.is_empty() => {
                // Without this the window would only see that it's over, as after a shell that ended well.
                let reason = format!("{name} didn't start: {error}");
                for client in &mut self.clients {
                    let _ = client.tell(&Reply::Refused(reason.clone()));
                }
                return Err(reason.into());
            }
            Err(error) => {
                self.turn.end(NOT_FOUND, Instant::now());
                return Ok(Some(format!("{name} didn't start: {error}")));
            }
        };
        self.leader = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
        self.fronts = [self.leader, None];
        self.watched.stir();
        let status = self.watch(listener, waiter, move || child.wait())??;
        if !command.is_empty() {
            let code = status.code().or_else(|| status.signal().map(|signal| 128 + signal));
            self.turn.end(code.unwrap_or(NOT_FOUND), Instant::now());
            self.hands = Hands::default();
        }
        let name = Path::new(&program_name).file_name().unwrap_or(&program_name).display();
        match status.code() {
            // A signal from outside ended the shell, which is also how a Mac that is turned off does it.
            None if command.is_empty() => Err(format!("{name} was ended by {status}").into()),
            None => Ok(Some(format!("{name} was ended by {status}"))),
            Some(0) => Ok(None),
            Some(_) if command.is_empty() => Ok(None),
            Some(code) => Ok(Some(format!("{name} ended with status {code}"))),
        }
    }

    /// Leaves what the command said on the screen, with how it ended, and waits until its user wants it again or closes
    /// it. If the tab closed by itself, the reason would be gone. And a Mac that just started may have no network yet
    /// for an ssh. Returns the terminal for the next run.
    fn ask(&mut self, listener: &UnixListener, trouble: &str) -> Outcome<Option<Pts>> {
        // With no terminal nobody could answer, and the screen would be lost, so this tries until there's one.
        let (pty, pts, mut typed, waiter) = loop {
            match terminal_to_ask_in(self.size) {
                Ok(found) => break found,
                Err(error) => {
                    eprintln!("there's nothing to ask in yet: {error}");
                    thread::sleep(PAUSE * 10);
                }
            }
        };
        self.pty = pty;
        let reason = self.last_words();
        (self.askers, self.taken) = ([None; REPORTS.len()], Taken::default()); // they were for the other terminal
        self.tty = tty_name(&pts);
        self.leader = None;
        self.watched.stir();
        self.drop_typing();
        let question = "Enter runs it again, and Control D ends this window.";
        self.leave_screen()?;
        self.tidy()?;
        self.say_last(&reason)?;
        self.terminal.vt_write(format!("\r\n{trouble}. {question}\r\n").as_bytes());
        self.stale = true;
        // The PTY itself gathers a line until Enter, and turns Control D into an end.
        let next =
            self.watch(listener, waiter, move || matches!(typed.read(&mut [0; 1024]), Ok(1..)).then_some(pts))?;
        if next.is_some() {
            self.turn.restart(Instant::now());
        }
        Ok(next)
    }

    /// Serves the windows while `wait` runs on a thread, and returns what it returned.
    fn watch<T: Send + 'static>(
        &mut self,
        listener: &UnixListener,
        Waiter { over, waits, thread }: Waiter<T>,
        wait: impl FnOnce() -> T + Send + 'static,
    ) -> Outcome<T> {
        let _ = waits.send(Box::new(wait)); // it takes only one
        self.run(listener, &over)?;
        thread.join().ok().flatten().ok_or_else(|| "the shell could not be waited for".into())
    }

    /// Serves the windows until the shell ends, or closes its terminal.
    fn run(&mut self, listener: &UnixListener, over: &UnixStream) -> Outcome<()> {
        let mut buffer = vec![0; 64 * 1024];
        self.serve(&vec![true; self.clients.len()]);
        loop {
            let Ready { shell, over, door, clients } = self.sleep(listener, over)?;
            if door && !welcome(listener, &mut self.clients) {
                self.shut_until = Some(Instant::now() + PAUSE);
            }
            self.serve(&clients);
            if shell && !self.listen(&mut buffer)? {
                return Ok(());
            }
            self.give_back(None)?; // also for a program whose last child ended a moment later
            self.drag_on()?;
            self.forget_progress()?;
            self.grant()?;
            // What was typed goes first: a client that waits for its turn gets it once nothing is on its way.
            self.write()?;
            self.offer()?;
            self.attend()?;
            self.write()?;
            self.refit()?;
            self.animate()?;
            self.search();
            self.show()?;
            self.go_ahead()?;
            self.tell_watchers()?;
            self.tell_followers();
            if over {
                return Ok(());
            }
        }
    }

    fn sleep(&self, listener: &UnixListener, over: &UnixStream) -> Outcome<Ready> {
        let mut shell = PollFlags::IN;
        shell.set(PollFlags::OUT, !self.outgoing.is_empty() && !self.outgoing.waits());
        let shut = self.shut_until.map(|until| until.saturating_duration_since(Instant::now()));
        let shut = shut.filter(|left| !left.is_zero());
        let door = if shut.is_none() { PollFlags::IN } else { PollFlags::empty() };
        let mut waiting =
            vec![PollFd::new(&self.pty, shell), PollFd::new(over, PollFlags::IN), PollFd::new(listener, door)];
        waiting.extend(self.clients.iter().map(|client| PollFd::new(&client.stream, client.waiting_for())));
        let due = self.stale && self.clients.iter().any(Client::ready);
        let frame = due.then(|| self.wait_for_frame());
        let tick =
            self.mouse.scrolls(&self.terminal)?.then(|| self.next_tick.saturating_duration_since(Instant::now()));
        let progress = self.terminal.effect_handler::<Effects>()?.progress;
        let progress = progress.map(|(_, since)| LONGEST_PROGRESS.saturating_sub(since.elapsed()));
        let picture = self.next_picture.filter(|_| self.clients.iter().any(Client::ready));
        let picture = picture.map(|due| due.saturating_sub(self.born.elapsed()).max(self.wait_for_frame()));
        let search = self.search.as_ref().filter(|search| !search.done).map(|_| Duration::ZERO);
        sleep(
            &mut waiting,
            frame
                .into_iter()
                .chain(self.watched.wait())
                .chain(self.kept.wait())
                .chain(self.talk.wait())
                .chain(self.wait_to_offer())
                .chain(self.fit.wait(Instant::now()))
                .chain(tick)
                .chain(progress)
                .chain(picture)
                .chain(search)
                .chain(self.wait_for_commands())
                .chain(self.wait_to_go_ahead()?)
                .chain(shut)
                .min(),
        )?;
        let gone = PollFlags::HUP | PollFlags::ERR;
        let mut events = waiting.iter().map(PollFd::revents);
        let shell = events.next().is_some_and(|events| events.intersects(PollFlags::IN | gone));
        let mut stirred = events.map(|events| !events.is_empty());
        let (over, door) = (stirred.next() == Some(true), stirred.next() == Some(true));
        Ok(Ready { shell, over, door, clients: stirred.collect() })
    }

    fn wait_for_frame(&self) -> Duration {
        let now = Instant::now();
        let held = self.held_since.map_or(Duration::ZERO, |since| LONGEST_HOLD.saturating_sub(now - since));
        held.max(self.next_frame.saturating_duration_since(now))
    }

    /// Reads what the shell printed, for one frame at most. False when the terminal is gone.
    fn listen(&mut self, buffer: &mut [u8]) -> Outcome<bool> {
        // Before reading: the shell may ask for the same reports in what comes next.
        self.drop_reports()?;
        let mut is_even_again = false;
        let started = Instant::now();
        let mut last = started;
        let mut lingers = false;
        loop {
            match self.pty.read(buffer) {
                Ok(0) => return Ok(false),
                Ok(read) => {
                    if mem::take(&mut lingers) {
                        self.linger.ends(true);
                    }
                    let arrived = Instant::now();
                    let words = buffer.get(..read).unwrap_or_default();
                    let is_still = arrived.duration_since(self.printed) > STILL;
                    self.note_words(words, is_still);
                    let words = if is_still { self.give_back(Some(words))? } else { words.into() };
                    let words = self.put_at_the_left(words);
                    self.take_in(&words, arrived)?;
                    self.keep_size()?;
                    self.bring_title_back()?;
                    last = Instant::now();
                    (self.printed, self.printed_at) = (last, SystemTime::now());
                    self.parsing += last - arrived;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    self.note_all_read();
                    if mem::replace(&mut is_even_again, self.is_even_again()) {
                        self.taken.is_uneven = false; // all of the output from before that was read
                    } else if is_even_again {
                        continue;
                    }
                    if !lingers && !self.linger.begins() {
                        break;
                    }
                    lingers = true;
                    if last.elapsed() > LINGER {
                        self.linger.ends(false);
                        break;
                    }
                    hint::spin_loop();
                    continue;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                // Linux gives EIO instead of an end when the last program closes the PTY.
                Err(error) if error.raw_os_error() == Some(Errno::IO.raw_os_error()) => return Ok(false),
                Err(error) => return Err(error.into()),
            }
            self.stale = true;
            self.fit.print();
            self.watched.printed |= !self.is_shown();
            self.watched.stir();
            if started.elapsed() > FRAME {
                if !self.has_words() {
                    self.note_all_read();
                }
                break;
            }
        }
        let held = self.terminal.mode(Mode::SYNC_OUTPUT)?;
        self.held_since = held.then(|| self.held_since.unwrap_or(started));
        self.own_words();
        self.note_askers()?;
        self.note_taken()?;
        if self.turn.is_unmarked() {
            self.miss_the_agent(Instant::now());
        }
        Ok(true)
    }

    /// Gives the output to the terminal, and hears what it tells before what comes after that.
    fn take_in(&mut self, output: &[u8], now: Instant) -> Outcome<()> {
        let mut left = output;
        while !left.is_empty() {
            let (mut bytes, erase, rest) = self.erases.split(left);
            while !bytes.is_empty() {
                let rest = self.image_files.write(&mut self.terminal, bytes)?;
                self.direct.follow(bytes.get(..bytes.len().saturating_sub(rest.len())).unwrap_or_default());
                bytes = rest;
                self.hear(now)?;
            }
            if let Some(erase) = erase {
                self.follow_erase(erase)?;
            }
            left = rest;
        }
        Ok(())
    }

    /// Drops a title that was set in the alternate screen once that ends, and brings back the one before. Many shells
    /// set no title, and would keep that of a tmux that ended. Ghostty keeps it, and also ignores the title stack
    /// (XTWINOPS 22 and 23), which programs use for this.
    fn bring_title_back(&mut self) -> Outcome<()> {
        if self.terminal.active_screen()? == Screen::Primary {
            let title = &self.terminal.effect_handler::<Effects>()?.title;
            if self.terminal.title()? != title {
                let title = title.clone();
                self.terminal.set_title(title.as_slice())?;
            }
        }
        Ok(())
    }

    /// The process group in front, if any of it is left. Also remembers the one before it.
    fn front(&mut self) -> Option<Pid> {
        let front = tcgetpgrp(&self.pty).ok().filter(|front| !is_gone(*front));
        if front != self.fronts[0] {
            let [last, before] = self.fronts;
            self.fronts = [front, last.filter(|last| !is_gone(*last)).or(before)];
        }
        self.is_busy |= front.is_some() && front != self.leader;
        front
    }

    fn has_ended(&self, group: Pid) -> bool {
        let is_front = || tcgetpgrp(&self.pty) == Ok(group);
        is_gone(group) || !is_front() && sofya_kernel::all_ended(group.as_raw_nonzero().get().unsigned_abs())
    }

    /// Turns off the reports whose program is gone, once a shell is back in front: it would take them for typed text.
    /// If another program is in front it may have asked too, which nobody can tell, so it keeps them.
    fn drop_reports(&mut self) -> Outcome<()> {
        for (index, mode) in REPORTS.into_iter().enumerate() {
            let Some(Some(asker)) = self.askers.get(index).copied() else { continue };
            if !self.has_ended(asker.group) {
                continue;
            }
            let heir = self.heir(asker);
            if heir.is_none() {
                self.terminal.set_mode(mode, false)?;
            }
            if let Some(slot) = self.askers.get_mut(index) {
                *slot = heir;
            }
        }
        Ok(())
    }

    fn heir(&mut self, gone: Asker) -> Option<Asker> {
        let front = self.front().filter(|front| ![self.leader, gone.before].contains(&Some(*front)));
        front.map(|group| Asker { group, before: self.fronts[1] })
    }

    /// Notes who asked for each report that is on, unless it's the leader. A shell may ask for itself, as fish does at
    /// each prompt, but it may also have been a program that ended at once. In doubt the report stays on, until the
    /// next program ends.
    fn note_askers(&mut self) -> Outcome<()> {
        let mut asks = false;
        for (mode, slot) in REPORTS.into_iter().zip(&mut self.askers) {
            if self.terminal.mode(mode)? {
                asks |= slot.is_none();
            } else {
                *slot = None;
            }
        }
        // This runs for everything that a program prints, and asking who is in front each time would slow a film down.
        if !asks {
            return Ok(());
        }
        let asker = self.asker(tcgetpgrp(&self.pty).ok());
        for (mode, slot) in REPORTS.into_iter().zip(&mut self.askers) {
            if self.terminal.mode(mode)? {
                *slot = slot.or(asker);
            }
        }
        Ok(())
    }

    /// The group in front, unless it's the leader. One that has ended still counts while nobody took its place: it
    /// asked, and died before this.
    fn asker(&mut self, front: Option<Pid>) -> Option<Asker> {
        if front != self.fronts[0] {
            self.front();
        }
        front.filter(|_| front != self.leader).map(|group| Asker { group, before: self.fronts[1] })
    }

    fn serve(&mut self, stirred: &[bool]) {
        self.note_shown();
        // One that has just connected isn't in what `poll` said.
        let stirred = stirred.iter().copied().chain(iter::repeat(false));
        for (mut client, stirred) in mem::take(&mut self.clients).into_iter().zip(stirred) {
            if stirred || mem::take(&mut client.is_back) {
                // It fails when the window has left. What it said before that still counts.
                let _ = client.flush();
                let watched = client.watches;
                let mut heard = client.listen().and_then(|()| client.request());
                while let Ok(Some(request)) = heard {
                    // An error of a window is no reason to lose the shell.
                    if let Err(error) = self.answer(&mut client, request) {
                        eprintln!("a request failed: {error}");
                    }
                    heard = client.request();
                }
                if client.watches && !watched {
                    self.watched.stir(); // a program may have begun since, and printed nothing
                }
                if heard.is_err() {
                    if client.attached.is_some() {
                        self.watched.stir();
                    }
                    continue;
                }
            }
            self.clients.push(client);
        }
        let shown = self.clients.iter().filter_map(|client| client.attached).max();
        for other in self.clients.iter_mut().filter(|client| client.attached.is_some() && client.attached != shown) {
            other.attached = None;
            let _ = other.tell(&Reply::Taken); // if it's gone, the next `poll` says so
        }
    }

    fn answer(&mut self, client: &mut Client, request: Request) -> Outcome<()> {
        self.stale |= client.note_move(&request); // first, or the window would wait for it if something here fails
        self.drop_reports()?;
        self.give_back(None)?;
        match request {
            Request::Attach { size, colors } => self.attach(client, size, &colors)?,
            Request::Detach => {
                client.attached = None;
                self.watched.stir();
            }
            Request::Watch => {
                client.watches = true;
            }
            Request::Hello(_) | Request::Seen | Request::Ahead => {} // the client took these itself
            Request::Key(key) => {
                if stretch(&mut self.terminal, &key)? {
                    self.stale = true;
                } else {
                    self.press(&key, false, Giver::Window)?;
                }
            }
            Request::Command(key) => {
                if takes_command(&mut self.encoder, &self.terminal)? {
                    self.press(&key, true, Giver::Window)?;
                }
            }
            Request::Text(text) => {
                self.write_text(&text, Giver::Window)?;
            }
            Request::Paste(text) => {
                // A program that knows pastes shows them and waits, and the terminal takes out the codes that would end
                // the paste early.
                let sure = self.terminal.mode(Mode::BRACKETED_PASTE)?;
                // The code may be on for a program that left, and then the terminal would take each line for safe.
                let is_left_on = sure && !self.knows_pastes()? && text.contains(['\n', '\r']);
                if is_left_on || !self.paste(&text, sure, Giver::Window)? {
                    client.tell(&Reply::Risky(text))?;
                }
            }
            Request::PasteAnyway(text) => {
                self.paste(&text, true, Giver::Window)?;
            }
            Request::Pointer(pointer) => {
                let mut bytes = vec![];
                self.stale |= self.mouse.follow(&mut self.terminal, self.size, pointer, &mut bytes)?;
                self.outgoing.push(&bytes);
            }
            Request::Copy => {
                if let Some(text) = words::selected(&self.terminal)? {
                    client.tell(&Reply::Clipboard(text))?;
                }
            }
            Request::Find(at) => client.tell(&Reply::Link(words::link(&self.terminal, at)?))?,
            Request::FindAny(at) => client.tell(&Reply::Link(self.link_at(at)?))?,
            Request::Focus(focused) => self.focus(focused)?,
            Request::Resize(size) => self.resize(size)?,
            Request::Clear => self.clear()?,
            Request::SelectAll => {
                self.terminal.set_selection(self.terminal.select_all()?)?;
                self.stale = true;
            }
            Request::Scroll(scroll) => {
                let page = isize::try_from(self.size.rows)?;
                self.terminal.scroll_viewport(match scroll {
                    Scroll::Top => ScrollViewport::Top,
                    Scroll::Bottom => ScrollViewport::Bottom,
                    Scroll::PageUp => ScrollViewport::Delta(-page),
                    Scroll::PageDown => ScrollViewport::Delta(page),
                    Scroll::PromptUp => ScrollViewport::DeltaPrompt(-1),
                    Scroll::PromptDown => ScrollViewport::DeltaPrompt(1),
                })?;
                self.stale = true;
            }
            Request::Search(text) if text.is_empty() => {
                (self.search, self.too_many) = (None, false);
                self.stale = true;
            }
            Request::Search(text) => {
                let search = match &mut self.search {
                    Some(search) => search,
                    none => none.insert(Search::new(&self.terminal)?),
                };
                search.look_for(&mut self.terminal, &text)?;
                self.too_many = false;
                self.stale = true;
            }
            Request::Seek(to) => {
                if let Some(search) = &mut self.search {
                    search.go(to);
                }
            }
            Request::Selected => {
                if let Some(text) = words::selected(&self.terminal)? {
                    client.tell(&Reply::Selected(text))?;
                }
            }
            Request::Type(typing) => client.errand = Some(Errand::Type(typing, Reader::Any, Instant::now())),
            Request::Tell(typing) => client.errand = Some(Errand::Type(typing, Reader::Agent, Instant::now())),
            Request::Wait(until) => client.errand = Some(Errand::Wait(until, Instant::now())),
            Request::Capture(wanted) => self.give_text(&wanted, client)?,
            Request::Follow => client.follows = true,
        }
        Ok(())
    }

    fn attach(&mut self, client: &mut Client, size: Size, colors: &Colors) -> Outcome<()> {
        client.attached = Some(Instant::now());
        client.fresh = true;
        self.ahead.forget();
        (self.watched.printed, self.watched.rang) = (false, false);
        self.watched.stir();
        self.mouse = Mouse::new()?; // the last window may have left with a button down
        (self.search, self.too_many) = (None, false); // they were the last window's
        self.paint(colors)?;
        self.resize(size)
    }

    fn focus(&mut self, focused: bool) -> Outcome<()> {
        if self.terminal.mode(Mode::FOCUS_EVENT)? {
            let event = if focused { focus::Event::Gained } else { focus::Event::Lost };
            let mut buffer = [0; 8];
            let length = event.encode(&mut buffer)?;
            self.outgoing.push_unasked(buffer.get(..length).unwrap_or_default());
        }
        Ok(())
    }

    fn press(&mut self, key: &Key, command: bool, who: Giver) -> Outcome<()> {
        let mut bytes = vec![];
        encode(&mut self.encoder, &self.terminal, key.clone(), command, &mut bytes)?;
        if bytes.is_empty() {
            return Ok(());
        }
        let types = types(key);
        if who == Giver::Window {
            self.give_up_on_a_deaf_agent();
        }
        let goes_on = types && who == Giver::Window && self.is_offered() && gives(key, &bytes);
        if types && who == Giver::Window {
            if gives(key, &bytes) && self.talk.is_too_soon(Instant::now()) {
                return Ok(());
            }
            self.touch_offer(&bytes);
        }
        self.outgoing.push(&bytes);
        let breaks = who == Giver::Window && types && self.breaks_line(key, &bytes)?;
        let gives = !breaks && gives(key, &bytes);
        if gives {
            self.end_line()?;
            let has_text = mem::take(&mut self.has_text);
            self.outgoing.then(Given::Enter { has_text, by_hand: who == Giver::Window });
        } else if chooses(key) {
            self.outgoing.then(Given::Choice { stops: stops(key) });
        }
        if gives || lets_go(key) {
            (self.line, self.has_text) = (Line::None, false);
            if who == Giver::Window && goes_on {
                self.talk.go_on();
            } else if who == Giver::Window {
                self.move_on();
            }
        } else if types && who == Giver::Window && !self.begins_nothing(key) {
            self.begin_line();
        }
        if types { self.typed() } else { Ok(()) }
    }

    fn write_text(&mut self, text: &str, who: Giver) -> Outcome<()> {
        if who == Giver::Window {
            self.give_up_on_a_deaf_agent();
            self.touch_offer(text.as_bytes());
        }
        self.outgoing.push(text.as_bytes());
        self.follow_text(text, false, who)?;
        self.typed()
    }

    /// Writes it as a paste, without control codes. If it has a line break and nobody is `sure`, it writes nothing and
    /// returns false.
    fn paste(&mut self, text: &str, sure: bool, who: Giver) -> Outcome<bool> {
        if who == Giver::Window {
            self.give_up_on_a_deaf_agent();
        }
        let options = paste::Options::new().with_allow_unsafe(sure);
        let mimes = [ClipboardMime::new(b"text/plain")];
        match self.terminal.paste(options, &mimes, |_, out| out.write_all(text.as_bytes())) {
            Ok(_) => {}
            Err(libghostty_vt::Error::Rejected) => return Ok(false),
            Err(error) => return Err(error.into()),
        }
        if who == Giver::Window {
            self.withdraw_offer();
        }
        // Right now, and not with the answers of the terminal: a key would overtake it.
        let say = mem::take(&mut self.terminal.effect_handler_mut::<Effects>()?.say);
        // The first line goes alone. If the agent hangs and somebody ends it, a shell may read what it didn't, and would
        // run each line that has an end.
        let end = say.iter().position(|byte| b"\r\n".contains(byte)).filter(|_| self.outgoing.told_by.is_some());
        if let Some((first, rest)) = end.and_then(|end| say.split_at_checked(end)) {
            self.outgoing.push(first);
            self.outgoing.wait();
            self.outgoing.push(rest);
        } else {
            self.outgoing.push(&say);
        }
        self.follow_text(text, self.terminal.mode(Mode::BRACKETED_PASTE)?, who)?;
        self.typed()?;
        Ok(true)
    }

    /// Notes an Enter for text too, if it has a line break and goes as if it was typed.
    fn follow_text(&mut self, text: &str, whole: bool, who: Giver) -> Outcome<()> {
        let gives = !whole && text.contains(['\r', '\n']);
        let enter = Given::Enter { has_text: self.has_text, by_hand: who == Giver::Window };
        self.outgoing.then(if gives { enter } else { Given::Choice { stops: false } });
        self.has_text &= !gives;
        if gives {
            self.end_line()?;
        }
        if who == Giver::Window {
            self.note_hand(text.ends_with('\\'))?;
        }
        if gives && who == Giver::Window {
            self.move_on();
        }
        if gives && text.ends_with(['\r', '\n']) {
            self.line = Line::None;
        } else if who == Giver::Window && !text.is_empty() {
            self.begin_line();
        }
        Ok(())
    }

    /// Does what Ghostty does: at a prompt it clears everything, and the shell draws the prompt again. Otherwise it
    /// clears what is above the cursor. It leaves a program alone that has the whole screen, or is in the middle of a
    /// sequence, whose rest would show as text.
    fn clear(&mut self) -> Outcome<()> {
        if self.terminal.mode(Mode::ALT_SCREEN_SAVE)? || !self.terminal.is_vt_ground()? {
            return Ok(());
        }
        self.terminal.set_selection(None)?;
        self.terminal.vt_write(b"\x1b_Ga=d,d=A,q=2\x1b\\"); // all images, wherever they are
        if self.terminal.is_cursor_at_prompt()? {
            self.terminal.vt_write(b"\x1b[2J\x1b[3J"); // in this order: the first may move lines to where the second erases
            self.outgoing.push(b"\x0c");
        } else {
            let (above, column) = (self.terminal.cursor_y()?, self.terminal.cursor_x()? + 1);
            let lift = if above == 0 { String::new() } else { format!("\x1b[H\x1b[{above}M\x1b[1;{column}H") };
            self.terminal.vt_write(format!("\x1b[3J{lift}").as_bytes());
        }
        self.stale = true;
        Ok(())
    }

    /// Whether a key ended the shell: it was typed shortly before, with neither a prompt nor anything else in front since.
    /// After a `reboot` there's a prompt, or it's still in front when the machine ends both. Then the shell may take the
    /// terminal back for its last moment.
    fn is_ended_by_a_key(&self) -> bool {
        self.typed_at > self.prompt && self.typed_at.elapsed() < JUST_NOW && !self.is_busy
    }

    /// Typing goes back to the prompt and drops the selection. Usually there's neither to do, and an extra frame would
    /// delay the one with the letter that was typed.
    fn typed(&mut self) -> Outcome<()> {
        // Noted before this line runs something, which may end before the next look.
        let front = self.front();
        // If the shell has ended already, this key had no part in that. The kernel may still be clearing it away.
        let has_ended = |shell: Pid| sofya_kernel::all_ended(shell.as_raw_nonzero().get().unsigned_abs());
        if !self.leader.is_some_and(has_ended) {
            self.typed_at = Instant::now();
            self.is_busy &= front.is_none() || front != self.leader;
        }
        self.watched.hurry();
        self.stale |= self.scrolled()?.below > 0 || self.terminal.selection()?.is_some();
        self.terminal.scroll_viewport(ScrollViewport::Bottom)?;
        self.terminal.set_selection(None)?;
        Ok(())
    }

    fn scrolled(&self) -> Outcome<Scrolled> {
        let bar = self.terminal.scrollbar()?;
        let rows = |count: u64| u32::try_from(count).unwrap_or(u32::MAX);
        Ok(Scrolled { above: rows(bar.offset), below: rows(bar.total.saturating_sub(bar.offset + bar.len)) })
    }

    fn drag_on(&mut self) -> Outcome<()> {
        if self.mouse.scrolls(&self.terminal)? && Instant::now() >= self.next_tick {
            self.mouse.tick(&self.terminal, self.size)?;
            self.next_tick = Instant::now() + mouse::TICK;
            self.stale = true;
        }
        Ok(())
    }

    /// Steps the animated images while somebody looks, at most once for each frame.
    fn animate(&mut self) -> Outcome<()> {
        let now = self.born.elapsed();
        let due = self.next_picture.is_some_and(|next| next <= now);
        if (due || self.stale) && self.clients.iter().any(Client::ready) && self.wait_for_frame().is_zero() {
            let now = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
            self.next_picture = self.terminal.kitty_graphics()?.tick_animation(now)?.map(Duration::from_millis);
            self.stale |= due;
        }
        Ok(())
    }

    /// Goes on with the search. What the shell printed meanwhile shows with the next frame.
    fn search(&mut self) {
        if let Some(search) = self.search.as_mut().filter(|search| !search.done) {
            let news = search.go_on(&mut self.terminal);
            match news.and_then(|news| Ok((news, search.is_too_much()?))) {
                Ok((_, true)) => self.find_too_many(),
                Ok((news, false)) => self.stale |= news,
                Err(error) => self.give_up_search(&error.to_string()),
            }
        }
    }

    fn find_too_many(&mut self) {
        self.give_up_search("there are too many matches");
        self.too_many = true;
    }

    /// An error in a search ends only the search.
    fn give_up_search(&mut self, why: &str) {
        eprintln!("a search ended: {why}");
        self.search = None;
        self.stale = true;
    }

    fn matches(&mut self) -> Option<Matches> {
        let search = self.search.as_mut()?;
        match search.matches(&self.terminal).and_then(|matches| Ok((matches, search.is_too_much()?))) {
            Ok((matches, false)) => Some(matches),
            Ok((_, true)) => {
                self.find_too_many();
                None
            }
            Err(error) => {
                self.give_up_search(&error.to_string());
                None
            }
        }
    }

    fn forget_progress(&mut self) -> Outcome<()> {
        let progress = &mut self.terminal.effect_handler_mut::<Effects>()?.progress;
        if progress.is_some_and(|(_, since)| since.elapsed() >= LONGEST_PROGRESS) {
            *progress = None;
            self.stale = true;
        }
        Ok(())
    }

    /// Does what the terminal wants done. With no window there's nobody to copy or ring for, and the next window isn't
    /// told of what is long past.
    fn grant(&mut self) -> Outcome<()> {
        let effects = self.terminal.effect_handler_mut::<Effects>()?;
        self.outgoing.push_unasked(&mem::take(&mut effects.say));
        let copy = effects.copy.take();
        if let Some(window) = self.clients.iter_mut().find(|client| client.attached.is_some()) {
            if let Some(text) = copy {
                let _ = window.tell(&Reply::Clipboard(text));
            }
        } else {
            if effects.rang {
                self.watched.rang = true;
                self.watched.hurry();
            }
            self.search = None;
        }
        Ok(())
    }

    fn note_shown(&mut self) {
        if self.is_shown() {
            self.shown = Some(Instant::now());
        }
    }

    fn is_shown(&self) -> bool {
        self.clients.iter().any(|client| client.attached.is_some())
    }

    /// Tells those who watch how the shell is, if that changed. While no window shows it, they also get its bell and
    /// its notifications.
    fn tell_watchers(&mut self) -> Outcome<()> {
        if self.watched.is_due() || self.talk.wait().is_some_and(|wait| wait.is_zero()) {
            let title = String::from_utf8_lossy(self.terminal.title()?).into_owned();
            let shown = self.is_shown();
            self.front(); // it may have changed since the last output
            self.watched.look(self.leader, tcgetpgrp(&self.pty).ok(), title, shown);
            self.follow_talk(Instant::now());
            self.forget_words();
            let folder = self.watched.status.folder.as_deref().map(Path::new);
            self.kept.note(folder, [self.size.cols, self.size.rows], self.talk.conversation.as_ref());
            if !shown {
                let effects = self.terminal.effect_handler_mut::<Effects>()?;
                let rang = mem::take(&mut effects.rang).then_some(Reply::Bell);
                for news in rang.into_iter().chain(effects.notice.take().map(Reply::Notice)) {
                    self.clients.iter_mut().filter(|client| client.watches).for_each(|client| client.mention(&news));
                }
            }
        }
        // At once, with the frame that shows it, since what a key does depends on this.
        let alternate = self.terminal.active_screen()? == Screen::Alternate;
        let direct = alternate && self.is_direct()?;
        // Also at once: whoever looks for a window that isn't shown may take this one.
        self.watched.status.shown = self.is_shown();
        for client in self.clients.iter_mut().filter(|client| client.watches) {
            client.inform_of_alternate(alternate);
            client.inform_of_direct(direct);
            client.inform(&self.watched.status, self.watched.front);
        }
        self.kept.write();
        Ok(())
    }

    /// Whether an agent is right there: see `direct.rs`. In tmux and screen a program can wrap its report so that they
    /// pass it on. But those never ask this terminal for the keys in the form of Kitty's protocol, as agents do.
    fn is_direct(&self) -> Outcome<bool> {
        let reports = self.direct.stands && !self.turn.reports().is_empty();
        Ok(reports && self.terminal.kitty_keyboard_flags()? != KittyKeyFlags::DISABLED)
    }

    /// A program may ask the terminal for 80 or 132 columns. The window has the ones that it has, and whoever draws
    /// the screen counts on them.
    fn keep_size(&mut self) -> Outcome<()> {
        let Size { cols, rows, cell } = self.size;
        if self.terminal.cols()? != cols {
            self.terminal.resize(cols, rows, cell[0].into(), cell[1].into())?;
        }
        Ok(())
    }

    fn resize(&mut self, size: Size) -> Outcome<()> {
        if size.cols == 0 || size.rows == 0 {
            return Ok(());
        }
        self.fit.ask(size);
        self.refit()
    }

    /// A line is about to go to the shell. A size that is waiting goes first, or the line would run with the old one.
    fn end_line(&mut self) -> Outcome<()> {
        self.fit.settle();
        self.refit()?;
        self.fit.enter(Instant::now());
        Ok(())
    }

    /// Applies the size that is waiting, unless the shell has something to do first: see `fit.rs`.
    fn refit(&mut self) -> Outcome<()> {
        let (at_prompt, now) = (self.terminal.is_cursor_at_prompt()?, Instant::now());
        if at_prompt && self.terminal.cursor_x()? == 0 {
            self.fit.end_row();
        } else if at_prompt {
            self.fit.draw_on();
        }
        let Some(size) = self.fit.take(at_prompt, now) else { return Ok(()) };
        if at_prompt && [size.cols, size.rows] != [self.size.cols, self.size.rows] {
            self.fit.change(now);
        }
        self.size = size;
        self.terminal.effect_handler_mut::<Effects>()?.size = size;
        self.pty.resize(pty_size(size))?;
        self.terminal.resize(size.cols, size.rows, size.cell[0].into(), size.cell[1].into())?;
        self.ahead.forget();
        self.held_since = None;
        self.stale = true;
        self.watched.stir();
        Ok(())
    }

    fn paint(&mut self, colors: &Colors) -> Outcome<()> {
        let mut palette = self.terminal.default_color_palette()?;
        for (index, color) in (0..).zip(colors.palette) {
            palette.set(PaletteIndex(index), vt(color));
        }
        self.terminal
            .set_default_fg_color(Some(vt(colors.foreground)))?
            .set_default_bg_color(Some(vt(colors.background)))?
            .set_default_cursor_color(Some(vt(colors.cursor)))?
            .set_default_color_palette(Some(palette))?;
        let scheme = if colors.is_light() { ColorScheme::Light } else { ColorScheme::Dark };
        let asked = self.terminal.mode(Mode::COLOR_SCHEME_REPORT)?;
        let effects = self.terminal.effect_handler_mut::<Effects>()?;
        if mem::replace(&mut effects.scheme, scheme) != scheme && asked {
            let mut report = [0; 16];
            let length = scheme.encode(&mut report)?;
            effects.say.extend(report.iter().take(length));
        }
        Ok(())
    }

    /// Sends the window what changed, if it's time and it has taken the last frame.
    fn show(&mut self) -> Outcome<()> {
        if !self.stale || !self.wait_for_frame().is_zero() || !self.clients.iter().any(Client::ready) {
            return Ok(());
        }
        let matches = self.matches();
        let scrolled = self.scrolled()?;
        let Some(window) = self.clients.iter_mut().find(|client| client.ready()) else { return Ok(()) };
        let GridChanges { mut screen, images } = self.reader.read(&self.terminal, self.size.cell, window.fresh)?;
        let stand = if window.wants_rows() {
            let colors = self.reader.colors(&self.terminal)?;
            Some(self.ahead.stand(&self.terminal, &colors, window.moves)?)
        } else {
            None
        };
        screen.parsing = mem::take(&mut self.parsing);
        (screen.matches, screen.too_many) = (matches, self.too_many);
        window.fresh = false;
        self.stale = false;
        self.next_frame = Instant::now() + FRAME;
        let mut images = images.into_iter();
        screen.placements.retain(|placement| {
            let image = images.next().unwrap_or_default();
            window.has(placement.picture) || give(window, &self.terminal, image, placement.picture)
        });
        let effects = self.terminal.effect_handler_mut::<Effects>()?;
        screen.progress = effects.progress.map(|(progress, _)| progress);
        window.inform_of_scroll(scrolled); // before the screen, so that both are painted at once
        if let Some(stand) = stand {
            window.inform_of_stand(stand);
            self.goes_ahead = true;
        }
        let _ = window.show(screen);
        // With the frame, so that bells never come faster than the window takes frames.
        if mem::take(&mut effects.rang) {
            let _ = window.tell(&Reply::Bell);
        }
        if let Some(notice) = effects.notice.take() {
            let _ = window.tell(&Reply::Notice(notice));
        }
        Ok(())
    }
}

impl Session<'_> {
    /// Sends the window more rows that are out of sight.
    fn go_ahead(&mut self) -> Outcome<()> {
        if self.wait_to_go_ahead()? != Some(Duration::ZERO) {
            return Ok(());
        }
        let Some(window) = self.clients.iter_mut().find(|client| client.takes_rows()) else { return Ok(()) };
        let age = self.ahead.age;
        let next = match self.ahead.next(&mut self.terminal, self.size.cell) {
            Ok(next) => next,
            // These rows only save a wait. Without them the window asks as it did before, and the shell goes on. Nothing
            // is forgotten for it: that would begin a new age, with a screen for the window and the same error after it,
            // for as long as it lasts. The next try comes after the next screen.
            Err(error) => {
                static SAID: Once = Once::new();
                SAID.call_once(|| eprintln!("no rows ahead of time: {error}"));
                self.goes_ahead = false;
                return Ok(());
            }
        };
        match next {
            _ if self.ahead.age != age => self.stale = true, // the window has to hear of it first, with a screen
            Some(rows) => drop(window.give_rows(rows)),      // if it's gone, the next `poll` says so
            None => self.goes_ahead = false,
        }
        Ok(())
    }

    /// How long until the window may get some. None if it has them all, or something else goes on first. Under a flood
    /// they would be out of reach before anybody scrolls to them.
    fn wait_to_go_ahead(&self) -> Outcome<Option<Duration>> {
        let is_free = self.goes_ahead
            && !self.stale
            && self.search.is_none()
            && self.clients.iter().any(Client::takes_rows)
            && !self.mouse.scrolls(&self.terminal)?;
        Ok(is_free.then(|| QUIET.saturating_sub(self.printed.elapsed())))
    }
}

/// Sends an image to a window that doesn't have it. False if the program hasn't sent all of it yet.
fn give(window: &mut Client, terminal: &Terminal<'_>, image: u32, picture: u64) -> bool {
    let Ok(graphics) = terminal.kitty_graphics() else { return false };
    let Some(image) = graphics.image(image) else { return false };
    let Some((size, pixels)) = pixels(&image) else { return false };
    window.give(picture, size, &pixels).is_ok()
}

/// The size of an image, and its pixels with four bytes for each.
fn pixels<'g>(image: &'g Image<'_>) -> Option<([u32; 2], Cow<'g, [u8]>)> {
    let (size, data) = ([image.width().ok()?, image.height().ok()?], image.data().ok()??);
    let expected = size.iter().try_fold(4_usize, |all, side| all.checked_mul(usize::try_from(*side).ok()?))?;
    if expected > IMAGES {
        return None; // more than a window draws at once
    }
    let pixels: Cow<'_, [u8]> = match image.format().ok()? {
        ImageFormat::Rgba => data.into(),
        ImageFormat::Rgb => data.as_chunks().0.iter().flat_map(|[r, g, b]| [*r, *g, *b, 255]).collect(),
        ImageFormat::GrayAlpha => {
            data.as_chunks().0.iter().flat_map(|[level, a]| [*level, *level, *level, *a]).collect()
        }
        ImageFormat::Gray => data.iter().flat_map(|level| [*level, *level, *level, 255]).collect(),
        _ => return None,
    };
    (expected == pixels.len() && !pixels.is_empty()).then_some((size, pixels))
}

const fn vt([r, g, b]: Rgb) -> VtRgb {
    VtRgb { r, g, b }
}
