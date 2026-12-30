//! How one program gives something to another: by a pipe, whose other end the desktop hands over.

use std::{
    fs::File,
    io::{self, PipeReader, Read as _, Write as _},
    os::fd::OwnedFd,
    sync::{Arc, mpsc::channel},
    thread,
    time::Duration,
};

use rustix::io::ioctl_fionbio;

/// All that comes, if it ends before so long. Of what is longer than `most` one byte more comes, and no other. One that hangs keeps
/// a thread and nobody else, and one that never stops finds nobody there any more.
pub fn take(from: PipeReader, most: usize, patience: Duration) -> Option<Vec<u8>> {
    let (tell, told) = channel();
    let read = move || {
        let mut all = vec![];
        if from.take(most as u64 + 1).read_to_end(&mut all).is_ok() {
            let _ = tell.send(all); // it fails when nobody waits any more
        }
    };
    thread::Builder::new().name("taking".into()).spawn(read).ok()?;
    told.recv_timeout(patience).ok()
}

/// Writes this for whoever asked, for as long as they take to read it.
pub fn give(to: OwnedFd, text: Arc<str>) -> io::Result<()> {
    // Some make both ends of theirs so that nothing waits, and would get no more than what a pipe holds.
    ioctl_fionbio(&to, false)?;
    let write = move || {
        let _ = File::from(to).write_all(text.as_bytes()); // it fails when they have enough, or leave
    };
    thread::Builder::new().name("giving".into()).spawn(write).map(drop)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn all_of_it_comes_though_the_other_made_a_pipe_that_never_waits() {
        let text: Arc<str> = "é large ".repeat(1 << 17).into();
        let (from, to) = io::pipe().unwrap();
        ioctl_fionbio(&to, true).unwrap();
        give(to.into(), Arc::clone(&text)).unwrap();
        thread::sleep(Duration::from_millis(50)); // the pipe is full by then
        assert!(take(from, text.len(), Duration::from_secs(5)).unwrap() == text.as_bytes());
    }

    #[test]
    fn whoever_never_ends_holds_nobody() {
        let (from, mut to) = io::pipe().unwrap();
        to.write_all(b"half of it").unwrap();
        let start = Instant::now();
        assert_eq!(take(from, 1 << 20, Duration::from_millis(100)), None);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn whoever_never_stops_is_heard_no_more() {
        let (from, mut to) = io::pipe().unwrap();
        let floods = thread::spawn(move || while to.write_all(&[b'a'; 1000]).is_ok() {});
        let start = Instant::now();
        assert_eq!(
            take(from, 1 << 20, Duration::from_secs(10)).unwrap().len(),
            (1 << 20) + 1,
            "and it's known to be longer"
        );
        floods.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
