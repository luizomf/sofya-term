//! What runs at the end of a way: the ssh, the script that it gives to a shell there, and what that says.

use std::{
    ffi::OsString,
    io::{self, BufRead, BufReader, Read as _, Write as _},
    iter,
    process::{Child, ChildStderr, ChildStdin, Command, ExitStatus, Stdio},
    sync::{
        Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use sofya_panes::{readable, text::quote};

use super::There;
use crate::far::{Hop, through};

/// What runs there, in any shell that has POSIX's words.
const SCRIPT: &str = include_str!("../bring.sh");
/// Of what a shell may print before that, and of what went wrong, in bytes.
const LONGEST_NOISE: u64 = 1 << 20;
/// Of what went wrong, as it's shown, in letters.
const LONGEST_LINE: usize = 500;
/// For each machine of a way, until the last one says which it is.
const TO_ANSWER: Duration = Duration::from_secs(30);
/// To leave, once it has.
pub const TO_LEAVE: Duration = Duration::from_secs(10);
/// To take a kit. The script gives up before, and says why.
pub const TO_TAKE: Duration = Duration::from_mins(11);
/// Between two looks at whether an ssh is over.
const MOMENT: Duration = Duration::from_millis(20);

/// How long the machine at the end of a way has to say which one it is. A shell there may read a file that waits for something, and that
/// machine may be anybody's.
#[must_use]
pub fn longest_wait(way: &[Hop]) -> Duration {
    TO_ANSWER.saturating_mul(way.len().try_into().unwrap_or(u32::MAX))
}

/// Has a shell there run the script, which comes in, and isn't on the line: csh takes no line break between quotes. dd reads no byte
/// more than that. When something there read the first of it, the rest would do anything: it runs whole or not at all.
fn line() -> String {
    let script = script();
    let (size, sum) = (script.len(), cksum(script.as_bytes()));
    format!(
        "script=\"$(dd bs=1 count={size} 2> /dev/null)\"; \
         if [ \"$(printf %s \"$script\" | cksum)\" = \"{sum} {size}\" ]; then eval \"$script\"; \
         else echo \"A file that the shell there runs first, such as ~/.bashrc, read what was for Sofya\" >&2; exit 1; fi"
    )
}

/// A shell takes the line breaks from the end of what it keeps.
fn script() -> &'static str {
    SCRIPT.trim_end()
}

/// What `cksum` says of this, on any system that has POSIX's programs.
fn cksum(bytes: &[u8]) -> u32 {
    let size = iter::successors(Some(bytes.len()), |left| Some(left >> 8)).take_while(|left| *left > 0);
    let size = size.map(|left| left.to_le_bytes()[0]);
    let add = |sum: u32, byte: u8| {
        let first = sum ^ u32::from(byte) << 24;
        (0..8).fold(first, |sum, _| if sum >> 31 == 1 { sum << 1 ^ 0x04c1_1db7 } else { sum << 1 })
    };
    !bytes.iter().copied().chain(size).fold(0, add)
}

/// The first line that says which machine it is. A shell may say something of its own before.
fn hear(from: impl BufRead) -> io::Result<Option<There>> {
    let mut noise = from.take(LONGEST_NOISE);
    let mut line = vec![];
    while noise.read_until(b'\n', &mut line)? > 0 {
        if let Some(there) = str::from_utf8(&line).ok().and_then(There::read) {
            return Ok(Some(there));
        }
        line.clear();
    }
    Ok(None)
}

/// What happens at the end of a way. Whoever is there may say too much, or nothing for ever: what waits for it has a limit, and
/// the ssh ends with this.
pub struct Visit {
    ssh: Mutex<Child>,
    to: Option<ChildStdin>,
    /// What went wrong, once that's all.
    errors: Option<Receiver<Vec<u8>>>,
    pub there: Option<There>,
}

impl Visit {
    /// `more` and `first` are as in `ssh`. When nothing goes there after the script, whoever waits for more there hears that at once.
    pub fn begin(way: &[Hop], more: &[OsString], first: &[OsString], gives: bool) -> Result<Self, String> {
        let mut runs = OsString::from("exec sh -c ");
        runs.push(quote(line().as_ref()));
        let mut ssh = through(way, more, first, runs);
        if more.is_empty() {
            // A person who typed this reads what ssh says, and may have to answer, in their own time.
            return Self::of(ssh.stderr(Stdio::inherit()), None, gives);
        }
        Self::of(ssh.stderr(Stdio::piped()), Some(longest_wait(way)), gives)
    }

    /// Runs this, which gets there.
    fn of(ssh: &mut Command, limit: Option<Duration>, gives: bool) -> Result<Self, String> {
        let mut child = sofya_kernel::start(ssh.stdin(Stdio::piped()).stdout(Stdio::piped()))
            .map_err(|error| format!("ssh: {error}"))?;
        let (to, from) = (child.stdin.take(), child.stdout.take());
        let errors = child.stderr.take().map(overhear);
        let mut visit = Self { ssh: Mutex::new(child), to: None, errors, there: None };
        let (mut to, from) = to.zip(from).ok_or("ssh has no pipes")?;
        let hears = || {
            let _ = to.write_all(script().as_bytes()); // it fails when there's no way, which ssh says
            let to = gives.then_some(to);
            (hear(BufReader::new(from)), to)
        };
        let (there, to) = within(&visit.ssh, limit, hears).ok_or(
            "it took too long to answer. A file that its shell runs, such as ~/.bashrc, may be waiting for something",
        )?;
        visit.to = to;
        visit.there = there.map_err(|error| error.to_string())?;
        Ok(visit)
    }

    /// Waits for the end, with this for it to read, and says whether that went well.
    pub fn end(mut self, limit: Duration, give: impl FnOnce(ChildStdin) -> io::Result<()>) -> Result<(), String> {
        let to = self.to.take();
        let gives = || {
            let given = to.map_or(Ok(()), give);
            wait(&self.ssh).and_then(|left| given.map(|()| left))
        };
        let left = within(&self.ssh, Some(limit), gives).ok_or("it took too long, and didn't say how that went")?;
        if left.map_err(|error| error.to_string())?.success() && self.there.is_some() {
            return Ok(());
        }
        // Something else that this ssh began may hold that open, and nobody waits for it.
        let said = self.errors.take().and_then(|errors| errors.recv_timeout(TO_LEAVE).ok()).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let last = said
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .map(|line| readable(line).chars().take(LONGEST_LINE).collect());
        Err(last.unwrap_or_else(|| "Sofya didn't get there".into()))
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        end(&self.ssh);
    }
}

/// Does this, which waits for an ssh. None if it takes longer than that: then the ssh ends, and so does what waited.
fn within<T>(ssh: &Mutex<Child>, limit: Option<Duration>, does: impl FnOnce() -> T) -> Option<T> {
    let Some(limit) = limit else { return Some(does()) };
    let (doing, done) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let watches = scope.spawn(move || {
            let is_late = done.recv_timeout(limit) == Err(RecvTimeoutError::Timeout);
            if is_late {
                end(ssh);
            }
            is_late
        });
        let did = does();
        drop(doing);
        watches.join().is_ok_and(|is_late| !is_late).then_some(did)
    })
}

