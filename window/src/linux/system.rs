//! What a Linux desktop has for the app and its windows, on Wayland, and all that they know of it. `../system.rs` has
//! the same names, for a Mac.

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
    path::PathBuf,
    process::{Command, ExitStatus, Output, Stdio},
    sync::{
        Arc, LazyLock, Mutex, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc::{SendError, sync_channel},
    },
    thread,
    time::Duration,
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
pub use desktop::{desktop_ends, notify, untouched, when_clicked, when_it_wakes};
pub use grip::Grip;
use pieces::listed;
pub use pieces::{Piece, typed};
pub use recorded::recorded;

use crate::{Outcome, open::Target, painter::Gpu, reserve, settings, tab::AppEvent};

/// What to call this machine.
pub const MACHINE: &str = "this computer";
/// Whether a window opens with its title bar. The desktop's own has what moves it, and its edges what resizes it.
pub const BAR: bool = true;
/// By which the desktop knows the app: its file for the menu has the same name.
const APP: &str = "io.github.luizomf.sofya-term";

/// A question to ask before the app quits. The answer is whether it may.
pub type Question = Box<dyn FnOnce() -> bool + Send>;

/// As long as the app runs.
static DESKTOP: OnceLock<Desktop> = OnceLock::new();

/// Nobody notices that a window stands still for so long.
const SOON: Duration = Duration::from_millis(50);

/// What the desktop calls the word that a window may come to the front, for the program that it starts.
const WORD: &str = "XDG_ACTIVATION_TOKEN";

/// The last that it gave, until a window uses it.
static GIVEN: Mutex<Option<String>> = Mutex::new(None);

fn note_word(word: Option<String>) {
    *GIVEN.lock().unwrap_or_else(PoisonError::into_inner) = word.filter(|word| !word.is_empty());
}

fn take_word() -> Option<String> {
    GIVEN.lock().unwrap_or_else(PoisonError::into_inner).take()
}

pub fn event_loop() -> Outcome<EventLoop<AppEvent>> {
    let made = EventLoop::with_user_event().with_wayland().build();
    // What it says begins with the place in its source.
    made.map_err(|_| {
        "no desktop on Wayland answers here, and a window needs one. In a terminal, sofya a shows your windows".into()
    })
}

/// Before the first window.
pub fn begin(events: &ActiveEventLoop) {
    if let Some(desktop) = Desktop::new(events.owned_display_handle()) {
        let _ = DESKTOP.set(desktop); // there's one already
    }
    note_word(events.read_token_from_env().map(ActivationToken::into_raw));
    reset_activation_token_env(); // or every program in a shell would have it
}

pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    let attributes = attributes.with_name(APP, "").with_decorations(BAR);
    match take_word() {
        Some(word) => attributes.with_activation_token(ActivationToken::from_raw(word)),
        None => attributes,
    }
}

/// `take_drop` gets what is dragged into the window.
pub fn dress_new(window: &Window, take_drop: impl Fn(Vec<Piece>) + Send + 'static) {
    let take = move |dropped| {
        take_drop(match dropped {
            Dropped::Addresses(list) => listed(&list),
            Dropped::Text(text) => vec![Piece::Text(text)],
            Dropped::Nothing => vec![],
        });
    };
    if let Some(desktop) = DESKTOP.get() {
        desktop.take_drops(window, take);
    }
    dress(window);
}

/// Once all windows said what they had to, and before winit sends it.
pub fn catch_up() {
    if let Some(desktop) = DESKTOP.get() {
        desktop.catch_up();
    }
}

/// Brings it to the front, if the desktop lets it: when its user clicked on a notification, or opened the app again, and
/// from another window of ours.
pub fn raise(window: &Window) {
    if let Some(desktop) = DESKTOP.get() {
        desktop.raise(window, take_word());
    }
}

/// The app was started again, with these variables, for one more tab. The desktop's word was for that one.
pub fn note_start(environment: &mut Vec<(OsString, OsString)>) {
    let words = environment.extract_if(.., |(name, _)| name == WORD || name == "DESKTOP_STARTUP_ID");
    note_word(words.filter(|(name, _)| name == WORD).last().and_then(|(_, word)| word.into_string().ok()));
}

/// Has the bar take the colors that the settings have by now. Where the desktop draws none, as GNOME's, winit does, and has
/// a light one and a dark one.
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

/// Has an input method forget what it was composing.
pub fn stop_composing(window: &Window) {
    window.set_ime_allowed(false);
    window.set_ime_allowed(true);
}

/// Shows the bar, or hides it.
pub fn set_bar(window: &Window, shows: bool) -> bool {
    window.set_decorations(shows);
    true
}

/// Does what a double click on a bar does.
pub fn double_click_bar(window: &Window) {
    window.set_maximized(!window.is_maximized());
}

/// Desktops have a key of their own for that.
pub const fn pick_emoji() {}

/// What finds a GPU: Vulkan, and always the same one. Its loader crashes when a thread ends one as another begins.
pub fn instance() -> wgpu::Instance {
    static ONE: LazyLock<wgpu::Instance> =
        LazyLock::new(|| wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle()));
    ONE.clone()
}

/// What to paint on, all over the window.
pub fn canvas(window: &Arc<Window>, gpu: &Gpu) -> Option<Canvas> {
    Canvas::new(window, gpu)
}

