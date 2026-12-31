//! The shell, its terminal and the windows on it, in one thread that sleeps in `poll`
//! until one of them has something to say.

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
    path::Path,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use libghostty_vt::{
    Terminal,
    color::{PaletteIndex, Rgb as VtRgb},
    effect::{
        ClipboardMime, ClipboardWrite, ConformanceLevel, DesktopNotification, DeviceAttributeFeature, DeviceAttributes,
        DeviceType, OnBell, OnClipboardWrite, OnColorScheme, OnDesktopNotification, OnDeviceAttributes,
        OnProgramStatus, OnProgressReport, OnPtyWrite, OnReset, OnSemanticPrompt, OnSize, OnTitleChanged, OnXtversion,
        PrimaryDeviceAttributes, ProgramStatus, ProgramStatusKind, ProgramStatusState, ProgressReport, ProgressState,
        PromptKind, Replied, SecondaryDeviceAttributes, SemanticPrompt, SemanticPromptKind, TertiaryDeviceAttributes,
    },
    focus,
    grid_ref::TrackedGridRef,
    key::Encoder,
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
use sofya_panes::{files, own_program, shell};
use sofya_wire::{
    Colors, IMAGES, Key, Matches, Notice, Progress, Reply, Request, Rgb, Scroll, Scrolled, Size, State, Status,
};

use crate::{
    Outcome,
    client::{Client, Errand},
    conversation::Talk,
    draft::Draft,
    fit::Fit,
    hands::Hands,
    image_files::ImageFiles,
    kept::Kept,
    keys::{chooses, encode, gives, lets_go, takes_command, types},
    linger::{LINGER, Linger},
    marks,
    mouse::{self, Mouse},
    outgoing::{Given, Outgoing},
    screen::{GridChanges, GridReader},
    search::Search,
    stretch::stretch,
    turn::{Mark, Record, Report, Runs, Turn},
    watched::Watched,
    words::{self, Printed},
};

use taken::Taken;

/// The fastest a window is given frames: past this, nobody sees the difference.
const FRAME: Duration = Duration::from_millis(8);
/// A program that says "don't draw yet" and dies must not freeze the window.
const LONGEST_HOLD: Duration = Duration::from_secs(1);
/// A program that dies doesn't take back how far it was, and one that lives says it again.
const LONGEST_PROGRESS: Duration = Duration::from_secs(15);
/// What a program may ask to hear of from then on: the theme, the size and the focus.
const REPORTS: [Mode; 3] = [Mode::COLOR_SCHEME_REPORT, Mode::IN_BAND_RESIZE, Mode::FOCUS_EVENT];
/// Of a cell, in pixels, until a window says how large its own are.
const CELL: [u16; 2] = [8, 16];
/// What there's a description of on any machine.
const TERM: &str = "xterm-256color";
pub const SCROLLBACK_LINES: usize = 30_000;
/// How a shell says that there was nothing to run.
const NOT_FOUND: i32 = 127;
/// Undoes what a program that died may have left: a frame that never ends, part of the screen that
/// scrolls alone, colors, no cursor, `REPORTS`, and the mouse and the keys in its own terms, arrows and keypad included.
/// The cursor goes to the first cell, see `tidy`.
const TIDY: &str =
    "\x1b[?2026l\x1b[r\x1b[0m\x1b[?7;25h\x1b[?1;6;1000;1002;1003;1004;2004;2031;2048l\x1b>\x1b[=0u\x1b[>4;0m";
/// A program that printed something this long ago isn't in the middle of it.
const STILL: Duration = Duration::from_millis(5);
/// What a terminal, tmux or an editor tells the programs inside it about itself; one that ends in
/// `_` stands for all that start so. Sofya may be started from there, and none of it is true here:
/// tmux would refuse to start, taking itself for one inside another.
const OTHERS: [&str; 25] = [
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
    "MallocLargeCache", // what the window that started the server wants of it alone
    "OMXTERM_",
    files::NAME, // the same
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

/// Between the end of a shell and that of its pane. A Mac that's turned off ends the two programs a few
/// milliseconds apart, or more if it's busy, and nobody sees this wait.
const GRACE: Duration = Duration::from_secs(3);
/// Between the last key and the end of a shell, if it was that key that ended it.
const JUST_NOW: Duration = Duration::from_secs(2);
/// Between two tries at what the machine, or this program, had nothing left for.
const PAUSE: Duration = Duration::from_millis(100);
/// For a window to come, while nothing has begun: whoever starts a server for one connects again a moment later.
const LONGEST_WAIT: Duration = Duration::from_secs(5);

/// Until the shell ends, or the command does well, and the pane leaves the list. An error if it was made to end, or
/// never began: then it stays there, asleep, as when no window came. With a size it starts without one.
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
    // With a size it was opened by a command, for something else.
    session.talk = Talk::new(session.kept.list.conversation(session.kept.pane), comes && command.is_empty());
    while let Some(trouble) = session.play(listener, command, pts)? {
        match session.ask(listener, &trouble)? {
            Some(next) => pts = next,
            None => break,
        }
    }
    session.say_goodbye(command.is_empty());
    // A shell that ends with nobody at it may be the first of a machine that goes down, and its tab, which may be of another machine, would
    // close. So that one stays in sight until it leaves the list. Its windows hear nothing before that: they would find its server still
    // here, come back, and be sent away again, without end.
    let mut clients = vec![];
    if command.is_empty() && !session.is_ended_by_a_key() {
        clients = mem::take(&mut session.clients);
    } else if let Err(error) = session.kept.list.retire(session.kept.pane) {
        // While the clients are still here: they look at the list as soon as they hear that it's over.
        eprintln!("the window seems asleep until it goes: {error}");
    }
    drop(session);
    wait_for_the_end(listener);
    let removed = kept.list.remove(kept.pane);
    drop(clients); // they look at the list too
    Ok(removed?)
}

/// Whoever knocks hears that somebody is here, and nothing else: that's how the pane is known to be over, and how
/// who started a command that was done at once knows that it ran.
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

/// Nothing starts before there's a window, whose size is the program's from its first moment. None when nobody is there
/// that may be one, as after a link from another machine that was cut too soon: the pane would seem awake with no shell.
fn first_window(listener: &UnixListener, clients: &mut Vec<Client>) -> Outcome<Option<(Size, Colors)>> {
    let began = Instant::now(); // and not since the last one left, or whoever looks again and again would keep it here
    loop {
        let comes = clients.iter().any(Client::may_attach);
        let left = (!comes).then(|| LONGEST_WAIT.saturating_sub(began.elapsed()));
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
            // Only the first request: the session hears the others.
            match client.listen().and_then(|()| client.request()) {
                Ok(Some(Request::Attach { size, colors })) if found.is_none() => {
                    client.attached = Some(Instant::now());
                    clients.insert(0, client);
                    // There's no terminal with no cells, nor a shell with no terminal: a size that makes sense may still come.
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
                Err(_) => {} // it left
            }
        }
        if found.is_some() {
            return Ok(found);
        }
    }
}

/// Lets in whoever is at the door. False if there may be another, whom there's no file or memory for: `poll` would tell of them
/// at once, for as long as that is so.
fn welcome(listener: &UnixListener, clients: &mut Vec<Client>) -> bool {
    loop {
        match listener.accept() {
            Ok((stream, _)) => clients.extend(Client::new(stream)),
            Err(error) => return error.kind() == ErrorKind::WouldBlock,
        }
    }
}

fn sleep(waiting: &mut [PollFd<'_>], timeout: Option<Duration>) -> io::Result<()> {
    let timeout = timeout.map(|timeout| Timespec::try_from(timeout).unwrap_or_default());
    match poll(waiting, timeout.as_ref()) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        // The kernel has no memory for it now. As if nothing happened: a shell is worth another try.
        Err(Errno::AGAIN | Errno::NOMEM) => {
            thread::sleep(PAUSE);
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn program(command: &[OsString], kept: &Kept) -> Command {
    let mut program = match command {
        [] => marks::start(&shell(), &kept.list),
        [name, arguments @ ..] => Command::new(name).args(arguments),
    };
    program = program.env("SHELL", shell()); // for what asks that, where nothing had set it
    // An app opened from the desktop starts in /.
    if env::current_dir().is_ok_and(|dir| dir.parent().is_none())
        && let Some(home) = env::home_dir()
    {
        program = program.current_dir(home);
    }
    // Nor does it have a locale there, and without one programs take letters for bytes. Every Mac
    // has this one, and so do most of the machines that ssh tells it to.
    if cfg!(target_os = "macos") && env::var_os("LANG").is_none_or(|lang| lang.is_empty()) {
        program = program.env("LANG", "en_US.UTF-8");
    }
    // So that `sofya` is found when it's typed there. Whatever else has that name comes first.
    let own = own_program().ok().and_then(|own| Some(own.parent()?.to_owned()));
    if let Some(path) = env::var_os("PATH").zip(own).and_then(|(path, own)| with_folder(&path, &own)) {
        program = program.env("PATH", path);
    }
    for (name, _) in env::vars_os().filter(|(name, _)| is_of_another(name)) {
        program = program.env_remove(name);
    }
    program
        .env("TERM", TERM)
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "sofya")
        .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"))
        // For a `sofya` typed there, which may be of another build, with another list.
        .env("SOFYA_PANE", format!("%{}", kept.pane))
        .env("SOFYA_LIST", kept.list.state())
}

/// None if it's there already.
fn with_folder(path: &OsStr, folder: &Path) -> Option<OsString> {
    let mut folders: Vec<_> = env::split_paths(path).collect();
    if folders.iter().any(|one| one == folder) {
        return None;
    }
    folders.push(folder.into());
    env::join_paths(folders).ok()
}

/// Whether this variable is about the terminal that Sofya was started from.
fn is_of_another(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    OTHERS
        .iter()
        .any(|other| if other.ends_with('_') { name.starts_with(other.as_bytes()) } else { name == other.as_bytes() })
}

/// One of this size, which nobody waits for.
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

/// A thread that is about to wait for something, for `Session::watch`.
struct Waiter<T> {
    /// It closes with what that waits for. The PTY may not: what a shell left running still has it.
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

/// Where to ask its user something: a terminal, both ends of it, what they type there, and who waits for that.
fn terminal_to_ask_in<T: Send + 'static>(size: Size) -> Outcome<(Pty, Pts, File, Waiter<T>)> {
    let (pty, pts) = open_pty(size)?;
    let typed = File::from(pts.as_fd().try_clone_to_owned()?);
    Ok((pty, pts, typed, Waiter::new()?))
}

/// What `poll` found ready.
struct Ready {
    /// It has output, or its terminal is gone.
    shell: bool,
    /// The shell ended.
    over: bool,
    /// Someone is there.
    door: bool,
    /// Which can be read or written.
    clients: Vec<bool>,
}

/// The terminal's side effects: what it wants done, until it is, and what it asks about its window.
struct Effects {
    size: Size,
    scheme: ColorScheme,
    /// For the program: answers to its questions (where is the cursor? who are you?), and pastes.
    say: Vec<u8>,
    /// Programs may write to the clipboard. Nobody answers one that wants to read it.
    copy: Option<String>,
    /// It rang, however many times, since a window last heard of it.
    rang: bool,
    /// The last thing it had to tell its user since then.
    notice: Option<Notice>,
    /// The progress that the program last reported, and when.
    progress: Option<(Progress, Instant)>,
    /// The last title that somebody gave outside of the alternate screen.
    title: Vec<u8>,
    /// What the shell and the program said of what they do.
    told: Vec<Told>,
}

enum Told {
    Mark(Mark),
    /// And the name of the program.
    Report(Report, String),
    /// Of a report, by its id, and of its parts.
    Clear(String),
    /// The shell makes something else of a `!` in what is typed at this prompt.
    Expands,
    /// The shell will mark nothing.
    Silent,
    /// Somebody who came by an ssh asks for the window: see `Reply::Asks`. With what they're known by.
    Asks(String),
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

impl OnTitleChanged for Effects {
    fn on_title_changed(&mut self, terminal: &Terminal<'_>) {
        if let (Ok(Screen::Primary), Ok(title)) = (terminal.active_screen(), terminal.title()) {
            title.clone_into(&mut self.title);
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
    /// What answers inside is Ghostty's, and programs know what that one can do: tmux lets links, progress
    /// and whole frames through, and the ones that show images dare to. Ours alone, they take for a
    /// terminal that can do nothing. `TERM_PROGRAM` tells the two apart.
    fn on_xtversion<'t>(&mut self, _: &'t Terminal<'_>) -> Option<&'t [u8]> {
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
    /// As Ghostty. What the library says by itself leaves out that programs may copy, and some, as
    /// tmux, only do it where they're told so.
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
        // An empty one asks to clear the clipboard, which has more in it than the program knows.
        if let Some(text) = text.filter(|text| !text.data.is_empty()) {
            self.copy = Some(String::from_utf8_lossy(text.data).into_owned());
        }
        write.reply(Ok(())).finish()
    }
}

/// Whether no process of this group is left.
fn is_gone(group: Pid) -> bool {
    test_kill_process_group(group) == Err(Errno::SRCH)
}

/// Of a report that's on, or of what else a program took.
#[derive(Clone, Copy)]
struct Asker {
    /// The process group that was in front when it was asked for.
    group: Pid,
    /// The one in front before it: the shell that started it, which may run inside another.
    before: Option<Pid>,
}

/// What our own `zshenv` and `bashenv` say, as the end of a report that nobody made: that a `!` means something at this
/// prompt, that it's the prompt for the rest of a line, which the terminal takes for any other, and that the shell can't
/// be told to mark its commands.
const EXPANDS: &str = "sofya/expands";
const REST: &str = "sofya/rest";
const SILENT: &str = "sofya/silent";
/// What `sofya` says at the end of an ssh, before what it's known by there: see `come.rs`, of the commands.
const COME: &str = "sofya/come/";

/// Who types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Giver {
    /// Who has it in a window, by hand.
    Window,
    Command,
}

/// What somebody types by hand, up to its Enter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Line {
    #[default]
    None,
    /// It's still there after the program that runs, for the shell.
    Begun,
    /// It was for the program that runs, letter by letter.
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
    /// Since when the next of it waits for the program.
    waits_since: Option<Instant>,
    turn: Turn,
    hands: Hands,
    /// When a window last showed it, if one did.
    shown: Option<Instant>,
    /// When something was last printed.
    printed: Instant,
    /// The same, for people: the other clock stands still while a computer sleeps. Nothing is decided by it.
    printed_at: SystemTime,
    /// Where the last Enter was.
    given: Option<TrackedGridRef<'static>>,
    output: Printed,
    /// The same, of the command before that one.
    before: Printed,
    /// The line that somebody has begun in the window that shows this.
    line: Line,
    draft: Draft,
    /// A command typed something that no Enter gave yet.
    has_text: bool,
    /// The shell would make something else of a `!` that is typed now.
    expands: bool,
    /// Since when there's a prompt, and whether the shell there tells pastes apart, once it reads.
    prompt: Instant,
    pastes: bool,
    /// The file of the terminal.
    tty: String,
    /// When to look again at what the clients wait for.
    next_look: Option<Instant>,
    next_details: Instant,
    /// Since when it's as it is, by both clocks: that of the machine may be set meanwhile, and an instant is told to nobody.
    so: (Instant, u64),
    image_files: ImageFiles,
    linger: Linger,
    /// Spent on output since the last frame.
    parsing: Duration,
    /// Something changed since the last frame.
    stale: bool,
    held_since: Option<Instant>,
    fit: Fit,
    /// The process group of the shell, or of the command that runs instead.
    leader: Option<Pid>,
    /// The one in front when something was last printed, and the one before it, past those that had ended.
    fronts: [Option<Pid>; 2],
    /// Who asked for each of `REPORTS` that's on, but for the leader and those it's too late to know.
    askers: [Option<Asker>; REPORTS.len()],
    taken: Taken,
    next_frame: Instant,
    next_tick: Instant,
    /// For what moves in the images: when that began, and since then, when the next picture of it is due.
    born: Instant,
    next_picture: Option<Duration>,
    /// While the window looks for something.
    search: Option<Search>,
    /// The last one ended because of that.
    too_many: bool,
    /// Until when nobody is let in: there was nothing left for one more.
    shut_until: Option<Instant>,
    /// For those who don't look.
    watched: Watched,
    talk: Talk,
    /// When somebody typed here last, or a command did.
    typed_at: Instant,
    /// Whether another program than the shell was in front, when one last was.
    is_busy: bool,
    kept: &'a mut Kept,
}

impl<'a> Session<'a> {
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
        // Only this tells it how large a cell is, and so where an image goes.
        terminal.resize(size.cols, size.rows, size.cell[0].into(), size.cell[1].into())?;
        // Whichever limit comes first wins, and the default one for bytes holds a few hundred lines.
        terminal.set_scrollback_max_bytes(Some(usize::MAX))?;
        terminal.set_scrollback_max_lines(SCROLLBACK_LINES)?;
        terminal.set_terminfo_name(TERM.as_bytes())?;
        // From wherever Ghostty takes them too. A program that shows a file only names it, and waits for
        // an answer; `image_files` says which files.
        terminal.set_kitty_image_storage_limit(Some(IMAGES as u64))?.allow_kitty_image_from_shared_mem(true)?;
        terminal.set_default_mode(Mode::GRAPHEME_CLUSTER, true)?;
        terminal.enable_default_cursor_blink(true)?;
        terminal.vt_write(b"\x1b[0 q"); // the default takes effect when the cursor is reset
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
            encoder: Encoder::new()?,
            mouse: Mouse::new()?,
            size,
            clients,
            outgoing: Outgoing::default(),
            waits_since: None,
            turn: Turn::new(runs, now),
            hands: Hands::default(),
            shown: None,
            printed: now,
            printed_at: SystemTime::now(),
            given: None,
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
            linger: Linger::default(),
            parsing: Duration::ZERO,
            stale: true,
            held_since: None,
            fit: Fit::default(),
            leader: None,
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
            typed_at: now,
            is_busy: false,
            talk: Talk::default(),
            kept,
        };
        if let Some(colors) = colors {
            session.paint(colors)?;
        }
        Ok(session)
    }

    /// Runs the command until it ends, and returns what went wrong. A shell ends however it likes.
    fn play(&mut self, listener: &UnixListener, command: &[OsString], pts: Pts) -> Outcome<Option<String>> {
        let program_name = command.first().cloned().unwrap_or_else(shell);
        let name = program_name.display();
        self.tty = tty_name(&pts);
        // Whoever waits for it comes first: with nothing left to wait with, a shell that began would end with this server.
        let started = Waiter::new().map_err(Into::into).and_then(|waiter| {
            let child = files::as_before(|| program(command, self.kept).spawn(pts))?;
            Ok::<_, Box<dyn Error>>((waiter, child))
        });
        let (waiter, mut child) = match started {
            Ok(started) => started,
            Err(error) if command.is_empty() => {
                // Or the window would only see that it's over, as when a shell ends well.
                let reason = format!("{name} didn't start: {error}");
                for client in &mut self.clients {
                    let _ = client.tell(&Reply::Refused(reason.clone())); // it may have left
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
            // Not its own idea, nor its user's: this is also how a Mac that's turned off ends it.
            None if command.is_empty() => Err(format!("{name} was ended by {status}").into()),
            None => Ok(Some(format!("{name} was ended by {status}"))),
            Some(0) => Ok(None),
            Some(_) if command.is_empty() => Ok(None),
            Some(code) => Ok(Some(format!("{name} ended with status {code}"))),
        }
    }

    /// Leaves on the screen what the command said, with what happened to it, and waits for its user
    /// to want it again or to be done with it. A tab that closed by itself would take the reason
    /// along, and a Mac that just started may have no network yet for an ssh. Returns where to run it.
    fn ask(&mut self, listener: &UnixListener, trouble: &str) -> Outcome<Option<Pts>> {
        // Without a terminal nobody could answer, and all that's on the screen would go with this.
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
        (self.askers, self.taken) = ([None; REPORTS.len()], Taken::default()); // they were on the other one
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
        // The PTY itself makes a line of what is typed until Enter, and an end of Control D.
        let next =
            self.watch(listener, waiter, move || matches!(typed.read(&mut [0; 1024]), Ok(1..)).then_some(pts))?;
        if next.is_some() {
            self.turn.restart(Instant::now());
        }
        Ok(next)
    }

    /// Serves the windows until this returns, which it does on a thread of its own.
    fn watch<T: Send + 'static>(
        &mut self,
        listener: &UnixListener,
        Waiter { over, waits, thread }: Waiter<T>,
        wait: impl FnOnce() -> T + Send + 'static,
    ) -> Outcome<T> {
        let _ = waits.send(Box::new(wait)); // it's there until it has one
        self.run(listener, &over)?;
        thread.join().ok().flatten().ok_or_else(|| "the shell could not be waited for".into())
    }

    /// Until the shell ends, or closes its terminal.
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
            self.give_back(None)?; // of a program whose last child took a moment longer, too
            self.drag_on()?;
            self.forget_progress()?;
            self.grant()?;
            // What was typed goes first: who waits for a turn gets it once nothing else is on its way.
            self.write()?;
            self.offer()?;
            self.attend()?;
            self.write()?;
            self.refit()?;
            self.animate()?;
            self.search();
            self.show()?;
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

    /// How long until a window may be shown what changed.
    fn wait_for_frame(&self) -> Duration {
        let now = Instant::now();
        let held = self.held_since.map_or(Duration::ZERO, |since| LONGEST_HOLD.saturating_sub(now - since));
        held.max(self.next_frame.saturating_duration_since(now))
    }

    /// Reads what the shell printed, for at most one frame. False when it's gone.
    fn listen(&mut self, buffer: &mut [u8]) -> Outcome<bool> {
        // Before the shell's next words: it may ask for the same reports in them.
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
                    let mut bytes = &*words;
                    while !bytes.is_empty() {
                        bytes = self.image_files.write(&mut self.terminal, bytes)?;
                        self.hear(arrived)?;
                    }
                    self.bring_title_back()?;
                    self.drop_images()?;
                    last = Instant::now();
                    (self.printed, self.printed_at) = (last, SystemTime::now());
                    self.parsing += last - arrived;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    self.taken.is_all_read = true;
                    if mem::replace(&mut is_even_again, self.is_even_again()) {
                        self.taken.is_uneven = false; // there was nothing more from before that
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
                // Linux says EIO, not end of file, when the last program closes the PTY.
                Err(error) if error.raw_os_error() == Some(Errno::IO.raw_os_error()) => return Ok(false),
                Err(error) => return Err(error.into()),
            }
            self.stale = true;
            self.fit.print();
            self.watched.printed |= !self.is_shown();
            self.watched.stir();
            if started.elapsed() > FRAME {
                break;
            }
        }
        let held = self.terminal.mode(Mode::SYNC_OUTPUT)?;
        self.held_since = held.then(|| self.held_since.unwrap_or(started));
        self.own_words();
        self.note_askers()?;
        self.note_taken()?;
        Ok(true)
    }

    /// A title that a program gave in the alternate screen ends with it, and the one from before is back. Many
    /// shells give none, and would go by that of a tmux that ended. Ghostty leaves it there, and does nothing about
    /// the title stack (XTWINOPS 22 and 23) either, which programs use at the same moments for the same end.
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

    /// Lets go of what a program drew on the alternate screen, once that's left: who goes there again by the same way finds it
    /// empty, so nobody would see it any more. The terminal keeps it until then, as Ghostty does, which may be never.
    fn drop_images(&mut self) -> Outcome<()> {
        let is_over = self.image_files.on_alternate && self.terminal.active_screen()? == Screen::Primary;
        if is_over && self.terminal.is_vt_ground()? {
            self.image_files.on_alternate = false;
            // There and back in the one way that erases nothing and leaves the saved cursor alone.
            self.terminal.vt_write(b"\x1b[?47h\x1b_Ga=d,d=A,q=2\x1b\\\x1b[?47l");
        }
        Ok(())
    }

    /// The process group in front, if any of it is left. Remembers the one before it.
    fn front(&mut self) -> Option<Pid> {
        let front = tcgetpgrp(&self.pty).ok().filter(|front| !is_gone(*front));
        if front != self.fronts[0] {
            let [last, before] = self.fronts;
            self.fronts = [front, last.filter(|last| !is_gone(*last)).or(before)];
        }
        if front.is_some() {
            self.is_busy = front != self.leader;
        }
        front
    }

    /// Whether nothing of this group runs. The one in front does, and there's no need to look at each of its processes.
    fn has_ended(&self, group: Pid) -> bool {
        let is_front = || tcgetpgrp(&self.pty) == Ok(group);
        is_gone(group) || !is_front() && sofya_kernel::all_ended(group.as_raw_nonzero().get().unsigned_abs())
    }

    /// Turns off each report whose program is gone, if a shell is back in front: it would take it for
    /// something typed. Any other program there may have asked too, which nothing tells, and keeps it.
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

    /// The program in front after this one, unless it's a shell that got its terminal back.
    fn heir(&mut self, gone: Asker) -> Option<Asker> {
        let front = self.front().filter(|front| ![self.leader, gone.before].contains(&Some(*front)));
        front.map(|group| Asker { group, before: self.fronts[1] })
    }

    /// Writes down who asked for each report that's on. Never the leader: a shell may ask for itself, as
    /// fish does at each prompt, but what it seems to ask for may also be from a program that died at once.
    /// So that stays on, and ends with the next program.
    fn note_askers(&mut self) -> Outcome<()> {
        let mut asks = false;
        for (mode, slot) in REPORTS.into_iter().zip(&mut self.askers) {
            if self.terminal.mode(mode)? {
                asks |= slot.is_none();
            } else {
                *slot = None;
            }
        }
        // This runs for each thing that a program prints, and to ask then who it is slows a film down.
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

    /// This one in front, unless it's the leader. One that's gone counts while nobody took its place: it asked, and died
    /// before this.
    fn asker(&mut self, front: Option<Pid>) -> Option<Asker> {
        if front != self.fronts[0] {
            self.front();
        }
        front.filter(|_| front != self.leader).map(|group| Asker { group, before: self.fronts[1] })
    }

    /// Hears the clients that stirred, and forgets the ones that left.
    fn serve(&mut self, stirred: &[bool]) {
        self.note_shown(); // a window may be about to leave
        // Someone who just came in isn't among those `poll` told about.
        let stirred = stirred.iter().copied().chain(iter::repeat(false));
        for (mut client, stirred) in mem::take(&mut self.clients).into_iter().zip(stirred) {
            if stirred || mem::take(&mut client.is_back) {
                // It fails when the window has left, and what it said before that still counts.
                let _ = client.flush();
                let watched = client.watches;
                let mut heard = client.listen().and_then(|()| client.request());
                while let Ok(Some(request)) = heard {
                    // What a window got wrong is no reason to lose the shell.
                    if let Err(error) = self.answer(&mut client, request) {
                        eprintln!("a request failed: {error}");
                    }
                    heard = client.request();
                }
                if client.watches && !watched {
                    self.watched.stir(); // a program may have begun since the last look, and printed nothing
                }
                if heard.is_err() {
                    if client.attached.is_some() {
                        self.watched.stir(); // nobody sees it any more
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
            Request::Hello(_) | Request::Seen => {} // the client knew what to do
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
                // A program that tells pastes apart waits for its user, and the terminal takes out
                // the codes that would say that the paste is over.
                let sure = self.terminal.mode(Mode::BRACKETED_PASTE)?;
                if !self.paste(&text, sure, Giver::Window)? {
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
            Request::Type(typing) => client.errand = Some(Errand::Type(typing, Instant::now())),
            Request::Wait(until) => client.errand = Some(Errand::Wait(until, Instant::now())),
            Request::Capture(wanted) => {
                let captured = self.capture(&wanted, client)?;
                if client.tell(&captured).is_err() {
                    // Or whoever asked would wait for it.
                    client.tell(&Reply::Failed("there's more of it than fits in a message, 64 MB".into()))?;
                }
            }
            Request::Follow => client.follows = true,
        }
        Ok(())
    }

    fn attach(&mut self, client: &mut Client, size: Size, colors: &Colors) -> Outcome<()> {
        client.attached = Some(Instant::now());
        client.fresh = true;
        (self.watched.printed, self.watched.rang) = (false, false);
        self.watched.stir();
        self.mouse = Mouse::new()?; // the window before may have left with a button down
        (self.search, self.too_many) = (None, false); // that was its business
        self.paint(colors)?;
        self.resize(size)
    }

    fn focus(&mut self, focused: bool) -> Outcome<()> {
        if self.terminal.mode(Mode::FOCUS_EVENT)? {
            let event = if focused { focus::Event::Gained } else { focus::Event::Lost };
            let mut buffer = [0; 8];
            let length = event.encode(&mut buffer)?;
            self.outgoing.push(buffer.get(..length).unwrap_or_default());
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
            self.outgoing.then(Given::Choice);
        }
        if gives || lets_go(key) {
            (self.line, self.has_text) = (Line::None, false);
            if who == Giver::Window {
                self.move_on();
            }
        } else if types && who == Giver::Window && !self.begins_nothing(key) {
            self.begin_line();
        }
        if types { self.typed() } else { Ok(()) }
    }

    /// The same characters as if each was typed.
    fn write_text(&mut self, text: &str, who: Giver) -> Outcome<()> {
        if who == Giver::Window {
            self.touch_offer(text.as_bytes());
        }
        self.outgoing.push(text.as_bytes());
        self.follow_text(text, false, who)?;
        self.typed()
    }

    /// Writes it as a paste, without control codes. False if it holds a line break and nobody is
    /// `sure`: then nothing is written.
    fn paste(&mut self, text: &str, sure: bool, who: Giver) -> Outcome<bool> {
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
        // Now, and not with the answers of the terminal, or a key would come before it.
        let say = mem::take(&mut self.terminal.effect_handler_mut::<Effects>()?.say);
        self.outgoing.push(&say);
        self.follow_text(text, self.terminal.mode(Mode::BRACKETED_PASTE)?, who)?;
        self.typed()?;
        Ok(true)
    }

    /// Text gives something to do too, when it has a line break and goes as if it was typed.
    fn follow_text(&mut self, text: &str, whole: bool, who: Giver) -> Outcome<()> {
        let gives = !whole && text.contains(['\r', '\n']);
        let enter = Given::Enter { has_text: self.has_text, by_hand: who == Giver::Window };
        self.outgoing.then(if gives { enter } else { Given::Choice });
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

    /// As Ghostty does: all of it at a prompt, which the shell then draws again, and otherwise what's
    /// above the cursor. A program that has the whole screen is left alone, and so is one that's in
    /// the middle of a sequence, whose rest would show as text.
    fn clear(&mut self) -> Outcome<()> {
        if self.terminal.mode(Mode::ALT_SCREEN_SAVE)? || !self.terminal.is_vt_ground()? {
            return Ok(());
        }
        self.terminal.set_selection(None)?;
        self.terminal.vt_write(b"\x1b_Ga=d,d=A,q=2\x1b\\"); // every image, wherever it is
        if self.terminal.is_cursor_at_prompt()? {
            self.terminal.vt_write(b"\x1b[2J\x1b[3J"); // the first may put lines where the second looks
            self.outgoing.push(b"\x0c");
        } else {
            let (above, column) = (self.terminal.cursor_y()?, self.terminal.cursor_x()? + 1);
            let lift = if above == 0 { String::new() } else { format!("\x1b[H\x1b[{above}M\x1b[1;{column}H") };
            self.terminal.vt_write(format!("\x1b[3J{lift}").as_bytes());
        }
        self.stale = true;
        Ok(())
    }

    /// Whether what was typed last is what ended the shell: soon after it, with no prompt in between, and with nothing else in front. A
    /// `reboot` gives a prompt, or is there until the machine takes both.
    fn is_ended_by_a_key(&self) -> bool {
        self.typed_at > self.prompt && self.typed_at.elapsed() < JUST_NOW && !self.is_busy
    }

    /// Whoever types looks at the prompt, and is done with the selection. Often neither changes a thing,
    /// and a frame for nothing would hold back the next one, with the letter that was typed.
    fn typed(&mut self) -> Outcome<()> {
        self.typed_at = Instant::now();
        self.front(); // it has yet to run what this tells it to, and may be gone by the next look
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

    /// Scrolls while a selection is held past the edge.
    fn drag_on(&mut self) -> Outcome<()> {
        if self.mouse.scrolls(&self.terminal)? && Instant::now() >= self.next_tick {
            self.mouse.tick(&self.terminal, self.size)?;
            self.next_tick = Instant::now() + mouse::TICK;
            self.stale = true;
        }
        Ok(())
    }

    /// Moves the images that move, while somebody looks, and no faster than frames go.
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

    /// Looks on. What the shell printed since then is seen with the next frame.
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

    /// Nothing that goes wrong with it is worth a shell.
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

    /// Does what the terminal wants done. With no window there's nobody to copy, ring or tell for,
    /// and the next one doesn't hear of what's long past.
    fn grant(&mut self) -> Outcome<()> {
        let effects = self.terminal.effect_handler_mut::<Effects>()?;
        self.outgoing.push(&mem::take(&mut effects.say));
        let copy = effects.copy.take();
        if let Some(window) = self.clients.iter_mut().find(|client| client.attached.is_some()) {
            if let Some(text) = copy {
                let _ = window.tell(&Reply::Clipboard(text)); // if it's gone, the next `poll` says so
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

    /// Tells those who watch how the shell is, if that changed. When no window shows it, they also hear it
    /// ring, and what it has to say.
    fn tell_watchers(&mut self) -> Outcome<()> {
        if self.watched.is_due() || self.talk.wait().is_some_and(|wait| wait.is_zero()) {
            let title = String::from_utf8_lossy(self.terminal.title()?).into_owned();
            let shown = self.is_shown();
            self.front(); // which may be another since the last thing that was printed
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
        // At once, as the frame that shows it, and not at the pace of the rest: what a key is for depends on it.
        let alternate = self.terminal.active_screen()? == Screen::Alternate;
        // The same: whoever looks for a window that nobody has may take this one.
        self.watched.status.shown = self.is_shown();
        for client in self.clients.iter_mut().filter(|client| client.watches) {
            client.inform_of_alternate(alternate);
            client.inform(&self.watched.status, self.watched.front);
        }
        self.kept.write();
        Ok(())
    }

    /// One with no cells is none.
    fn resize(&mut self, size: Size) -> Outcome<()> {
        if size.cols == 0 || size.rows == 0 {
            return Ok(());
        }
        self.fit.ask(size);
        self.refit()
    }

    /// The shell is about to get the end of a line. A size that came before it goes first, or the line would run with the old one.
    fn end_line(&mut self) -> Outcome<()> {
        self.fit.settle();
        self.refit()?;
        self.fit.enter(Instant::now());
        Ok(())
    }

    /// Takes the size that it's to have, unless the shell has something to do first: see `fit.rs`.
    fn refit(&mut self) -> Outcome<()> {
        let (at_prompt, now) = (self.terminal.is_cursor_at_prompt()?, Instant::now());
        let Some(size) = self.fit.take(at_prompt, now) else { return Ok(()) };
        if at_prompt && [size.cols, size.rows] != [self.size.cols, self.size.rows] {
            self.fit.change(now);
        }
        self.size = size;
        self.terminal.effect_handler_mut::<Effects>()?.size = size;
        self.pty.resize(pty_size(size))?;
        self.terminal.resize(size.cols, size.rows, size.cell[0].into(), size.cell[1].into())?;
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

    /// Sends the window what changed, if it's time and it took the last one.
    fn show(&mut self) -> Outcome<()> {
        if !self.stale || !self.wait_for_frame().is_zero() || !self.clients.iter().any(Client::ready) {
            return Ok(());
        }
        let matches = self.matches();
        let scrolled = self.scrolled()?;
        let Some(window) = self.clients.iter_mut().find(|client| client.ready()) else { return Ok(()) };
        let GridChanges { mut screen, images } = self.reader.read(&self.terminal, self.size.cell, window.fresh)?;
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
        window.inform_of_scroll(scrolled); // before the screen, to be painted with it
        // If it's gone, the next `poll` says so.
        let _ = window.show(screen);
        // With the frame, and so never faster than the window takes them.
        if mem::take(&mut effects.rang) {
            let _ = window.tell(&Reply::Bell);
        }
        if let Some(notice) = effects.notice.take() {
            let _ = window.tell(&Reply::Notice(notice));
        }
        Ok(())
    }
}

/// Sends an image to a window that doesn't have it. False if there's nothing to show yet: the program
/// may still be sending it.
fn give(window: &mut Client, terminal: &Terminal<'_>, image: u32, picture: u64) -> bool {
    let Ok(graphics) = terminal.kitty_graphics() else { return false };
    let Some(image) = graphics.image(image) else { return false };
    let Some((size, pixels)) = pixels(&image) else { return false };
    window.give(picture, size, &pixels).is_ok() // if it's gone, the next `poll` says so
}

/// How large an image is, and its pixels, with four bytes for each.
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
