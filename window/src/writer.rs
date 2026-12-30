//! What goes to a server leaves from a thread of its own: one that has stopped reading would hold
//! whoever writes to it, and that can't be the thread that all the tabs share.

use std::{
    convert::Infallible,
    io::Write,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

use crate::Outcome;

/// How long a tab that closes waits for its last words to leave. They take microseconds.
const GRACE: Duration = Duration::from_millis(50);
/// And how long they have after that, with nobody waiting. A busy server takes a part of a second.
const PATIENCE: Duration = Duration::from_secs(2);

pub struct Writer {
    /// None once it's closed.
    queue: Option<Sender<Vec<u8>>>,
    /// Nothing comes: it only ends, when the thread does. None once it's closed.
    end: Option<Receiver<Infallible>>,
    stream: Arc<UnixStream>,
}

impl Writer {
    pub fn new(stream: Arc<UnixStream>) -> Outcome<Self> {
        let own = Arc::clone(&stream);
        let (queue, messages) = mpsc::channel::<Vec<u8>>();
        let (ends, end) = mpsc::channel();
        thread::Builder::new().name("writer".into()).spawn(move || {
            let _ends = ends;
            // It fails when the server is gone, and the thread that reads is already saying so.
            let _ = messages.iter().try_for_each(|message| (&*stream).write_all(&message));
        })?;
        Ok(Self { queue: Some(queue), end: Some(end), stream: own })
    }

    /// In order, and never waits.
    pub fn write(&self, message: Vec<u8>) {
        if let Some(queue) = &self.queue {
            let _ = queue.send(message); // it fails when the thread has ended, for the same reason
        }
    }

    /// Lets it finish. What a stuck server hasn't taken by then is dropped, or it would do much later what
    /// nobody waits for any more.
    pub fn close(&mut self) {
        self.queue = None;
        let Some(end) = self.end.take() else { return };
        if end.recv_timeout(GRACE) == Err(RecvTimeoutError::Disconnected) {
            let _ = self.stream.shutdown(Shutdown::Write); // it fails when the server is gone
            return;
        }
        let stream = Arc::clone(&self.stream);
        let cut = move || {
            let _ = end.recv_timeout(PATIENCE);
            let _ = stream.shutdown(Shutdown::Write); // it fails when the server is gone
        };
        let _ = thread::Builder::new().name("last words".into()).spawn(cut); // or they wait for the server
    }
}
