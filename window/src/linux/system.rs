//! Everything about the app and its windows that is specific to a Linux desktop with Wayland. `../system.rs` has the
//! same names for a Mac.

#[path = "canvas.rs"]
mod canvas;
#[path = "desktop.rs"]
mod desktop;
#[path = "grip.rs"]
mod grip;
#[path = "pieces.rs"]
mod pieces;
#[path = "recorded.rs"]
mod recorded;
#[path = "scheme.rs"]
mod scheme;

use std::{
    ffi::OsString,
    fs,
    io::{self, IsTerminal as _},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Output, Stdio},
    sync::{
        Arc, LazyLock, Mutex, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc::{SendError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use sofya_panes::replace;
use sofya_wayland::{Desktop, Dropped, Place};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event_loop::{ActiveEventLoop, EventLoop},
    platform::{
        startup_notify::{
            EventLoopExtStartupNotify as _, WindowAttributesExtStartupNotify as _, reset_activation_token_env,
        },
        wayland::{EventLoopBuilderExtWayland as _, WindowAttributesExtWayland as _},
    },
    window::{ActivationToken, Theme, Window, WindowAttributes},
};

pub use canvas::{Canvas, FORMAT, Fate};
pub use desktop::{desktop_ends, notify, show_count, untouched, when_clicked, when_it_wakes};
pub use grip::Grip;
use pieces::listed;
pub use pieces::{Piece, typed};
pub use recorded::recorded;

use crate::{
    Outcome,
    keys::Shortcut,
    open::Target,
    painter::{Gpu, Mark},
    reserve, settings, signs,
    tab::AppEvent,
};

pub const MACHINE: &str = "this computer";
/// Whether a window opens with its title bar. Here the desktop's bar moves the window, and its edges resize it.
pub const BAR: bool = true;
/// The same for the first window of somebody who never had one.
pub const FIRST_BAR: bool = BAR;
/// The id of the app, which is also the name of its desktop file.
const APP: &str = "io.github.luizomf.sofya-term";

/// A question to ask before the app quits. It returns whether the app may.
pub type Question = Box<dyn FnOnce() -> bool + Send>;

/// Set once, for as long as the app runs.
static DESKTOP: OnceLock<Desktop> = OnceLock::new();

/// How long a window may stand still without anybody noticing.
const SOON: Duration = Duration::from_millis(50);

/// The variable with the token that lets a window of a program come to the front, which the desktop sets when it starts
/// one.
const WORD: &str = "XDG_ACTIVATION_TOKEN";

/// The last token, until a window uses it.
static GIVEN: Mutex<Option<String>> = Mutex::new(None);

fn note_word(word: Option<String>) {
    *GIVEN.lock().unwrap_or_else(PoisonError::into_inner) = word.filter(|word| !word.is_empty());
}

fn take_word() -> Option<String> {
    GIVEN.lock().unwrap_or_else(PoisonError::into_inner).take()
}

pub fn event_loop() -> Outcome<EventLoop<AppEvent>> {
    let made = EventLoop::with_user_event().with_wayland().build();
    // The original error begins with a place in winit's source.
    made.map_err(|_| {
        "no desktop on Wayland answers here, and a window needs one. In a terminal, sofya a shows your windows".into()
    })
}

/// Called before the first window opens.
pub fn begin(events: &ActiveEventLoop) {
    if let Some(desktop) = Desktop::new(events.owned_display_handle()) {
        let _ = DESKTOP.set(desktop); // it can only be set already
    }
    note_word(events.read_token_from_env().map(ActivationToken::into_raw));
    reset_activation_token_env(); // or every program in a shell would inherit it
}

pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    let attributes = attributes.with_name(APP, "").with_decorations(BAR);
    match take_word() {
        Some(word) => attributes.with_activation_token(ActivationToken::from_raw(word)),
        None => attributes,
    }
}

/// Nobody hears `click`: see `show_pin`.
pub fn dress_new(
    window: &Window,
    take_drop: impl Fn(Vec<Piece>, [f64; 2]) + Send + 'static,
    click: impl Fn(Shortcut) + 'static,
) {
    drop(click);
    let take = move |dropped, at| {
        let pieces = match dropped {
            Dropped::Addresses(list) => listed(&list),
            Dropped::Text(text) => vec![Piece::Text(text)],
            Dropped::Nothing => vec![],
        };
        take_drop(pieces, at);
    };
    if let Some(desktop) = DESKTOP.get() {
        desktop.take_drops(window, take);
    }
    dress(window);
}

/// Called after all windows have drawn, before winit sends that to the compositor.
pub fn catch_up() {
    if let Some(desktop) = DESKTOP.get() {
        desktop.catch_up();
    }
}