fn lock(ssh: &Mutex<Child>) -> MutexGuard<'_, Child> {
    ssh.lock().unwrap_or_else(PoisonError::into_inner)
}

fn end(ssh: &Mutex<Child>) {
    let mut ssh = lock(ssh);
    let _ = ssh.kill(); // it may be over
    let _ = ssh.wait();
}

/// It lets go of the ssh between two looks, for whoever has to end it.
fn wait(ssh: &Mutex<Child>) -> io::Result<ExitStatus> {
    loop {
        let left = lock(ssh).try_wait()?;
        if let Some(left) = left {
            return Ok(left);
        }
        thread::sleep(MOMENT);
    }
}

/// Reads what an ssh says of what went wrong while the rest goes on, or it would stop when nobody does. Of one that never ends that's
/// the beginning, and then nobody reads any more.
fn overhear(errors: ChildStderr) -> Receiver<Vec<u8>> {
    let (tell, told) = mpsc::channel();
    let hears = move || {
        let mut said = vec![];
        let _ = errors.take(LONGEST_NOISE).read_to_end(&mut said); // what came before that counts
        let _ = tell.send(said);
    };
    let _ = thread::Builder::new().name("errors".into()).spawn(hears); // then nobody knows what went wrong
    told
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    const SAYS: &str = "echo sofya Linux x86_64 none me box /home/me";
    const SOON: Duration = Duration::from_secs(1);
    /// Far less than any of these machines would take, and enough for a busy one of ours.
    const LATE: Duration = Duration::from_secs(20);

    /// One whose shell does this.
    fn machine(does: &str) -> Command {
        let mut machine = Command::new("sh");
        machine.args(["-c", does]).env("HOME", "/nowhere").stderr(Stdio::piped());
        machine
    }

    fn is_over(process: u32) -> bool {
        let mut looks = Command::new("ps");
        !sofya_kernel::output(looks.args(["-p", &process.to_string()])).unwrap().status.success()
    }

    #[test]
    fn a_machine_that_never_answers_is_given_up() {
        for does in ["exec sleep 60", &format!("cat > /dev/null; {}", line()), "echo Welcome; exec sleep 60"] {
            let began = Instant::now();
            let why = Visit::of(&mut machine(does), Some(SOON), true).err().unwrap();
            assert!(why.contains("took too long to answer"), "{does}: {why}");
            assert!((SOON..LATE).contains(&began.elapsed()), "{does}: {:?}", began.elapsed());
        }
    }

    #[test]
    fn a_script_that_a_shell_there_read_a_part_of_does_nothing() {
        for eaten in [1, 2, 700, script().len()] {
            let eats = format!("dd bs=1 count={eaten} > /dev/null 2>&1; {}", line());
            let visit = Visit::of(&mut machine(&eats), Some(LATE), false).unwrap();
            assert_eq!(visit.there, None, "{eaten}");
            let why = visit.end(LATE, |_| Ok(())).unwrap_err();
            assert!(why.contains("read what was for Sofya"), "{eaten}: {why}");
            // With a kit on its way there's more to read, and nothing of that is a script.
            let visit = Visit::of(&mut machine(&eats), Some(SOON), true);
            assert!(visit.err().unwrap().contains("took too long"), "{eaten}");
        }
    }

    #[test]
    fn a_sum_is_what_the_program_of_every_system_says() {
        let long = "sofya\n".repeat(20_000);
        for text in ["", "a", script(), &long] {
            let mut sums = Command::new("cksum");
            let mut sums = sofya_kernel::start(sums.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
            sums.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
            let said = String::from_utf8(sums.wait_with_output().unwrap().stdout).unwrap();
            let said: Vec<_> = said.split_whitespace().collect();
            assert_eq!(said, [cksum(text.as_bytes()).to_string(), text.len().to_string()]);
        }
        assert!(script().is_ascii(), "or a shell may count it in letters");
    }

    /// It answers, and then neither takes what comes nor leaves.
    #[test]
    fn a_machine_that_never_leaves_is_given_up_with_what_it_does_not_take() {
        let gives = |mut to: ChildStdin| to.write_all(&vec![0; 1 << 22]);
        for given in [true, false] {
            let visit = Visit::of(&mut machine(&format!("{SAYS}; exec sleep 60")), Some(LATE), true).unwrap();
            let (process, began) = (lock(&visit.ssh).id(), Instant::now());
            assert!(visit.there.is_some());
            let why = visit.end(SOON, |to| if given { gives(to) } else { Ok(()) }).unwrap_err();
            assert!(why.contains("took too long"), "{why}");
            assert!(began.elapsed() < LATE, "{:?}", began.elapsed());
            assert!(is_over(process));
        }
    }

    #[test]
    fn a_machine_that_never_stops_talking_takes_no_more_room_than_it_may() {
        let floods = "trap '' PIPE; while :; do echo no no no no no no no no; done";
        let visit = Visit::of(&mut machine(&format!("{SAYS}; exec >&2; {floods}")), Some(LATE), true).unwrap();
        let said = visit.errors.as_ref().unwrap().recv_timeout(LATE).unwrap();
        assert_eq!(said.len() as u64, LONGEST_NOISE);
        assert!(visit.end(SOON, |_| Ok(())).unwrap_err().contains("took too long"));

        let visit = Visit::of(&mut machine(floods), Some(LATE), true).unwrap();
        assert_eq!(visit.there, None);
        assert!(visit.end(SOON, |_| Ok(())).is_err());
    }

    /// More than a pipe has room for, as from a file that the shell runs first.
    #[test]
    fn what_a_shell_complains_of_first_holds_nothing_back() {
        let complains = "head -c 300000 /dev/zero | tr '\\0' x >&2";
        let visit = Visit::of(&mut machine(&format!("{complains}; {}", line())), Some(LATE), true).unwrap();
        assert!(visit.there.is_some());
        assert_eq!(visit.end(LATE, |_| Ok(())), Ok(()));

        let visit = Visit::of(&mut machine("echo first >&2; echo ' no room ' >&2; exit 3"), Some(LATE), true).unwrap();
        assert_eq!(visit.end(LATE, |_| Ok(())), Err("no room".into()));

        let visit = Visit::of(&mut machine(&format!("{complains}; exit 3")), Some(LATE), true).unwrap();
        assert_eq!(visit.end(LATE, |_| Ok(())), Err("x".repeat(LONGEST_LINE)), "it goes in a window");
    }
}
