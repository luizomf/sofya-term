//! What the desktop does when it's asked by D-Bus: notifications, a file shown in its folder, and word of when the
//! machine wakes. A thread of its own hears the answers.

use std::{
    collections::HashMap,
    path::Path,
    rc::Rc,
    sync::{LazyLock, Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gio::{
    BusType, Cancellable, DBusCallFlags, DBusConnection, DBusSignalFlags,
    glib::{Error, MainContext, MainLoop, Variant, variant::ToVariant as _},
    prelude::FileExt as _,
};

use super::{APP, note_word};

const NOTICES: [&str; 3] =
    ["org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications"];
const FILES: [&str; 3] =
    ["org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1"];
/// Of KDE: it knows when its user is on their way out.
const SESSION: [&str; 3] = ["org.kde.ksmserver", "/KSMServer", "org.kde.KSMServerInterface"];
const LOGINS: [&str; 3] = ["org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager"];
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// In milliseconds: nobody waits for these, and one that hangs would keep a thread.
const PATIENCE: i32 = 5000;
/// The same for `SESSION`, which every window that closes waits for.
const HURRY: i32 = 1000;
/// What a click on a notification does, by the name that the desktop gives it.
const CLICK: &str = "default";
const CLICKED: &str = "ActionInvoked";

/// The number that the desktop gave to the last notification of each pane, and whose each is.
static SAID: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Mutex::default);
type Tell = Box<dyn Fn(String) + Send + Sync>;
static TELL: OnceLock<Tell> = OnceLock::new();

fn said() -> MutexGuard<'static, HashMap<String, u32>> {
    SAID.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Without this the program would end with the bus.
fn connect(bus: BusType) -> Result<DBusConnection, Error> {
    let bus = gio::bus_get_sync(bus, Cancellable::NONE)?;
    bus.set_exit_on_close(false);
    Ok(bus)
}

fn call(
    bus: &DBusConnection,
    [name, path, interface]: [&str; 3],
    method: &str,
    with: &Variant,
) -> Result<Variant, Error> {
    // The bus may start the others for this, as many desktops have it do with what shows notifications.
    let (flags, patience) =
        if name == SESSION[0] { (DBusCallFlags::NO_AUTO_START, HURRY) } else { (DBusCallFlags::NONE, PATIENCE) };
    let nobody = Cancellable::NONE;
    bus.call_sync(Some(name), path, interface, method, Some(with), None, flags, patience, nobody)
}

/// Shows a notification, in place of what the same one sent before, and without a sound unless it's `loud`. A desktop
/// with nothing for that shows none.
pub fn notify(sender: &str, title: &str, subtitle: &str, body: &str, loud: bool) {
    let text: Vec<_> = [subtitle, body].into_iter().filter(|part| !part.is_empty()).map(plain).collect();
    let (sender, title, text) = (sender.to_owned(), title.to_owned(), text.join("\n"));
    // The desktop may be slow to answer, and the windows go on.
    thread::spawn(move || {
        if let Err(error) = send(&sender, &title, &text, loud) {
            eprintln!("what {sender} said is not shown: {}", error.message());
        }
    });
}

fn send(sender: &str, title: &str, text: &str, loud: bool) -> Result<(), Error> {
    let bus = connect(BusType::Session)?;
    let before = said().get(sender).copied().unwrap_or(0);
    let actions = [CLICK, "Show"];
    let hints = HashMap::from([("desktop-entry", APP.to_variant()), ("suppress-sound", (!loud).to_variant())]);
    let with = ("Sofya", before, APP, title, text, &actions[..], hints, -1_i32).to_variant();
    let answer = call(&bus, NOTICES, "Notify", &with)?;
    if let Some((number,)) = answer.get::<(u32,)>() {
        said().insert(sender.to_owned(), number);
    }
    Ok(())
}

/// The desktop takes some marks in a text for its own, and what a program says has none.
fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Sets the handler of clicks: `tell` hears who sent each notification that the user clicks on.
pub fn when_clicked(tell: impl Fn(String) + Send + Sync + 'static) {
    if TELL.set(Box::new(tell)).is_err() {
        return;
    }
    // The first brings the desktop's word that a window may come to the front, and only then the other comes.
    hear(BusType::Session, NOTICES, &["ActivationToken", CLICKED], |signal, with| {
        let Some((number, said_with)) = with.get::<(u32, String)>() else { return };
        // Every program hears of every click.
        let sender = said().iter().find(|(_, one)| **one == number).map(|(sender, _)| sender.clone());
        let Some((tell, sender)) = TELL.get().zip(sender) else { return };
        if signal == CLICKED {
            tell(sender);
        } else {
            note_word(Some(said_with));
        }
    });
}

/// How long nobody has touched this machine, as the desktop tells the system. No time at all if it doesn't.
pub fn untouched() -> Duration {
    let ask = |what: &str| {
        let bus = connect(BusType::System).ok()?;
        let [name, path, _] = LOGINS;
        let own = ("org.freedesktop.login1.Session", what).to_variant();
        let answer = call(&bus, [name, &format!("{path}/session/auto"), PROPERTIES], "Get", &own).ok()?;
        answer.child_value(0).as_variant()
    };
    if ask("IdleHint").and_then(|idle| idle.get()) != Some(true) {
        return Duration::ZERO;
    }
    let since = ask("IdleSinceHint").and_then(|since| since.get()).map(Duration::from_micros);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok();
    now.zip(since).map_or(Duration::ZERO, |(now, since)| now.saturating_sub(since))
}

/// Whether windows close because the desktop does: at a logout KDE closes each, as if its user had. Others only leave.
pub fn desktop_ends() -> bool {
    let ask = || call(&connect(BusType::Session).ok()?, SESSION, "isShuttingDown", &().to_variant()).ok();
    ask().and_then(|answer| answer.get()) == Some((true,))
}

/// Sets a handler for when this machine wakes: `tell` hears of it each time.
pub fn when_it_wakes(tell: impl Fn() + Send + 'static) {
    hear(BusType::System, LOGINS, &["PrepareForSleep"], move |_, with| {
        if with.get::<(bool,)>() == Some((false,)) {
            tell(); // it was true as it went to sleep
        }
    });
}

/// Has a thread hear these signals, in the order that they come, for as long as the app runs. Without that bus nobody would
/// ever send them.
fn hear(
    bus: BusType,
    [name, path, interface]: [&'static str; 3],
    signals: &'static [&'static str],
    tell: impl Fn(&str, &Variant) + Send + 'static,
) {
    let listen = move || {
        let context = MainContext::new();
        let heard = context.with_thread_default(|| {
            let (bus, any) = (connect(bus)?, DBusSignalFlags::NONE);
            let tell = Rc::new(tell);
            let hear = |signal: &&'static str| {
                let tell = Rc::clone(&tell);
                let said = move |signal: gio::DBusSignalRef<'_>| tell(signal.signal_name, signal.parameters);
                bus.subscribe_to_signal(Some(name), Some(interface), Some(*signal), Some(path), None, any, said)
            };
            let _heard: Vec<_> = signals.iter().map(hear).collect();
            MainLoop::new(Some(&context), false).run();
            Ok::<_, Error>(())
        });
        if let Ok(Err(error)) = heard {
            eprintln!("nothing will come of {signals:?}: {}", error.message());
        }
    };
    if let Err(error) = thread::Builder::new().name("desktop".into()).spawn(listen) {
        eprintln!("nothing will come of {signals:?}: {error}");
    }
}

/// Shows a file in its folder, in the desktop's program for that. With this `word` it comes to the front.
pub fn show_file(file: &Path, word: &str) -> Result<(), Error> {
    let bus = connect(BusType::Session)?;
    let address = gio::File::for_path(file).uri();
    call(&bus, FILES, "ShowItems", &(vec![address.as_str()], word).to_variant()).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_says_is_shown_as_it_is() {
        assert_eq!(plain("a <b>bold</b> & a link"), "a &lt;b&gt;bold&lt;/b&gt; &amp; a link");
    }
}