/// Brings the window to the front, if the desktop allows it: after a click on a notification, when the app was opened
/// again, or from another window of the app.
pub fn raise(window: &Window) {
    if let Some(desktop) = DESKTOP.get() {
        desktop.raise(window, take_word());
    }
}

/// The app was started again with these variables, to open a tab. The token in them is for that tab.
pub fn note_start(environment: &mut Vec<(OsString, OsString)>) {
    let words = environment.extract_if(.., |(name, _)| name == WORD || name == "DESKTOP_STARTUP_ID");
    note_word(words.filter(|(name, _)| name == WORD).last().and_then(|(_, word)| word.into_string().ok()));
}

/// Gives the title bar the colors of the settings. On a desktop that draws none, such as GNOME, winit does, and only
/// has a light and a dark one.
pub fn dress(window: &Window) {
    let (state, settings) = (sofya_panes::state(), settings::now());
    let colors = &settings.theme.colors;
    window.set_theme(Some(if scheme::is_light(colors) { Theme::Light } else { Theme::Dark }));
    let scheme = state.and_then(|state| scheme::keep(&state, colors));
    match scheme {
        Ok(scheme) => DESKTOP.get().into_iter().for_each(|desktop| desktop.color_bar(window, &scheme)),
        Err(error) => eprintln!("the title bar keeps the colors of the desktop: {error}"),
    }
}

pub fn stop_composing(window: &Window) {
    window.set_ime_allowed(false);
    window.set_ime_allowed(true);
}

/// Only a Mac has a button for the panel in its title bar. Here the desktop draws the bar, or winit does where the
/// desktop draws none, and neither takes a button from an app.
pub const fn show_pin(_: &Window, _: bool) {}

pub fn set_bar(window: &Window, shows: bool) -> bool {
    window.set_decorations(shows);
    true
}

pub fn double_click_bar(window: &Window) {
    window.set_maximized(!window.is_maximized());
}

/// Desktops have a key of their own for this.
pub const fn pick_emoji() {}

/// What finds a GPU, with Vulkan. There's only one for the whole app, since the loader crashes if a thread drops one
/// while another creates one.
pub fn instance() -> wgpu::Instance {
    static ONE: LazyLock<wgpu::Instance> =
        LazyLock::new(|| wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle()));
    ONE.clone()
}

pub fn canvas(window: &Arc<Window>, gpu: &Gpu) -> Option<Canvas> {
    Canvas::new(window, gpu)
}

/// Whether the system turns what turns. Here each step is painted.
pub const TURNS: bool = false;

/// When to paint these again.
pub fn turn(_: &mut Canvas, marks: &[Mark]) -> Option<Instant> {
    (!marks.is_empty()).then(signs::next_turn)
}

/// The size of the window, without the desktop's frame. Only the desktop knows its place.
#[expect(clippy::unnecessary_wraps, reason = "a Mac may not say")]
pub fn area(window: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    Some((PhysicalPosition::default(), window.inner_size()))
}

/// None, since the desktop chooses the place of each window.
pub const fn room(_: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    None
}

/// The files in the clipboard, or its text.
pub fn copied() -> Vec<Piece> {
    let Some(desktop) = DESKTOP.get() else { return vec![] };
    let files = desktop.addresses().map(|list| listed(&list));
    // The address of a page may come with a text that says more.
    let files = files.filter(|files| !files.is_empty() && files.iter().all(|piece| matches!(piece, Piece::File(_))));
    files.or_else(|| Some(vec![Piece::Text(desktop.text(Place::Clipboard)?)])).unwrap_or_default()
}

/// The picture in the clipboard, as a PNG.
pub fn copied_picture() -> Option<Vec<u8>> {
    DESKTOP.get()?.picture()
}

pub fn copy(text: &str) -> bool {
    DESKTOP.get().map(|desktop| desktop.keep(Place::Clipboard, text)).is_some()
}

/// Whether scrolling has to go on by itself after a touchpad.
pub const GLIDES: bool = true;

/// Whether the middle button pastes the last selection in any program.
pub const PASTES_SELECTED: bool = true;

/// The last selection of any program.
pub fn selected() -> Option<String> {
    DESKTOP.get()?.text(Place::Selected)
}

pub fn select(text: &str) {
    if let Some(desktop) = DESKTOP.get() {
        desktop.keep(Place::Selected, text);
    }
}

/// Does nothing: no desktop asks, and it only closes the windows. See `desktop_ends`.
pub fn ask_first(_: fn() -> Option<Question>) -> bool {
    true
}

