//! The thread that follows a machine. It hears what changes there for as long as there's a way, and looks for one again
//! when there isn't.

use std::{
    ffi::OsString,
    fs,
    io::{ErrorKind, Read as _},
    mem,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, ChildStdout, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use sofya_cli::{Answer, BEAT, Hop, News, Order, There, Why, can_bring, can_go, longest_wait, ssh};

use super::{
    Bare, Far, Machine, NOBODY, NoWay, Pace, Place, Reach, Told, key, next,
    pipe::{NOT_FOUND, last_words, refusal},
    place, say, share, sweep, weigh,
};
use crate::missing::Prompt;

/// How long to wait before each try, and from then on the last.
const WAITS: [Duration; 4] =
    [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(10)];
/// The same after a machine said no, to a key or to the one that it has: whoever counts those bans the address that
/// goes on asking, as fail2ban does at the fifth in ten minutes. Also where the ssh gets in and what's there is of no use, once
/// each of `WAITS` is over: each try is a login there.
const WAITS_REFUSED: [Duration; 5] = [
    Duration::from_mins(5),
    Duration::from_mins(10),
    Duration::from_mins(20),
    Duration::from_mins(30),
    Duration::from_hours(1),
];
/// How long after a try that was refused its user may ask for another, with Enter in a tab of it, by how many they asked
/// for in a row. Whoever presses it every few seconds with the wrong key gets four refusals in ten minutes, and not five.
const FLOORS: [Duration; 3] = [Duration::ZERO, Duration::from_mins(1), Duration::from_mins(5)];
/// For how long to look for a way to a machine since no tab has it any more, only to tell it what to close. After that
/// its shells stay, as they do when the app leaves meanwhile.
const LONGEST_OWED: Duration = Duration::from_mins(10);
/// How long a machine has to answer when the way to it may be gone, or when the network is another one.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long it has for what it was told before nobody used it any more.
const LAST_WORDS: Duration = Duration::from_secs(5);
const MOMENT: Duration = Duration::from_millis(50);
/// Of a line, in bytes. One that never ends isn't of `sofya relay`, and would take all the memory.
const LONGEST: usize = 1 << 23;
/// What ssh ends with when it's the ssh that failed.
const NO_WAY: i32 = 255;
/// How many lines a machine may say in a second. `sofya relay` waits a tenth of a second between two, and each has the app
/// look at all its windows again.
const MOST_LINES: u32 = 20;

/// Follows this one for as long as somebody uses it.
pub fn keep(far: Far, machine: &mut Machine) {
    let Ok((nudge, nudged)) = pair() else { return };
    let (slot, way) = (machine.slot, machine.way.clone());
    let follower = Follower { far, way, nudged, id: Some(machine.id.clone()), turn: next() };
    let turn = follower.turn;
    // It waits for whoever has the machine now.
    if thread::Builder::new().name("machine".into()).spawn(move || follower.follow(slot, None)).is_ok() {
        machine.reach = Reach { turn, nudge: Some(nudge), ..Reach::default() };
    }
}

/// Goes to one that nobody may know, and follows it if nobody does.
pub fn visit(far: Far, way: Vec<Hop>, visit: u64) {
    let tell = far.tell.clone();
    let went = pair().and_then(|(nudge, nudged)| {
        let follower = Follower { far, way, nudged, id: None, turn: next() };
        thread::Builder::new().name("machine".into()).spawn(move || follower.arrive(nudge, visit))
    });
    if let Err(error) = went {
        tell(Told::Arrived(visit, Err(error.to_string().into())));
    }
}

/// Looks first which machine that is, and who this ssh is there: a prompt of another is of somewhere that this doesn't get to.
pub fn look_at(far: Far, way: Vec<Hop>, prompt: Option<Prompt>, visit: u64) {
    before(far, way, visit, move |way| {
        let there = sofya_cli::look_at(way, &super::more())?;
        match prompt.filter(|prompt| !there.is_called(&prompt.user, &prompt.machine)) {
            Some(prompt) => Err(not_there(&prompt, &there, way).into()),
            None if there.has_one() => Ok(()),
            None => Err(bare(way, there)),
        }
    });
}

fn not_there(prompt: &Prompt, there: &There, way: &[Hop]) -> String {
    let host = way.last().map_or_default(Hop::host);
    format!(
        "You typed sofya at {prompt}, and the ssh in this window goes to {there}. Sofya goes by that ssh, so not into a container, to \
         another user or one ssh further. Nothing changed. To go to {there}: sofya --host {host}"
    )
}

/// Puts Sofya there first, if it's still the machine that its user said yes to.
pub fn bring(far: Far, Bare { way, there }: Bare, visit: u64) {
    before(far, way, visit, move |way| {
        sofya_cli::bring(way, &super::more(), &[], &Why::Agreed(there)).map(drop).map_err(NoWay::from)
    });
}

/// Goes there after this, if that went well.
fn before(far: Far, way: Vec<Hop>, visit: u64, first: impl FnOnce(&[Hop]) -> Result<(), NoWay> + Send + 'static) {
    let tell = far.tell.clone();
    let goes = move || match first(&way) {
        Ok(()) => self::visit(far, way, visit),
        Err(why) => (far.tell)(Told::Arrived(visit, Err(why))),
    };
    if let Err(error) = thread::Builder::new().name("before".into()).spawn(goes) {
        tell(Told::Arrived(visit, Err(error.to_string().into())));
    }
}

/// Of a machine that has no Sofya that runs: its user may want it there, if this can put it there.
fn bare(way: &[Hop], there: There) -> NoWay {
    match can_go(&there) {
        Ok(()) => {
            NoWay { said: format!("there's no Sofya on {there}"), bare: Some(Bare { way: way.to_vec(), there }.into()) }
        }
        Err(why) => why.into(),
    }
}

/// The one for this try, and the last of them from then on.
fn at(waits: &[Duration], tries: usize) -> Duration {
    waits.get(tries).or_else(|| waits.last()).copied().unwrap_or_default()
}

/// How long after a try its user may ask for another. Nobody is banned for logins that go well, and one that got in and still was told no
/// is none of those: what ran there may be another ssh.
fn floor(is_in: bool, said: &str, asked: usize) -> Duration {
    if is_in && !is_refusal(said) { Duration::ZERO } else { at(&FLOORS, asked) }
}

/// Whether ssh got there and was told no, by its last words. To ask again changes nothing until somebody does something
/// about it, and counts against the address that asks.
fn is_refusal(said: &str) -> bool {
    const REFUSALS: [&str; 3] =
        ["Permission denied", "Host key verification failed", "Too many authentication failures"];
    REFUSALS.iter().any(|refusal| said.contains(refusal))
}

/// Waits for the next try at a machine that said no. Somebody who asks for one sooner, with Enter in a tab of it, gets it once `floor` is over
/// since the last, and then it's `Nudged`.
fn rest_refused(nudged: &UnixStream, wait: Duration, floor: Duration) -> Stirred {
    let began = Instant::now();
    // What was asked for before it said no was for the try that it refused.
    loop {
        match stirs(None, nudged, Some(began)) {
            Stirred::Nudged(_) => {}
            Stirred::Left => return Stirred::Left,
            Stirred::From | Stirred::Late => break,
        }
    }
    let nudge = match stirs(None, nudged, Some(began + wait)) {
        Stirred::Nudged(nudge) => nudge,
        other => return other,
    };
    // Whatever else they ask for until then is the same wish.
    loop {
        match stirs(None, nudged, Some(began + floor.min(wait))) {
            Stirred::Nudged(_) => {}
            Stirred::Left => return Stirred::Left,
            Stirred::From | Stirred::Late => return Stirred::Nudged(nudge),
        }
    }
}

/// Why nobody goes on with a machine that says that it's the one that this app calls `host`, when that one isn't there.
fn elsewhere(host: &str, said: &str) -> String {
    let said = if said.is_empty() { String::new() } else { format!(": {said}") };
    format!("it says that it's {host}, which this app goes to by a way of its own, and there's none right now{said}")
}

/// The first one never holds who writes to it.
fn pair() -> std::io::Result<(UnixStream, UnixStream)> {
    let (nudge, nudged) = sofya_kernel::pair()?;
    nudge.set_nonblocking(true)?;
    Ok((nudge, nudged))
}

struct Follower {
    far: Far,
    way: Vec<Hop>,
    nudged: UnixStream,
    /// Of the machine that it's supposed to be.
    id: Option<String>,
    /// No other has it.
    turn: u64,
}

/// How it went to get to a machine: None if nobody uses it any more.
type Arrival = Result<Option<(Session, Box<News>)>, Failed>;

/// Why it's not there.
struct Failed {
    said: String,
    /// The ssh got in, and what's there is of no use: none of the network's doing.
    is_in: bool,
    /// Only because there's no Sofya at the end of the way.
    is_bare: bool,
}

impl From<String> for Failed {
    fn from(said: String) -> Self {
        Self { said, is_in: false, is_bare: false }
    }
}

/// An ssh that runs there.
struct Session {
    child: Child,
    from: ChildStdout,
    /// What came, up to the next end of a line, and how much of it is known to have none.
    line: Vec<u8>,
    looked: usize,
    socket: Option<PathBuf>,
    /// Where ssh writes the key of the machine, if it was asked to.
    key: Option<PathBuf>,
}

/// What may come next.
enum Next {
    News(Box<News>),
    /// Somebody wants it to look again.
    Nudged(Nudge),
    Late,
    /// The ssh is over.
    Over,
    /// Nobody uses the machine any more.
    Left,
}

impl Session {
    fn next(&mut self, nudged: &UnixStream, until: Option<Instant>) -> Next {
        loop {
            let end = self.line[self.looked..].iter().position(|byte| *byte == b'\n').map(|end| self.looked + end);
            self.looked = if end.is_some() { 0 } else { self.line.len() };
            if let Some(end) = end {
                let line: Vec<_> = self.line.drain(..=end).collect();
                match serde_json::from_slice(&line) {
                    Ok(news) => return Next::News(news),
                    Err(_) => continue, // a shell may say something of its own before
                }
            }
            match stirs(Some(&self.from), nudged, until) {
                Stirred::Late => return Next::Late,
                Stirred::Nudged(nudge) => return Next::Nudged(nudge),
                Stirred::Left => return Next::Left,
                Stirred::From => {}
            }
            let mut bytes = [0; 1 << 14];
            match self.from.read(&mut bytes) {
                Ok(0) => return Next::Over,
                Ok(size) if self.line.len() + size > LONGEST => {
                    let _ = self.child.kill(); // it's over already
                    return Next::Over;
                }
                Ok(size) => self.line.extend(&bytes[..size]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Next::Over,
            }
        }
    }
}

impl Session {
    /// It ends by itself once it has done all that it was told to.
    fn leave(mut self) {
        self.end_by(Instant::now() + LAST_WORDS);
    }

    /// Waits for it to end, until then.
    fn end_by(&mut self, late: Instant) {
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() >= late {
                let _ = self.child.kill(); // it may have just ended
                return;
            }
            thread::sleep(MOMENT);
        }
    }
}

impl Drop for Session {
    /// The others that go by its connection end with it.
    fn drop(&mut self) {
        let _ = self.child.kill(); // it may be over
        let _ = self.child.wait();
        // ssh removes the first too, when nobody kills it, and the second may never have been.
        for file in self.socket.iter().chain(&self.key) {
            let _ = fs::remove_file(file);
        }
    }
}

enum Stirred {
    From,
    Nudged(Nudge),
    Left,
    Late,
}

/// What wakes the thread that follows a machine, a byte each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Nudge {
    /// Its user wants it now, or a window of it lost its own way and would be back at once.
    Asked = b'.',
    /// The network may be another one.
    Moved = b'~',
}

