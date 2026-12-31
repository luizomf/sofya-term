//! Writes to a server from a thread of its own. If a server stops reading, whoever writes to it would block, and that
//! can't be the thread that all tabs share.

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

/// How long closing a tab waits for the last messages to be sent, which takes microseconds.
const GRACE: Duration = Duration::from_millis(50);
/// How long they have after that, with nobody waiting. A busy server may take a part of a second.
const PATIENCE: Duration = Duration::from_secs(2);

pub struct Writer {
    /// None once it's closed.
    queue: Option<Sender<Vec<u8>>>,
    /// Never gets a message, and only ends when the thread does. None once it's closed.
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
            // It fails when the server is gone, which the thread that reads reports.
            let _ = messages.iter().try_for_each(|message| (&*stream).write_all(&message));
        })?;
        Ok(Self { queue: Some(queue), end: Some(end), stream: own })
    }

    /// Sends messages in order, and never blocks.
    pub fn write(&self, message: Vec<u8>) {
        if let Some(queue) = &self.queue {
            let _ = queue.send(message); // it fails when the thread has ended, for the same reason
        }
    }

    /// Lets it finish. What a stuck server hasn't read in time is dropped, or it would run much later, when nobody
    /// expects it any more.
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
        let _ = thread::Builder::new().name("last words".into()).spawn(cut); // if this fails, they wait for the server
    }
}