/// Finds this out on a thread, and passes the answer to `tell`. If the windows waited, the desktop would think that the
/// program hangs.
pub fn answer<T>(question: impl FnOnce() -> T + Send + 'static, tell: impl FnOnce(T) + Send + 'static) {
    thread::spawn(move || tell(question()));
}

/// Returns the answer if it comes quickly, which it usually does, so that it's there before the user does something
/// else. Otherwise returns None, and `tell` gets it later.
pub fn soon<T: Send + 'static>(
    question: impl FnOnce() -> T + Send + 'static,
    tell: impl FnOnce(T) + Send + 'static,
) -> Option<T> {
    let (give, come) = sync_channel(0); // without a buffer, an answer that nobody takes comes back
    thread::spawn(move || {
        if let Err(SendError(answer)) = give.send(question()) {
            tell(answer);
        }
    });
    come.recv_timeout(SOON).ok()
}

/// Whether the user asked for less motion. Each desktop stores that elsewhere, so this doesn't look.
pub const fn is_still() -> bool {
    false
}

/// A desktop starts another app, which finds the socket of this one and asks it for a tab.
pub fn when_opened_again(_: impl Fn() + Send + Sync + 'static) -> bool {
    false
}

/// Without a window there's no keyboard either.
pub fn watch_keys(_: impl Fn(&str, bool) -> bool + 'static) {}

/// Saved numbers with these names. One that was never saved is 0.
pub fn kept(names: [&str; 2]) -> [f32; 2] {
    let said = file().and_then(|file| fs::read(file).ok()).unwrap_or_default();
    let said: serde_json::Value = serde_json::from_slice(&said).unwrap_or_default();
    #[expect(clippy::cast_possible_truncation, reason = "it was one before it was written")]
    names.map(|name| said[name].as_f64().unwrap_or(0.0) as f32)
}

pub fn keep(numbers: [(&str, f32); 2]) {
    let said: serde_json::Map<_, _> =
        numbers.map(|(name, number)| (name.to_owned(), number.into())).into_iter().collect();
    let kept = file().map(|file| replace(&file, serde_json::Value::from(said).to_string().as_bytes()));
    if let Some(Err(error)) = kept {
        eprintln!("the size of the letters is not written down: {error}");
    }
}

fn file() -> Option<PathBuf> {
    Some(sofya_panes::state().ok()?.join("font.json"))
}

/// Opens this with the default program for it, which comes to the front, and waits for that. A file is only shown in
/// its folder, since opening it may run it.
pub fn open(target: Target) -> io::Result<ExitStatus> {
    let word = DESKTOP.get().and_then(Desktop::word).unwrap_or_default();
    match target {
        Target::Address(address) => {
            sofya_kernel::start(Command::new("xdg-open").arg(address).env(WORD, word).stdin(Stdio::null()))?.wait()
        }
        Target::File(file) => match desktop::show_file(file.as_ref(), &word) {
            Ok(()) => Ok(ExitStatus::default()),
            Err(error) => Err(io::Error::other(error.message().to_owned())),
        },
    }
}

/// Opens a file with text in the program that the user has for those, as `open` does with an address.
pub fn edit(file: &Path) -> io::Result<ExitStatus> {
    let word = DESKTOP.get().and_then(Desktop::word).unwrap_or_default();
    sofya_kernel::start(Command::new("xdg-open").arg(file).env(WORD, word).stdin(Stdio::null()))?.wait()
}

/// Shows an error to somebody who opened the app from a menu, where nobody can read what is printed.
pub fn show_error(error: &str) {
    if !io::stderr().is_terminal() {
        notify("", "Sofya", "", error, true);
    }
}

/// Asks, and waits. Returns the index of the answer. Enter is the first one, and Escape gives None. The box is from the
/// desktop's tool for scripts.
pub fn ask(question: &str, details: &str, answers: &[&str]) -> Option<usize> {
    let [yes, others @ ..] = answers else { return None };
    let text = format!("{question}\n\n{details}");
    let mut kde = Command::new("kdialog");
    kde.args(["--title", "Sofya", "--yes-label", yes]);
    match others {
        [] => kde.args(["--no-label", "Cancel", "--yesno"]),
        [no, ..] => kde.args(["--no-label", no, "--yesnocancel"]),
    };
    kde.arg(plain(&text));
    let mut gnome = Command::new("zenity");
    gnome.args(["--question", "--no-markup", "--title", "Sofya", "--ok-label", yes, "--cancel-label", "Cancel"]);
    gnome.args(others.iter().flat_map(|other| ["--extra-button", other])).arg("--text").arg(text);
    let (is_kde, done) = reserve::with(|| first_here(kde, gnome))?;
    match done.status.code() {
        Some(0) => Some(0),
        Some(1) if is_kde && !others.is_empty() => Some(1),
        _ => {
            let said = String::from_utf8_lossy(&done.stdout);
            others.iter().position(|other| said.trim() == *other).map(|index| index + 1)
        }
    }
}

/// How many boxes wait for an answer.
static ASKING: AtomicUsize = AtomicUsize::new(0);

pub fn is_asking() -> bool {
    ASKING.load(Relaxed) > 0
}

/// The output of the first of these two tools that is installed, trying that of the current desktop first, and whether
/// it's KDE's.
fn first_here(kde: Command, gnome: Command) -> Option<(bool, Output)> {
    let is_kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| desktop.contains("KDE"));
    let boxes = if is_kde { [(true, kde), (false, gnome)] } else { [(false, gnome), (true, kde)] };
    let mut answers =
        boxes.into_iter().filter_map(|(is_kde, mut one)| Some((is_kde, sofya_kernel::output(&mut one).ok()?)));
    ASKING.fetch_add(1, Relaxed);
    let answer = answers.next();
    ASKING.fetch_sub(1, Relaxed);
    if answer.is_none() {
        show_error("Nothing was done: to ask first, Sofya needs kdialog or zenity.");
    }
    answer
}

