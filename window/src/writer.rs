//! What goes to a server leaves from a thread of its own: one that has stopped reading would hold
//! whoever writes to it, and that can't be the thread that all the tabs share.

use std::{
    convert::{Infallible, identity},
    io::Write,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

use sofya_wire::{Request, pack};

use crate::Outcome;

/// How long a tab that closes waits for its last words to leave. They take microseconds.
const GRACE: Duration = Duration::from_millis(50);
/// And how long they have after that, with nobody waiting. A busy server takes a part of a second.
const PATIENCE: Duration = Duration::from_secs(2);

/// Its end for another thread, which may outlive it.
#[derive(Clone)]
pub struct Queue(Sender<Option<Vec<u8>>>);

impl Queue {
    /// In order, and never waits.
    pub fn send(&self, request: &Request) {
        let mut message = vec![];
        if let Err(error) = pack(request, &mut message) {
            return eprintln!("a request was lost: {error}");
        }
        let _ = self.0.send(Some(message)); // it fails when the thread has ended, for the same reason
    }
}

pub struct Writer {
    queue: Queue,
    /// Nothing comes: it only ends, when the thread does. None once it's closed.
    end: Option<Receiver<Infallible>>,
    stream: UnixStream,
}

impl Writer {
    pub fn new(mut stream: UnixStream) -> Outcome<Self> {
        let own = stream.try_clone()?;
        let (queue, messages) = mpsc::channel::<Option<Vec<u8>>>();
        let (ends, end) = mpsc::channel();
        thread::Builder::new().name("writer".into()).spawn(move || {
            let _ends = ends;
            // It fails when the server is gone, and the thread that reads is already saying so.
            let _ = messages.iter().map_while(identity).try_for_each(|message| stream.write_all(&message));
        })?;
        Ok(Self { queue: Queue(queue), end: Some(end), stream: own })
    }

    pub const fn queue(&self) -> &Queue {
        &self.queue
    }

    /// Lets it finish. What a stuck server hasn't taken by then is dropped, or it would do much later what
    /// nobody waits for any more.
    pub fn close(&mut self) {
        let _ = self.queue.0.send(None);
        let Some(end) = self.end.take() else { return };
        if end.recv_timeout(GRACE) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
        let Ok(stream) = self.stream.try_clone() else { return };
        let cut = move || {
            let _ = end.recv_timeout(PATIENCE);
            let _ = stream.shutdown(Shutdown::Write); // it fails when the server is gone
        };
        let _ = thread::Builder::new().name("last words".into()).spawn(cut); // or they wait for the server
    }
}
