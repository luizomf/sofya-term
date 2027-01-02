//! What the desktop says, read on a thread of its own.

use std::{
    mem,
    os::fd::OwnedFd,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
};

use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::GlobalListContents,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_keyboard::{self, WlKeyboard},
        wl_pointer::{self, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, Capability, WlSeat},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::{
    wp::primary_selection::zv1::client::{
        zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
        zwp_primary_selection_device_v1::{self, ZwpPrimarySelectionDeviceV1},
        zwp_primary_selection_offer_v1::{self, ZwpPrimarySelectionOfferV1},
        zwp_primary_selection_source_v1::{self, ZwpPrimarySelectionSourceV1},
    },
    xdg::activation::v1::client::{
        xdg_activation_token_v1::{self, XdgActivationTokenV1},
        xdg_activation_v1::XdgActivationV1,
    },
};

use wayland_protocols_plasma::server_decoration_palette::client::{
    org_kde_kwin_server_decoration_palette::OrgKdeKwinServerDecorationPalette,
    org_kde_kwin_server_decoration_palette_manager::OrgKdeKwinServerDecorationPaletteManager,
};

use super::{ADDRESSES, Dropped, MOST, PATIENCE, TEXT, look, pipe, pipe_for, read};

type Taker = Arc<Mutex<dyn Fn(Dropped, [f64; 2]) + Send>>;

#[derive(Default)]
pub struct Known {
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    /// The serial number of the last thing that the user did in one of our windows. The desktop wants it with every
    /// request that comes from that.
    pub serial: u32,
    /// The surface that has the keyboard, if it's one of ours.
    pub front: Option<WlSurface>,
    pub clipboard: Option<WlDataOffer>,
    pub selected: Option<ZwpPrimarySelectionOfferV1>,
    pub takers: Vec<(WlSurface, Taker)>,
    /// What is being dragged over one of our windows, and the type in which it's taken.
    drag: Option<(WlDataOffer, &'static str, Taker)>,
    /// Where that was last.
    at: [f64; 2],
}

#[derive(Default)]
pub struct Offered {
    kinds: Mutex<Vec<String>>,
    /// It was dragged here, and both sides agree on what to do with it.
    is_agreed: AtomicBool,
}

impl Offered {
    fn add(&self, kind: String) {
        self.kinds.lock().unwrap_or_else(PoisonError::into_inner).push(kind);
    }