/// Escapes the text, since Qt takes one that looks like HTML for that.
fn plain(text: &str) -> String {
    text.replace('<', "\u{2039}").replace('>', "\u{203a}")
}

/// Asks a question with yes or no. The app goes on meanwhile, or the desktop would think that it hangs. So this returns
/// false, and `later` is called after a yes.
pub fn confirm(question: &str, details: &str, yes: &str, later: impl FnOnce() + Send + 'static) -> bool {
    let [question, details, yes] = [question, details, yes].map(ToOwned::to_owned);
    thread::spawn(move || {
        if ask(&question, &details, &[&yes]).is_some() {
            later();
        }
    });
    false
}

/// What to type for a yes in `offer`.
const WORD_FOR_YES: &str = "install";
/// A box with a text field is as wide as its text.
const WIDEST: usize = 90;

/// Asks something that its user isn't expecting, maybe while they type. In both desktops an arrow or a Tab may move to
/// another button, and then Enter would press it. So there's no button for a yes: its user has to type a word that is
/// no command for a shell. Everything else is a no, even an error. `tell` gets the answer.
pub fn offer(question: &str, details: &str, _yes: &str, tell: impl FnOnce(bool) + Send + 'static) {
    let text = wrapped(&format!("{question}\n\n{details}\n\nTo put it there, write {WORD_FOR_YES} here:"));
    let mut kde = Command::new("kdialog");
    kde.args(["--title", "Sofya", "--inputbox"]).arg(plain(&text));
    let mut gnome = Command::new("zenity");
    gnome.args(["--entry", "--title", "Sofya", "--text"]).arg(text);
    thread::spawn(move || {
        let done = first_here(kde, gnome);
        tell(done.is_some_and(|(_, done)| {
            done.status.success() && String::from_utf8_lossy(&done.stdout).trim().eq_ignore_ascii_case(WORD_FOR_YES)
        }));
    });
}

fn wrapped(text: &str) -> String {
    let mut lines = vec![];
    for line in text.split('\n') {
        let mut wide = 0;
        let mut words = String::new();
        for word in line.split(' ') {
            let more = word.chars().count() + 1;
            if wide > 0 {
                words.push(if wide + more > WIDEST { '\n' } else { ' ' });
            }
            wide = if wide + more > WIDEST { more } else { wide + more };
            words.push_str(word);
        }
        lines.push(words);
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_text_is_no_wider_than_its_box() {
        assert_eq!(wrapped("two words\n\nand more"), "two words\n\nand more");
        let long = format!("{}\n\nend", ["word"; 40].join(" "));
        let text = wrapped(&long);
        assert!(text.lines().all(|line| line.len() <= WIDEST), "{text}");
        assert_eq!(text.replace("d\nw", "d w"), long);
        assert!(text.lines().next().unwrap().len() > WIDEST - 5);
    }

    #[test]
    fn what_takes_its_time_is_told_later_and_once() {
        let (tell, told) = channel();
        let tell = move |answer| tell.send(answer).unwrap();
        assert_eq!(soon(|| 1, tell.clone()), Some(1));
        let slow = || {
            thread::sleep(SOON * 4);
            2
        };
        assert_eq!(soon(slow, tell), None);
        assert_eq!(told.iter().collect::<Vec<_>>(), [2]);
    }
}
