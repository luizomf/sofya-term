//! What Sofya asks of a Wayland desktop and winit doesn't: the clipboard, what was selected last in any program, what
//! is dragged into a window, and which window comes to the front.
//!
//! It shares the connection of the windows, since the desktop only lets the program with the keyboard use the
//! clipboard. It's all in one crate because a program should have only one `wl_data_device`: when there was a second
//! one that took no drags, `KWin` let nothing be dropped.
#![cfg(target_os = "linux")]

mod events;
mod pipe;

use std::{
    fmt,
    io::{self, ErrorKind, PipeReader},
    mem,
    os::fd::{AsFd as _, BorrowedFd},
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::channel},
    thread,
    time::Duration,
};

use events::{Events, Known, Offered, Waiting};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use rustix::{
    event::{PollFd, PollFlags, poll},
    io::Errno,
};
use wayland_client::{
    Connection, DispatchError, EventQueue, Proxy, QueueHandle,
    backend::{Backend, ObjectId, WaylandError},
    globals::registry_queue_init,
    protocol::{
        wl_data_device::WlDataDevice, wl_data_device_manager::WlDataDeviceManager, wl_seat::WlSeat,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::{
    wp::primary_selection::zv1::client::{
        zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
        zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
    },
    xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1,
};

use wayland_protocols_plasma::server_decoration_palette::client::{
    org_kde_kwin_server_decoration_palette::OrgKdeKwinServerDecorationPalette,
    org_kde_kwin_server_decoration_palette_manager::OrgKdeKwinServerDecorationPaletteManager,
};

/// How long another program may take to send what it offers. The thread that asked waits, so a window has another one
/// ask.
const PATIENCE: Duration = Duration::from_secs(1);
/// The same for a picture, which may only be made when somebody asks for it.
const PATIENCE_FOR_PICTURE: Duration = Duration::from_secs(2);

/// The most bytes of a text that are taken. One byte more is read, so that a text that is too long can be recognized: a
/// window refuses to paste it, and says so.
const MOST: usize = 64 << 20;
/// The same for a picture. One of an 8K screen has half of this before it's compressed.
const MOST_OF_PICTURE: usize = 256 << 20;

/// The types by which programs offer text, the best first.
const TEXT: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const PICTURE: &str = "image/png";
/// Files or other addresses, one in each line.
const ADDRESSES: &str = "text/uri-list";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Clipboard,
    /// What was selected last, for the middle mouse button.
    Selected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// As in a `text/uri-list`.
    Addresses(String),
    Text(String),
    /// The other program didn't send it.
    Nothing,
}

pub struct Desktop {
    connection: Connection,
    queue: QueueHandle<Events>,
    known: Arc<Mutex<Known>>,
    seat: WlSeat,
    data: (WlDataDeviceManager, WlDataDevice),
    /// Not all desktops have this one or the next.
    selected: Option<(ZwpPrimarySelectionDeviceManagerV1, ZwpPrimarySelectionDeviceV1)>,
    activation: Option<XdgActivationV1>,
    /// Only KDE has this.
    palettes: Option<OrgKdeKwinServerDecorationPaletteManager>,
    /// The colors of the title bar of each window. They apply only while these objects exist.
    bars: Mutex<Vec<(WlSurface, OrgKdeKwinServerDecorationPalette)>>,
}

/// Reads events until the desktop is gone. If it's slow to read our requests, the socket may be full, and this waits.
fn listen<T>(events: &mut EventQueue<T>, heard: &mut T) {
    loop {
        match events.blocking_dispatch(heard) {
            Err(DispatchError::Backend(WaylandError::Io(error))) if error.kind() == ErrorKind::WouldBlock => {
                let _ = poll(&mut [PollFd::new(events, PollFlags::OUT)], None); // whatever this returns, the next try tells
            }
            Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn look(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends all requests of the windows, and waits until there's room for more: if the desktop draws no title bar, winit
/// still sends its own after this. If the desktop reads nothing, this waits until it does. Nobody would see another
/// frame before that anyway.
fn let_out(connection: &Connection) {
    loop {
        let is_out = match connection.flush() {
            Ok(()) => true,
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => false,
            Err(_) => return, // the desktop is gone, which winit notices too
        };
        // The system only reports room once most of what was sent has been read.
        match poll(&mut [PollFd::new(connection, PollFlags::OUT)], None) {
            Ok(_) if is_out => return,
            Ok(_) | Err(Errno::INTR) => {}
            Err(_) => return,
        }
    }
}

impl Desktop {
    /// Has to be called before winit sends its requests. If the desktop is slow to read them, winit takes it for gone
    /// and ends the app: `poll_events_with_timeout` in winit 0.30.13,
    /// `src/platform_impl/linux/wayland/event_loop/mod.rs`.
    pub fn catch_up(&self) {
        let_out(&self.connection);
    }

    /// What the desktop has said up to now. A click on a window in the background brings it the keyboard, the selection
    /// and the click at once, and the thread that reads events may not have seen all of that yet.
    fn known(&self) -> MutexGuard<'_, Known> {
        let (tell, told) = channel();
        self.connection.display().sync(&self.queue, tell);
        self.send();
        let _ = told.recv_timeout(PATIENCE); // if this takes too long, what is known has to do
        look(&self.known)
    }

    /// `display` is the one of the windows, and stays open for as long as the program runs. None if it isn't Wayland's.
    #[must_use]
    pub fn new(display: impl HasDisplayHandle + Send + 'static) -> Option<Self> {
        let RawDisplayHandle::Wayland(handle) = display.display_handle().ok()?.as_raw() else { return None };
        // SAFETY: an existing `display` has a connection, and the thread below never drops it.
        let backend = unsafe { Backend::from_foreign_display(handle.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut events) = registry_queue_init::<Events>(&connection).ok()?;
        let queue = events.handle();
        let seat: WlSeat = globals.bind(&queue, 1..=5, ()).ok()?;
        let manager: WlDataDeviceManager = globals.bind(&queue, 1..=3, ()).ok()?;
        let device = manager.get_data_device(&seat, &queue, ());
        let selected = globals.bind(&queue, 1..=1, ()).ok().map(|manager: ZwpPrimarySelectionDeviceManagerV1| {
            let device = manager.get_device(&seat, &queue, ());
            (manager, device)
        });
        let activation = globals.bind(&queue, 1..=1, ()).ok();
        let palettes = globals.bind(&queue, 1..=1, ()).ok();
        let known = Arc::default();
        let mut heard = Events { connection: connection.clone(), known: Arc::clone(&known) };
        let hear = move || {
            listen(&mut events, &mut heard);
            // The desktop is gone, which winit notices too.
            mem::forget((heard, events, display));
        };
        thread::Builder::new().name("wayland".into()).spawn(hear).ok()?;
        let (data, bars) = ((manager, device), Mutex::default());
        Some(Self { connection, queue, known, seat, data, selected, activation, palettes, bars })
    }

    /// None if there's no text, or if the other program doesn't send it.
    #[must_use]
    pub fn text(&self, place: Place) -> Option<String> {
        Some(read(&self.take(place, &TEXT, MOST, PATIENCE)?)).filter(|text| !text.is_empty())
    }

    /// The files or other addresses in the clipboard, as a `text/uri-list`. None as in `text`.
    #[must_use]
    pub fn addresses(&self) -> Option<String> {
        let list = self.take(Place::Clipboard, &[ADDRESSES], MOST, PATIENCE)?;
        (list.len() <= MOST).then_some(())?;
        Some(String::from_utf8_lossy(&list).into_owned())
    }

    /// The picture in the clipboard, as a PNG. None as in `text`.
    #[must_use]
    pub fn picture(&self) -> Option<Vec<u8>> {
        let picture = self.take(Place::Clipboard, &[PICTURE], MOST_OF_PICTURE, PATIENCE_FOR_PICTURE);
        picture.filter(|picture| (1..=MOST_OF_PICTURE).contains(&picture.len()))
    }

    /// Takes it in the first of these types in which it's offered.
    fn take(&self, place: Place, kinds: &[&'static str], most: usize, patience: Duration) -> Option<Vec<u8>> {
        // This lock has to go before the wait below: if the text is our own, the other thread sends it, and needs the
        // lock too.
        let known = self.known();
        let from = match place {
            Place::Clipboard => {
                let offer = known.clipboard.as_ref()?;
                let kind = offer.data::<Offered>()?.first_of(kinds)?;
                self.pipe(|to| offer.receive(kind.into(), to))
            }
            Place::Selected => {
                let offer = known.selected.as_ref()?;
                let kind = offer.data::<Offered>()?.first_of(kinds)?;
                self.pipe(|to| offer.receive(kind.into(), to))
            }
        };
        drop(known);
        pipe::take(from?, most, patience)
    }

    fn pipe(&self, ask: impl FnOnce(BorrowedFd<'_>)) -> Option<PipeReader> {
        pipe_for(&self.connection, ask).ok()
    }

    /// Replaces what was there. The desktop doesn't say whether it took it, and it refuses if this program doesn't have
    /// the keyboard.
    pub fn keep(&self, place: Place, text: &str) {
        let (text, serial) = (Arc::<str>::from(text), self.known().serial);
        match (place, &self.data, &self.selected) {
            (Place::Clipboard, (manager, device), _) => {
                let source = manager.create_data_source(&self.queue, text);
                for kind in TEXT {
                    source.offer(kind.into());
                }
                device.set_selection(Some(&source), serial);
            }
            (Place::Selected, _, Some((manager, device))) => {
                let source = manager.create_source(&self.queue, text);
                for kind in TEXT {
                    source.offer(kind.into());
                }
                device.set_selection(Some(&source), serial);
            }
            (Place::Selected, _, None) => {}
        }
        self.send();
    }

    /// From now on `take` gets what is dropped on this window, and how far that is from its left and its top, on a
    /// thread of its own.
    pub fn take_drops(&self, window: &impl HasWindowHandle, take: impl Fn(Dropped, [f64; 2]) + Send + 'static) {
        if let Some(surface) = self.surface(window) {
            let mut known = look(&self.known);
            known.takers.retain(|(surface, _)| surface.is_alive()); // some windows may be gone
            known.takers.push((surface, Arc::new(Mutex::new(take))));
        }
    }

    /// Brings this window to the front, with the keyboard, if the desktop lets it. That takes a token, which shows that
    /// the user wants this, and `word` is one, as from a click on a notification. Without it, this asks for one, which
    /// only works if another window of ours has the keyboard.
    pub fn raise(&self, window: &impl HasWindowHandle, word: Option<String>) {
        let Some((activation, surface)) = self.activation.as_ref().zip(self.surface(window)) else { return };
        let known = self.known();
        if let Some(word) = word {
            activation.activate(word, &surface);
        } else if known.front.as_ref() != Some(&surface) {
            self.ask_for_word(&known, activation, Waiting::Ours(activation.clone(), surface));
        }
        drop(known);
        self.send();
    }

    /// A token with which another program may come to the front, because of what the user did in one of our windows.
    /// None if none of them has the keyboard any more.
    #[must_use]
    pub fn word(&self) -> Option<String> {
        let (tell, told) = channel();
        self.ask_for_word(&self.known(), self.activation.as_ref()?, Waiting::Other(tell));
        self.send();
        told.recv_timeout(PATIENCE).ok()
    }

    fn ask_for_word(&self, known: &Known, activation: &XdgActivationV1, waiting: Waiting) {
        if let Some(front) = &known.front {
            let asked = activation.get_activation_token(&self.queue, waiting);
            asked.set_serial(known.serial, &self.seat);
            asked.set_surface(front);
            asked.commit();
        }
    }

    /// Gives the title bar that the desktop draws the colors of this file, a color scheme of KDE.
    pub fn color_bar(&self, window: &impl HasWindowHandle, scheme: &Path) {
        let Some((palettes, surface)) = self.palettes.as_ref().zip(self.surface(window)) else { return };
        let mut bars = self.bars.lock().unwrap_or_else(PoisonError::into_inner);
        let bar = palettes.create(&surface, &self.queue, ());
        bar.set_palette(scheme.to_string_lossy().into_owned());
        // Releases the colors that this window had before, and those of windows that are gone.
        let left = bars.extract_if(.., |(other, _)| *other == surface || !other.is_alive());
        left.for_each(|(_, before)| before.release());
        bars.push((surface, bar));
        drop(bars);
        self.send();
    }

    fn surface(&self, window: &impl HasWindowHandle) -> Option<WlSurface> {
        let surface = surface(window)?;
        // SAFETY: the window exists, and so does its surface. If it goes before this is last used, that is noticed,
        // since this uses the same library that made it.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) }.ok()?;
        WlSurface::from_id(&self.connection, id).ok()
    }

    fn send(&self) {
        let _ = self.connection.flush(); // if this fails, it goes with the next request of the windows
    }
}

fn surface(window: &impl HasWindowHandle) -> Option<*mut std::ffi::c_void> {
    let RawWindowHandle::Wayland(handle) = window.window_handle().ok()?.as_raw() else { return None };
    Some(handle.surface.as_ptr())
}

/// A pipe into which another program writes. `ask` passes its other end to the desktop.
fn pipe_for(connection: &Connection, ask: impl FnOnce(BorrowedFd<'_>)) -> io::Result<PipeReader> {
    let (from, to) = io::pipe()?;
    ask(to.as_fd());
    let _ = connection.flush(); // as in `send`
    Ok(from)
}

/// The text in these bytes. One that was cut keeps its length, so that it can't be taken for a complete one.
fn read(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).into_owned();
    if bytes.len() > MOST { text } else { with_our_ends(text) }
}

/// Programs may send a text with the line ends of mail or of old Macs.
fn with_our_ends(text: String) -> String {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text }
}

impl fmt::Debug for Desktop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Desktop").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Write as _, os::unix::net::UnixStream, sync::mpsc::Sender};

    use wayland_client::{
        Dispatch,
        protocol::wl_callback::{self, WlCallback},
    };

    use rustix::event::Timespec;

    use super::*;

    #[test]
    fn lines_end_as_they_do_here() {
        for text in ["a\r\nb\r\n", "a\rb\r", "a\nb\n"] {
            assert_eq!(with_our_ends(text.into()), "a\nb\n", "{text:?}");
        }
    }

    #[test]
    fn a_text_that_was_cut_is_never_taken_for_a_whole_one() {
        assert_eq!(read("é\r\nb".as_bytes()), "é\nb");
        let mut cut = "\r\n".repeat(MOST / 2);
        cut.push('é');
        assert!(read(&cut.as_bytes()[..=MOST]).len() > MOST);
    }

    struct Heard(Sender<()>);

    impl Dispatch<WlCallback, ()> for Heard {
        fn event(
            this: &mut Self,
            _: &WlCallback,
            _: wl_callback::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            this.0.send(()).unwrap();
        }
    }

    #[test]
    fn what_the_windows_say_waits_for_a_desktop_that_is_slow_to_read() {
        let (ours, mut desktop) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let events = connection.new_event_queue::<Heard>();
        while connection.flush().is_ok() {
            connection.display().sync(&events.handle(), ());
        }
        let (tell, told) = channel();
        let theirs = connection.clone();
        thread::spawn(move || {
            let_out(&theirs);
            tell.send(theirs.flush().is_ok()).unwrap();
        });
        assert!(told.recv_timeout(Duration::from_millis(100)).is_err(), "there's no room yet");
        let reads = thread::spawn(move || io::copy(&mut desktop, &mut io::sink()));
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(true), "the next one finds nothing in the way");
        drop((connection, reads)); // both ends stay open until here
    }

    #[test]
    fn there_is_room_for_a_title_bar_after_all_that_the_windows_said() {
        let (ours, desktop) = UnixStream::pair().unwrap();
        let socket = ours.try_clone().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let events = connection.new_event_queue::<Heard>();
        let has_room = || poll(&mut [PollFd::new(&socket, PollFlags::OUT)], Some(&Timespec::default())).unwrap() > 0;
        while has_room() {
            connection.display().sync(&events.handle(), ());
            connection.flush().unwrap();
        }
        let (tell, told) = channel();
        thread::spawn(move || {
            let_out(&connection);
            tell.send(()).unwrap();
        });
        assert!(told.recv_timeout(Duration::from_millis(100)).is_err(), "all is out, and what comes next may not fit");
        let mut desktop = desktop;
        thread::spawn(move || io::copy(&mut desktop, &mut io::sink()));
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(()));
    }

    #[test]
    fn nobody_waits_for_a_desktop_that_is_gone() {
        let (ours, desktop) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let events = connection.new_event_queue::<Heard>();
        while connection.flush().is_ok() {
            connection.display().sync(&events.handle(), ());
        }
        let (tell, told) = channel();
        thread::spawn(move || {
            let_out(&connection);
            tell.send(()).unwrap();
        });
        assert!(told.recv_timeout(Duration::from_millis(100)).is_err(), "it's only slow");
        drop(desktop);
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(()));
    }

    #[test]
    fn a_desktop_that_was_slow_to_read_is_heard_again() {
        let (ours, mut desktop) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let mut events = connection.new_event_queue::<Heard>();
        while connection.flush().is_ok() {
            connection.display().sync(&events.handle(), ());
        }
        let (tell, told) = channel();
        thread::spawn(move || listen(&mut events, &mut Heard(tell)));
        thread::sleep(Duration::from_millis(100));
        // The desktop reads all of that, and says that the first request is done: object 2, event 0, 12 bytes in all.
        desktop.write_all(&[2, 12 << 16, 0].map(u32::to_ne_bytes).concat()).unwrap();
        let reads = thread::spawn(move || io::copy(&mut desktop, &mut io::sink()));
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(()));
        drop((connection, reads)); // both ends stay open until here
    }
}