/// Its size, without what the desktop puts around it. Nobody but the desktop knows where it is.
#[expect(clippy::unnecessary_wraps, reason = "a Mac may not say")]
pub fn area(window: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    Some((PhysicalPosition::default(), window.inner_size()))
}

/// Nor how much of the screen there is for one: it finds the place for each by itself.
pub const fn room(_: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    None
}

/// The files in the clipboard, or its text. Empty when it has none.
pub fn copied() -> Vec<Piece> {
    let Some(desktop) = DESKTOP.get() else { return vec![] };
    let files = desktop.addresses().map(|list| listed(&list));
    // The address of a page may come with a text that says more.
    let files = files.filter(|files| !files.is_empty() && files.iter().all(|piece| matches!(piece, Piece::File(_))));
    files.or_else(|| Some(vec![Piece::Text(desktop.text(Place::Clipboard)?)])).unwrap_or_default()
}

/// The picture in it, as a PNG.
pub fn copied_picture() -> Option<Vec<u8>> {
    DESKTOP.get()?.picture()
}

/// Puts this text in the clipboard, in place of what was there.
pub fn copy(text: &str) -> bool {
    DESKTOP.get().map(|desktop| desktop.keep(Place::Clipboard, text)).is_some()
}

/// Whether what a touchpad scrolls has to go on by itself.
pub const GLIDES: bool = true;

/// Whether the middle button of the mouse pastes what was selected last, in any program.
pub const PASTES_SELECTED: bool = true;

/// What that is.
pub fn selected() -> Option<String> {
    DESKTOP.get()?.text(Place::Selected)
}

/// It's this now.
pub fn select(text: &str) {
    if let Some(desktop) = DESKTOP.get() {
        desktop.keep(Place::Selected, text);
    }
}

/// No desktop asks: it only closes the windows. See `desktop_ends`.
pub fn ask_first(_: fn() -> Option<Question>) -> bool {
    true
}

/// Finds this out, and tells the answer. The windows go on meanwhile, or the desktop would take them for a program that hangs.
pub fn answer<T>(question: impl FnOnce() -> T + Send + 'static, tell: impl FnOnce(T) + Send + 'static) {
    thread::spawn(move || tell(question()));
}

/// Finds this out. It takes no time as a rule, and then that's the answer, before whatever its user does next. Where another program
/// takes its time it's told later, and the windows go on.
pub fn soon<T: Send + 'static>(
    question: impl FnOnce() -> T + Send + 'static,
    tell: impl FnOnce(T) + Send + 'static,
) -> Option<T> {
    let (give, come) = sync_channel(0); // with no room in it, what nobody takes comes back
    thread::spawn(move || {
        if let Err(SendError(answer)) = give.send(question()) {
            tell(answer);
        }
    });
    come.recv_timeout(SOON).ok()
}

/// Whether its user asked for less motion. Each desktop has its own place for that, and none is asked.
pub const fn is_still() -> bool {
    false
}

/// A desktop opens another one. That one finds this one's door, and has it open a tab.
pub fn when_opened_again(_: impl Fn() + Send + Sync + 'static) -> bool {
    false
}

/// With no window there's no keyboard.
pub fn watch_keys(_: impl Fn(&str, bool) -> bool + 'static) {}

/// What was kept by these names between one window and the next. What nobody wrote down is zero.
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

/// Opens this with the program the desktop has for it, which comes to the front, and waits for that. A file is only shown in its
/// folder: opening one may run it.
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

/// Says what went wrong to who opened the app from a menu: nobody reads what is printed there.
pub fn show_error(error: &str) {
    if !io::stderr().is_terminal() {
        notify("", "Sofya", "", error, true);
    }
}

/// Asks, and waits for one of these answers. Enter is the first, and Escape none of them. It's the desktop's own box,
/// by the program that it has for scripts.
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

/// Whether one does.
pub fn is_asking() -> bool {
    ASKING.load(Relaxed) > 0
}

/// What the box says of the first of these two that is here, the one of this desktop before the other, and whether it's KDE's.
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

/// Qt takes a text for HTML when it looks like that.
fn plain(text: &str) -> String {
    text.replace('<', "\u{2039}").replace('>', "\u{203a}")
}

/// Asks, and whether the answer is yes. The app goes on meanwhile, or the desktop would take it for a program that
/// hangs: that's a no for now, and `later` is called if it's a yes.
pub fn confirm(question: &str, details: &str, yes: &str, later: impl FnOnce() + Send + 'static) -> bool {
    let [question, details, yes] = [question, details, yes].map(ToOwned::to_owned);
    thread::spawn(move || {
        if ask(&question, &details, &[&yes]).is_some() {
            later();
        }
    });
    false
}

/// What a yes is, for what comes by itself.
const WORD_FOR_YES: &str = "install";
/// The boxes with a line to write in are as wide as their text.
const WIDEST: usize = 90;

/// Asks something that comes by itself, maybe in the middle of what its user types. In both desktops some keys lead from any button to
/// the next, as an arrow or a Tab, and then Enter is a yes. So it has no button for that: a yes is a word, which no line for a shell is,
/// and all the rest is a no, an error too. `tell` gets whether it's a yes, once there's an answer.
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