fn stirs(from: Option<&ChildStdout>, nudged: &UnixStream, until: Option<Instant>) -> Stirred {
    loop {
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        let left = left.map(|left| Timespec::try_from(left).unwrap_or_default());
        let mut waiting = vec![PollFd::new(nudged, PollFlags::IN)];
        waiting.extend(from.map(|from| PollFd::new(from, PollFlags::IN)));
        match poll(&mut waiting, left.as_ref()) {
            Ok(0) => return Stirred::Late,
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            // It has no memory for that now, and would say so again at once.
            Err(_) => {
                thread::sleep(MOMENT);
                continue;
            }
        }
        if waiting.first().is_some_and(|nudged| nudged.revents().is_empty()) {
            return Stirred::From;
        }
        let mut said = [0; 64];
        return match (&*nudged).read(&mut said) {
            Ok(0) | Err(_) => Stirred::Left,
            Ok(size) if said[..size].contains(&(Nudge::Moved as u8)) => Stirred::Nudged(Nudge::Moved),
            Ok(_) => Stirred::Nudged(Nudge::Asked),
        };
    }
}

impl Follower {
    /// Gets there. What comes first is all that it has. None if nobody uses it any more.
    ///
    /// Somebody may wait for the answer, and do nothing else there until then: with a `limit` they get one.
    fn connect(&self, limit: Option<Duration>) -> Arrival {
        let until = limit.map(|limit| Instant::now() + limit);
        loop {
            let began = Instant::now();
            let mut session = self.start()?;
            loop {
                match session.next(&self.nudged, until) {
                    Next::News(news) if self.id.as_ref().is_none_or(|id| *id == news.machine) => {
                        return Ok(Some((session, news)));
                    }
                    Next::News(_) => {
                        let said = "that's another machine now".into();
                        return Err(Failed { said, is_in: true, is_bare: false });
                    }
                    // It may be calling by a network that is no more.
                    Next::Nudged(Nudge::Moved) if began.elapsed() > PATIENCE => break,
                    // Somebody who asks for it has it on its way, and another ssh would take as long. Only one that nobody answers is
                    // worth no more: that machine let it in, and hangs, since ssh gives up a network that says nothing.
                    Next::Nudged(Nudge::Asked) if began.elapsed() > longest_wait(&self.way) => break,
                    Next::Nudged(_) => {}
                    Next::Late => return Err(String::from("it took too long to answer").into()),
                    Next::Over => {
                        // It may have closed only what it had to say, and stay.
                        if let Some(until) = until {
                            session.end_by(until);
                        }
                        let said = self.why(&mut session);
                        let code = session.child.wait().ok().and_then(|status| status.code());
                        let is_in = code.is_some_and(|code| code != NO_WAY);
                        return Err(Failed { said, is_in, is_bare: code == Some(NOT_FOUND) });
                    }
                    Next::Left => return Ok(None),
                }
            }
        }
    }

