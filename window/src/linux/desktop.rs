//! What the desktop does over D-Bus: it shows notifications, a number on the app's icon and a file in its folder, and
//! tells when the machine wakes. The answers come on a thread of their own.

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
/// KDE's session manager, which knows when its user is logging out.
const SESSION: [&str; 3] = ["org.kde.ksmserver", "/KSMServer", "org.kde.KSMServerInterface"];
const LOGINS: [&str; 3] = ["org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager"];
/// How a program tells the docks of a desktop what to show on its icon. It began in Unity, and goes to whoever listens:
/// the taskbar of KDE, the dock of Ubuntu and others.
const ICON: [&str; 2] = ["/io/github/luizomf/sofya", "com.canonical.Unity.LauncherEntry"];
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// In milliseconds. Nobody waits for these calls, but one that hangs would keep a thread.
const PATIENCE: i32 = 5000;
/// The same for `SESSION`, which every window that closes waits for.
const HURRY: i32 = 1000;
/// The name of the action of a click on a notification.
const CLICK: &str = "default";
const CLICKED: &str = "ActionInvoked";

/// The number of the last notification of each sender, as the desktop gave it.
static SAID: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Mutex::default);
type Tell = Box<dyn Fn(String) + Send + Sync>;
static TELL: OnceLock<Tell> = OnceLock::new();

fn said() -> MutexGuard<'static, HashMap<String, u32>> {
    SAID.lock().unwrap_or_else(PoisonError::into_inner)
}

/// By default the program would exit when the bus goes away.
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
    // The bus may start the service for this one. On many desktops that's how the program that shows notifications
    // starts.
    let (flags, patience) =
        if name == SESSION[0] { (DBusCallFlags::NO_AUTO_START, HURRY) } else { (DBusCallFlags::NONE, PATIENCE) };
    let nobody = Cancellable::NONE;
    bus.call_sync(Some(name), path, interface, method, Some(with), None, flags, patience, nobody)
}

/// Shows a notification, in place of the last one of the same sender. It only makes a sound if it's `loud`. On a
/// desktop without notifications nothing happens.
pub fn notify(sender: &str, title: &str, subtitle: &str, body: &str, loud: bool) {
    let text: Vec<_> = [subtitle, body].into_iter().filter(|part| !part.is_empty()).map(plain).collect();
    let (sender, title, text) = (sender.to_owned(), title.to_owned(), text.join("\n"));
    // The desktop may answer slowly, and the windows shouldn't wait.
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

/// Has the desktop show this number on the app's icon, or none for 0. On one without a dock nothing happens. Docks
/// forget it when the connection ends, and the thread of `when_clicked` keeps that.
pub fn show_count(count: usize) {
    let [path, interface] = ICON;
    let count = i64::try_from(count).unwrap_or(i64::MAX);
    let what = HashMap::from([("count", count.to_variant()), ("count-visible", (count > 0).to_variant())]);
    let with = (format!("application://{APP}.desktop"), what).to_variant();
    let sent = connect(BusType::Session).and_then(|bus| bus.emit_signal(None, path, interface, "Update", Some(&with)));
    if let Err(error) = sent {
        eprintln!("the icon doesn't say that {count} wait: {}", error.message());
    }
}

/// Escapes the text, since the desktop would take some of it for markup.
fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Sets the handler of clicks on notifications. `tell` gets the sender.
pub fn when_clicked(tell: impl Fn(String) + Send + Sync + 'static) {
    if TELL.set(Box::new(tell)).is_err() {
        return;
    }
    // The first signal brings the token that lets a window come to the front, and the second one is the click.
    hear(BusType::Session, NOTICES, &["ActivationToken", CLICKED], |signal, with| {
        let Some((number, said_with)) = with.get::<(u32, String)>() else { return };
        // Every program gets the clicks of all.
        let sender = said().iter().find(|(_, one)| **one == number).map(|(sender, _)| sender.clone());
        let Some((tell, sender)) = TELL.get().zip(sender) else { return };
        if signal == CLICKED {
            tell(sender);
        } else {
            note_word(Some(said_with));
        }
    });
}

/// How long nobody has touched this machine, as the desktop tells the system. 0 if it doesn't.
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

/// Whether windows close because the user logs out. KDE closes each one as if its user had done that. Other desktops
/// just end the program.
pub fn desktop_ends() -> bool {
    let ask = || call(&connect(BusType::Session).ok()?, SESSION, "isShuttingDown", &().to_variant()).ok();
    ask().and_then(|answer| answer.get()) == Some((true,))
}

pub fn when_it_wakes(tell: impl Fn() + Send + 'static) {
    hear(BusType::System, LOGINS, &["PrepareForSleep"], move |_, with| {
        if with.get::<(bool,)>() == Some((false,)) {
            tell(); // it was true when the machine went to sleep
        }
    });
}

/// Starts a thread that handles these signals, in their order, for as long as the app runs. If there's no such bus,
/// nothing happens.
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

/// Shows a file in its folder, in the file manager. With the token `word`, that comes to the front.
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