    /// The first of these types that it's offered in.
    pub fn first_of(&self, wanted: &[&'static str]) -> Option<&'static str> {
        let kinds = self.kinds.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.iter().find(|wanted| kinds.iter().any(|kind| kind == **wanted)).copied()
    }
}

pub struct Events {
    pub connection: Connection,
    pub known: Arc<Mutex<Known>>,
}

impl Dispatch<WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// When this comes, all that the desktop had said before has been read.
impl Dispatch<WlCallback, Sender<()>> for Events {
    fn event(
        _: &mut Self,
        _: &WlCallback,
        _: wl_callback::Event,
        tell: &Sender<()>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let _ = tell.send(()); // nobody may be waiting any more
    }
}

delegate_noop!(Events: WlDataDeviceManager);
delegate_noop!(Events: ZwpPrimarySelectionDeviceManagerV1);
delegate_noop!(Events: XdgActivationV1);
delegate_noop!(Events: OrgKdeKwinServerDecorationPaletteManager);
delegate_noop!(Events: OrgKdeKwinServerDecorationPalette);

impl Dispatch<WlSeat, ()> for Events {
    fn event(
        this: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else { return };
        let mut known = look(&this.known);
        // One that was removed gives no more events. If it comes back, it's a new one.
        let keyboard = known.keyboard.take().filter(|_| has.contains(Capability::Keyboard));
        let pointer = known.pointer.take().filter(|_| has.contains(Capability::Pointer));
        known.keyboard = keyboard.or_else(|| has.contains(Capability::Keyboard).then(|| seat.get_keyboard(queue, ())));
        known.pointer = pointer.or_else(|| has.contains(Capability::Pointer).then(|| seat.get_pointer(queue, ())));
    }
}

impl Dispatch<WlKeyboard, ()> for Events {
    fn event(
        this: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut known = look(&this.known);
        match event {
            wl_keyboard::Event::Enter { serial, surface, .. } => {
                (known.serial, known.front) = (serial, Some(surface));
            }
            wl_keyboard::Event::Leave { .. } => known.front = None,
            wl_keyboard::Event::Key { serial, .. } => known.serial = serial,
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for Events {
    fn event(this: &mut Self, _: &WlPointer, event: wl_pointer::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, .. } = event {
            look(&this.known).serial = serial;
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Events {
    fn event(
        this: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut known = look(&this.known);
        match event {
            wl_data_device::Event::Selection { id } => {
                if let Some(before) = mem::replace(&mut known.clipboard, id) {
                    before.destroy();
                }
            }
            wl_data_device::Event::Enter { serial, surface, x, y, id: Some(offer) } => {
                known.at = [x, y];
                let taker =
                    known.takers.iter().find(|(window, _)| *window == surface).map(|(_, taker)| Arc::clone(taker));
                let kinds = [ADDRESSES, TEXT[0], TEXT[1], TEXT[2]];
                let kind =
                    offer.data::<Offered>().and_then(|offered| offered.first_of(&kinds)).filter(|_| taker.is_some());
                offer.accept(serial, kind.map(Into::into));
                if offer.version() >= 3 {
                    // Never a move, so that the file stays where it was.
                    let copy = if kind.is_some() { DndAction::Copy } else { DndAction::None };
                    offer.set_actions(copy, copy);
                }
                match kind.zip(taker) {
                    Some((kind, taker)) => known.drag = Some((offer, kind, taker)),
                    None => offer.destroy(),
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => known.at = [x, y],
            wl_data_device::Event::Leave => {
                if let Some((offer, ..)) = known.drag.take() {
                    offer.destroy();
                }
            }
            wl_data_device::Event::Drop => {
                if let Some((offer, kind, taker)) = known.drag.take() {
                    this.take_drop(offer, kind, taker, known.at);
                }
            }
            _ => {}
        }
        drop(known);
        let _ = this.connection.flush(); // if this fails, it goes with the next request
    }

    event_created_child!(Self, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Offered::default()),
    ]);
}

impl Events {
    /// On a thread of its own, since the other program may take its time.
    fn take_drop(&self, offer: WlDataOffer, kind: &'static str, taker: Taker, at: [f64; 2]) {
        let connection = self.connection.clone();
        let take = move || {
            let from = pipe_for(&connection, |to| offer.receive(kind.into(), to));
            let came = from.ok().and_then(|from| pipe::take(from, MOST, PATIENCE));
            // Without that agreement `finish` is an error, which ends the connection and all windows with it.
            let is_agreed = offer.data::<Offered>().is_some_and(|offered| offered.is_agreed.load(Ordering::Relaxed));
            if came.is_some() && is_agreed && offer.version() >= 3 {
                offer.finish();
            }
            offer.destroy();
            let _ = connection.flush();
            let text = read(&came.unwrap_or_default());
            let dropped = match kind {
                _ if text.is_empty() || kind == ADDRESSES && text.len() > MOST => Dropped::Nothing,
                ADDRESSES => Dropped::Addresses(text),
                _ => Dropped::Text(text),
            };
            taker.lock().unwrap_or_else(PoisonError::into_inner)(dropped, at);
        };
        if let Err(error) = thread::Builder::new().name("drop".into()).spawn(take) {
            eprintln!("what was dragged here is lost: {error}");
        }
    }
}

impl Dispatch<WlDataOffer, Offered> for Events {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        offered: &Offered,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => offered.add(mime_type),
            wl_data_offer::Event::Action { dnd_action } => {
                offered.is_agreed.store(dnd_action == WEnum::Value(DndAction::Copy), Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, Arc<str>> for Events {
    fn event(
        _: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        text: &Arc<str>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => give(fd, text),
            wl_data_source::Event::Cancelled => source.destroy(),
            _ => {}
        }
    }
}

fn give(to: OwnedFd, text: &Arc<str>) {
    if let Err(error) = pipe::give(to, Arc::clone(text)) {
        eprintln!("another program didn't get what was copied: {error}");
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceV1, ()> for Events {
    fn event(
        this: &mut Self,
        _: &ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_device_v1::Event::Selection { id } = event
            && let Some(before) = mem::replace(&mut look(&this.known).selected, id)
        {
            before.destroy();
        }
    }

    event_created_child!(Self, ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE => (ZwpPrimarySelectionOfferV1, Offered::default()),
    ]);
}

impl Dispatch<ZwpPrimarySelectionOfferV1, Offered> for Events {
    fn event(
        _: &mut Self,
        _: &ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        offered: &Offered,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            offered.add(mime_type);
        }
    }
}

impl Dispatch<ZwpPrimarySelectionSourceV1, Arc<str>> for Events {
    fn event(
        _: &mut Self,
        source: &ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        text: &Arc<str>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_primary_selection_source_v1::Event::Send { fd, .. } => give(fd, text),
            zwp_primary_selection_source_v1::Event::Cancelled => source.destroy(),
            _ => {}
        }
    }
}

/// Who waits for a token, with which the desktop lets a window come to the front.
pub enum Waiting {
    Ours(XdgActivationV1, WlSurface),
    /// Whoever is about to start another program.
    Other(Sender<String>),
}

impl Dispatch<XdgActivationTokenV1, Waiting> for Events {
    fn event(
        this: &mut Self,
        asked: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        waiting: &Waiting,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            match waiting {
                Waiting::Ours(activation, surface) => activation.activate(token, surface),
                Waiting::Other(tell) => drop(tell.send(token)), // nobody may be waiting any more
            }
            asked.destroy();
            let _ = this.connection.flush(); // if this fails, it goes with the next request
        }
    }
}
