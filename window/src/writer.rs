//! What goes to a server leaves from a thread of its own: one that has stopped reading would hold
//! whoever writes to it, and that can't be the thread that all the tabs share.

use std::{
    convert::Infallible,
    io::Write,
    os::unix::net::UnixStream,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

use crate::Outcome;

/// How long a tab that closes waits for its last words to leave. They take microseconds, and a large
/// paste some milliseconds.
const GRACE: Duration = Duration::from_millis(50);

pub struct Writer {
    /// None once it's closed.
    queue: Option<Sender<Vec<u8>>>,
    /// Nothing comes: it only ends, when the thread does.
    end: Receiver<Infallible>,
}

impl Writer {
    pub fn new(mut stream: UnixStream) -> Outcome<Self> {
        let (queue, messages) = mpsc::channel::<Vec<u8>>();
        let (ends, end) = mpsc::channel();
        thread::Builder::new().name("writer".into()).spawn(move || {
            let _ends = ends;
            // It fails when the server is gone, and the thread that reads is already saying so.
            let _ = messages.iter().try_for_each(|message| stream.write_all(&message));
        })?;
        Ok(Self { queue: Some(queue), end })
    }

    /// In order, and never waits.
    pub fn write(&self, message: Vec<u8>) {
        if let Some(queue) = &self.queue {
            let _ = queue.send(message); // it fails when the thread has ended, for the same reason
        }
    }

    /// Lets it finish. False if the server isn't reading.
    pub fn close(&mut self) -> bool {
        self.queue = None;
        self.end.recv_timeout(GRACE) == Err(RecvTimeoutError::Disconnected)
    }
}