    fn start(&self) -> Result<Session, String> {
        let socket = self.far.socket();
        let mut first = socket.as_deref().map_or_default(|socket| {
            socket.parent().into_iter().for_each(sweep);
            share(socket, true)
        });
        // Of the machine itself: one that is reached through another has the key that the other says.
        let [hop] = self.way.as_slice() else { return self.run(&first, socket, None) };
        let key = self.far.key_file();
        let asks = key.as_deref().and_then(|file| key::ask(hop, file));
        let key = key.filter(|_| asks.is_some());
        first.extend(asks.unwrap_or_default());
        self.run(&first, socket, key)
    }

    fn run(&self, first: &[OsString], socket: Option<PathBuf>, key: Option<PathBuf>) -> Result<Session, String> {
        let mut command = ssh(&self.way, &super::more(), first, &["relay".into(), "--orders".into()]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = sofya_kernel::start(&mut command).map_err(|error| format!("ssh: {error}"))?;
        let from = child.stdout.take().ok_or("ssh has no output")?;
        Ok(Session { child, from, line: vec![], looked: 0, socket, key })
    }

    fn why(&self, session: &mut Session) -> String {
        let said = last_words(&mut session.child);
        match session.child.wait().map(|status| status.code()) {
            Ok(Some(code)) if code != NO_WAY => refusal(code, &said, &self.way.last().map_or_default(Hop::host)),
            _ => said,
        }
    }

    /// Finds out which machine it is, and follows it if it's new here or if nobody does. One that only says that it's a machine
    /// of another way isn't asked any further: this goes to that machine, by the way that it has.
    fn arrive(mut self, nudge: UnixStream, visit: u64) {
        let told = self.far.tell.clone();
        let tell = move |how| told(Told::Arrived(visit, how));
        let mut claimed: Option<String> = None;
        let mut ahead = self.go_ahead();
        let mut early = None;
        loop {
            let (session, news) = match early.take().unwrap_or_else(|| self.connect(Some(longest_wait(&self.way)))) {
                Ok(Some(there)) => there,
                Ok(None) => return,
                Err(Failed { said, is_bare, .. }) => {
                    return tell(Err(match claimed {
                        Some(host) => elsewhere(&host, &said).into(),
                        None if is_bare => self.look(said),
                        None if said.is_empty() => "there's no way there".into(),
                        None => said.into(),
                    }));
                }
            };
            if news.machine == self.far.here {
                return tell(Ok(None));
            }
            // It said who it is, so ssh took its key.
            let key = session.key.as_deref().and_then(key::read);
            let mut machines = self.far.machines();
            let index = match place(&mut machines, &self.way, &news.machine, key.as_deref()) {
                Ok(Place::Own(index)) => index,
                Ok(Place::Elsewhere(index)) => {
                    let machine = &mut machines[index];
                    let (slot, host, is_there) = (machine.slot, machine.host(), machine.is_there());
                    if is_there {
                        (machine.is_used, machine.is_expected) = (true, true);
                    } else if claimed.is_none() {
                        (self.way, self.id) = (machine.way.clone(), Some(machine.id.clone()));
                    }
                    drop(machines);
                    // Somebody is on the way to it already, if it's the one that it seemed to be.
                    let gone = ahead.take().filter(|(way, _)| !is_there && claimed.is_none() && *way == self.way);
                    early = gone.and_then(|(_, went)| went.join().ok());
                    match (is_there, &claimed) {
                        (true, _) => return tell(Ok(Some(slot))),
                        (false, Some(_)) => return tell(Err(elsewhere(&host, "").into())), // its way changed meanwhile
                        (false, None) => claimed = Some(host),
                    }
                    continue;
                }
                Err(why) => {
                    drop(machines);
                    return tell(Err(why.into()));
                }
            };
            let machine = &mut machines[index];
            (machine.is_used, machine.is_expected) = (true, true);
            let slot = machine.slot;
            let is_there = machine.is_there();
            if is_there {
                machine.note_way(&self.way);
            } else {
                // This is the way that works, whatever there was before.
                machine.go_by(&self.way);
                machine.reach = Reach { turn: self.turn, nudge: Some(nudge), ..Reach::default() };
            }
            drop(machines);
            if is_there {
                self.far.save(true); // that machine may have nothing to say for long
                return tell(Ok(Some(slot)));
            }
            self.id = Some(news.machine.clone());
            return self.follow(slot, Some((session, news, visit)));
        }
    }

    /// Whether Sofya could go to the machine at the end of this way, which has none, before anybody is asked about it.
    fn look(&self, said: String) -> NoWay {
        if !can_bring() {
            return said.into();
        }
        sofya_cli::look_at(&self.way, &super::more()).map_or_else(NoWay::from, |there| bare(&self.way, there))
    }

    /// Goes to a machine that is known, by its own way, while this goes through another to what has the same name there: if that
    /// says that it's that machine, the one at the end of its own way is to say so, and each takes its time to answer. None if
    /// no machine looks like it, or if more than one does.
    fn go_ahead(&self) -> Option<(Vec<Hop>, JoinHandle<Arrival>)> {
        let [_, .., last] = self.way.as_slice() else { return None };
        let machines = self.far.machines();
        // One that no tab has is let go of in a moment, though somebody follows it still.
        let is_like = |machine: &&Machine| {
            let stays = machine.is_there() && machine.is_used;
            !stays && machine.way != self.way && machine.way.last().is_some_and(|hop| hop.host() == last.host())
        };
        let mut like = machines.iter().filter(is_like);
        let (Some(machine), None) = (like.next(), like.next()) else { return None };
        let (far, way, id) = (self.far.clone(), machine.way.clone(), Some(machine.id.clone()));
        drop(machines);
        let follower = Self { far, way: way.clone(), nudged: self.nudged.try_clone().ok()?, id, turn: self.turn };
        let went = thread::Builder::new()
            .name("machine".into())
            .spawn(move || follower.connect(Some(longest_wait(&follower.way))));
        Some((way, went.ok()?))
    }

    /// Until nobody uses it.
    fn follow(self, slot: u32, mut arrived: Option<(Session, Box<News>, u64)>) {
        let (mut tries, mut refusals, mut asked) = (0, 0_usize, 0);
        // How many times in a row it got there for nothing.
        let mut vain = 0_usize;
        let mut unused: Option<Instant> = None;
        loop {
            self.far.save(false);
            let went = match arrived.take() {
                Some((session, news, visit)) => Ok(Some((session, news, Some(visit)))),
                None => self.connect(None).map(|there| there.map(|(session, news)| (session, news, None))),
            };
            let mut is_in = false;
            let said = match went {
                Ok(None) => return,
                Err(failed) => {
                    is_in = failed.is_in;
                    failed.said
                }
                Ok(Some((mut session, news, visit))) => {
                    (tries, refusals, asked, vain) = (0, 0, 0, 0);
                    self.begin(slot, &mut session, &news);
                    if let Some(visit) = visit {
                        (self.far.tell)(Told::Arrived(visit, Ok(Some(slot))));
                    }
                    let Some(said) = self.listen(slot, &mut session) else { return session.leave() };
                    said
                }
            };
            refusals = if is_refusal(&said) { refusals + 1 } else { 0 };
            vain = if is_in { vain + 1 } else { 0 };
            let refused = refusals.checked_sub(1).or_else(|| vain.checked_sub(WAITS.len() + 1));
            let refused = refused.map(|times| at(&WAITS_REFUSED, times));
            let floor = floor(is_in, &said, asked);
            // The way out first: a tab has room for little more.
            let said = match refused {
                Some(wait) => format!("Enter asks again, or wait {} min · {said}", wait.as_secs() / 60),
                None => said,
            };
            let lost = self.change(slot, |machine| {
                (machine.reach.orders, machine.reach.socket, machine.reach.said) = (None, None, said);
                machine.reach.pages.clear();
                (machine.host(), mem::take(&mut machine.reach.asked))
            });
            (self.far.tell)(Told::Listed);
            // Whoever waits for these would do it for ever.
            for (host, id) in lost.iter().flat_map(|(host, asked)| asked.iter().map(move |id| (host, *id))) {
                let wrong = Some(format!("the way to {host} was cut before it answered"));
                (self.far.tell)(Told::Answered(Answer { id, wrong, ..Answer::default() }));
            }
            // Nobody sees that it's looked for, so not for ever.
            match self.change(slot, |machine| machine.is_used) {
                Some(false) if unused.get_or_insert_with(Instant::now).elapsed() > LONGEST_OWED => {
                    self.change(slot, |machine| (machine.owed.clear(), machine.reach = Reach::default()));
                    return;
                }
                Some(false) => {}
                _ => unused = None,
            }
            // Those that wait for the same network come to it each at its time.
            let rested = match refused {
                Some(wait) => rest_refused(&self.nudged, wait, floor),
                None => stirs(None, &self.nudged, Some(Instant::now() + at(&WAITS, tries))),
            };
            match rested {
                Stirred::Left => return,
                // Only a try that somebody asked for after a no counts as theirs.
                Stirred::Nudged(_) => (tries, asked) = (0, if refused.is_some() { asked + 1 } else { 0 }),
                Stirred::From | Stirred::Late => (tries, asked) = (tries + 1, 0),
            }
        }
    }

    /// None if it has left meanwhile.
    fn change<T>(&self, slot: u32, change: impl FnOnce(&mut Machine) -> T) -> Option<T> {
        self.far.with(slot, |machine| (machine.reach.turn == self.turn).then(|| change(machine))).flatten()
    }

    fn begin(&self, slot: u32, session: &mut Session, news: &News) {
        let weighed = weigh(news);
        let key = session.key.as_deref().and_then(key::read);
        self.change(slot, |machine| {
            machine.key = key.or_else(|| machine.key.take());
            machine.take(news, &weighed, true);
            machine.reach.orders = session.child.stdin.take();
            machine.reach.socket.clone_from(&session.socket);
            machine.reach.said.clear();
            machine.say_all(&self.far.here);
        });
        self.far.save(true);
        (self.far.tell)(Told::Listed);
        self.renew(slot, session);
    }

    /// Brings a newer Sofya there, by the same connection, if an app brought the one that it has. What runs there keeps its own.
    fn renew(&self, slot: u32, session: &Session) {
        let is_first = self.change(slot, |machine| !mem::replace(&mut machine.is_renewed, true)).unwrap_or_default();
        let Some(socket) = session.socket.clone().filter(|_| is_first) else { return };
        let way = self.way.clone();
        let renews = move || {
            if let Err(why) = sofya_cli::renew(&way, &super::more(), &share(&socket, false)) {
                eprintln!("the Sofya there stays as it was: {why}");
            }
        };
        let _ = thread::Builder::new().name("renew".into()).spawn(renews); // the next app does it
    }

    /// Takes what it says until the way is gone, and returns what ssh said then. None if nobody uses it any more.
    fn listen(&self, slot: u32, session: &mut Session) -> Option<String> {
        let mut late = None;
        let mut beat = Instant::now() + BEAT;
        let mut pace = Pace::new(MOST_LINES);
        loop {
            if beat <= Instant::now() {
                self.change(slot, Machine::beat)?;
                beat = Instant::now() + BEAT;
            }
            // What changed waits here to be written down, if that was done a moment ago.
            let unsaved = self.far.save(false);
            let until = late.unwrap_or(beat).min(beat);
            match session.next(&self.nudged, Some(unsaved.map_or(until, |unsaved| unsaved.min(until)))) {
                Next::News(mut news) => {
                    let was_unsure = late.take().is_some();
                    let (weighed, answers) = (weigh(&news), mem::take(&mut news.answers));
                    let take = |machine: &mut Machine| {
                        let answers = machine.take_answers(answers);
                        // It was only followed to hear what to close, and has.
                        if !machine.is_followed() {
                            machine.reach = Reach::default();
                        }
                        (machine.take(&news, &weighed, false), answers)
                    };
                    // None once it has let go of the machine, here or elsewhere.
                    let (changed, answers) = self.change(slot, take)?;
                    self.far.save(changed);
                    if was_unsure || !(news.windows.is_empty() && news.gone.is_empty()) {
                        (self.far.tell)(Told::Listed);
                    }
                    for answer in answers.into_iter().filter(|answer| answer.id != NOBODY) {
                        (self.far.tell)(Told::Answered(answer));
                    }
                    pace.wait();
                }
                Next::Nudged(_) => {
                    let ask = |machine: &mut Machine| {
                        machine.reach.orders.as_mut().is_some_and(|to| say(to, NOBODY, Order::Answer).is_ok())
                    };
                    if !self.change(slot, ask)? {
                        return Some(String::new());
                    }
                    late = late.or_else(|| Some(Instant::now() + PATIENCE));
                }
                // It may be only the time to write something down.
                Next::Late if late.is_none_or(|late| late > Instant::now()) => {}
                Next::Late => return Some(String::new()),
                Next::Over => return Some(self.why(session)),
                Next::Left => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Write as _, process::Command};

    use super::*;

    #[test]
    fn a_line_comes_whole_and_one_that_never_ends_ends_the_way() {
        let news = r#"{"machine":"a","windows":[],"gone":[7]}"#;
        let line = format!("printf 'Welcome\\n{{'; sleep 0.1; printf '%s\\n' '{}'; yes | tr -d '\\n'", &news[1..]);
        let mut child = sofya_kernel::start(Command::new("sh").arg("-c").arg(line).stdout(Stdio::piped())).unwrap();
        let from = child.stdout.take().unwrap();
        let mut session = Session { child, from, line: vec![], looked: 0, socket: None, key: None };
        let (_nudge, nudged) = pair().unwrap();
        assert!(matches!(session.next(&nudged, None), Next::News(news) if news.gone == [7]));
        assert!(matches!(session.next(&nudged, None), Next::Over));
        assert!(session.line.len() <= LONGEST);
    }

    #[test]
    fn an_ssh_that_says_no_more_and_stays_ends_in_time() {
        let mut stays = Command::new("sh");
        stays.args(["-c", "exec >&-; exec sleep 60"]).stdout(Stdio::piped());
        let mut child = sofya_kernel::start(&mut stays).unwrap();
        let from = child.stdout.take().unwrap();
        let mut session = Session { child, from, line: vec![], looked: 0, socket: None, key: None };
        let (_nudge, nudged) = pair().unwrap();
        assert!(matches!(session.next(&nudged, None), Next::Over));
        let began = Instant::now();
        session.end_by(began + Duration::from_millis(200));
        assert_eq!(session.child.wait().unwrap().code(), None);
        assert!(began.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_machine_that_says_no_is_not_one_that_is_away() {
        for said in [
            "me@box: Permission denied (publickey,password).",
            "Host key verification failed.",
            "Received disconnect from 10.0.0.1 port 22:2: Too many authentication failures",
        ] {
            assert!(is_refusal(said), "{said}");
        }
        for said in [
            "",
            "Could not resolve hostname box: nodename nor servname provided, or not known",
            "connect to host box port 22: Connection refused",
            "connect to host box port 22: Operation timed out",
            "Connection closed by remote host",
        ] {
            assert!(!is_refusal(said), "{said}");
        }
    }

    #[test]
    fn a_machine_that_lets_its_user_in_may_be_asked_again_at_once_unless_something_said_no() {
        assert_eq!(floor(true, "there's no Sofya on box", 9), Duration::ZERO);
        for is_in in [true, false] {
            assert_eq!(floor(is_in, "box: me@cave: Permission denied (publickey).", 1), FLOORS[1]);
        }
    }

    #[test]
    fn whoever_asks_a_machine_that_said_no_waits_for_the_floor_and_asks_once() {
        let (nudge, nudged) = pair().unwrap();
        let wait = Duration::from_millis(400);
        let began = Instant::now();
        assert!(matches!(rest_refused(&nudged, wait, Duration::ZERO), Stirred::Late), "nobody asked");
        assert!(began.elapsed() >= wait);
        (&nudge).write_all(b".").unwrap();
        let began = Instant::now();
        assert!(matches!(rest_refused(&nudged, wait, Duration::ZERO), Stirred::Late), "that was before it said no");
        assert!(began.elapsed() >= wait);
        let ask = |after: Duration| {
            let mut nudge = nudge.try_clone().unwrap();
            thread::spawn(move || {
                thread::sleep(after);
                nudge.write_all(b"..").unwrap();
            })
        };
        let (began, asking) = (Instant::now(), ask(wait / 10));
        assert!(matches!(rest_refused(&nudged, wait, Duration::ZERO), Stirred::Nudged(Nudge::Asked)));
        assert!(began.elapsed() < wait / 2, "at once");
        asking.join().unwrap();
        let (began, asking) = (Instant::now(), ask(wait / 10));
        assert!(matches!(rest_refused(&nudged, wait, wait / 2), Stirred::Nudged(Nudge::Asked)));
        assert!(began.elapsed() >= wait / 2 && began.elapsed() < wait, "no sooner than the floor");
        asking.join().unwrap();
        drop(nudge);
        assert!(matches!(rest_refused(&nudged, wait, Duration::ZERO), Stirred::Left));
    }
}
