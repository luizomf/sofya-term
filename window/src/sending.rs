//! Files and pictures that are pasted or dropped into a tab of another machine, and have to be sent there first. Their
//! paths are typed once all has arrived. What its user types meanwhile waits here, or a line would run without the file
//! that it's about. If the file never arrives the typed text still goes there, but runs nothing.

use std::{
    collections::BTreeSet,
    mem,
    time::{Duration, Instant},
};

use crate::system::{Piece, typed};
use sofya_wire::{Action, Key, Request};

use crate::{
    far::{Courier, Load},
    tab::one_line,
};

/// How long a transfer may take before it shows. A picture is faster than this in most networks.
const MOMENT: Duration = Duration::from_millis(300);
const PACE: Duration = Duration::from_millis(200);
/// The time between a path and what was typed after it. Claude Code drops an Enter that comes while it reads the
/// picture, which took it less than 50 ms each time.
const BREATH: Duration = Duration::from_millis(100);
/// How long nothing may move before the transfer is given up. An ssh whose network is gone says nothing.
const SILENCE: Duration = Duration::from_secs(15);
/// After a failure, how long until the other side is asked for an answer. Anything that came before that says nothing
/// of now.
const SETTLED: Duration = Duration::from_millis(250);
/// How long the other side may take to answer before its user is told.
const WAIT: Duration = Duration::from_secs(1);
/// The longest name to show, in characters. A longer one leaves no room for the rest of the message.
const LONGEST: usize = 40;
const ENDING: usize = 12;

enum Stage {
    /// `stirs` counts what has moved, and `last` is when that last grew.
    OnItsWay { courier: Courier, stirs: u64, last: Instant },
    /// The text to paste.
    Arrived(String),
    /// The path was typed at this time.
    Pasted(Instant),
    /// It will never arrive. `is_asked` tells whether the other side was asked for an answer.
    Failed { when: Instant, is_asked: bool },
}

struct Sending {
    id: u64,
    /// The pane that it's for, wherever its user is by then.
    pane: u32,
    what: String,
    host: String,
    pieces: Vec<Piece>,
    began: Instant,
    stage: Stage,
    /// What was typed after it.
    held: Vec<Request>,
    /// Whether that may run a line. Not after an earlier one failed, since the line would miss it.
    may_run: bool,
}

/// Whether what is typed for a pane gets there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Open,
    /// Not now, or it isn't known.
    Shut,
    /// The pane is gone, or the program there has ended.
    Gone,
}

/// What a window of the app has on its way, in the order it was asked for.
#[derive(Default)]
pub struct Sendings {
    all: Vec<Sending>,
    /// Why the last one for a pane failed, until its user types there.
    wrong: Option<(u32, String)>,
}

/// The files and pictures of a clipboard or a drag, which another machine can't open here. None if it's only text.
pub fn loads(pieces: &[Piece]) -> Option<Vec<Load>> {
    let file = |piece: &Piece| match piece {
        Piece::File(path) => Some(Load::File(path.clone())),
        Piece::Text(_) => None,
    };
    let loads: Vec<_> = pieces.iter().filter_map(file).collect();
    (!loads.is_empty()).then_some(loads)
}

/// `a.png`, or `3 files`.
pub fn name(loads: &[Load]) -> String {
    match loads {
        [one] => short(&one_line(&one.name())),
        several => format!("{} files", several.len()),
    }
}

fn said(what: &str, host: &str, why: &str) -> String {
    format!("{what} didn't go to {host}: {why}")
}

fn short(name: &str) -> String {
    let count = name.chars().count();
    if count <= LONGEST {
        return name.into();
    }
    let start = name.chars().take(LONGEST - ENDING - 1);
    start.chain(['…']).chain(name.chars().skip(count - ENDING)).collect()
}

/// Only the pictures, for a program that looks for one after Control V.
pub fn pictures(pieces: &[Piece]) -> Option<Vec<Load>> {
    loads(pieces).filter(|loads| loads.len() == pieces.len() && loads.iter().all(Load::is_picture))
}

impl Sendings {
    /// Adds a transfer to `pane`. The paths there take the place of the files in `pieces`, or are pasted alone if
    /// that's empty.
    pub fn begin(&mut self, id: u64, pane: u32, [what, host]: [String; 2], pieces: Vec<Piece>, courier: Courier) {
        self.wrong = None;
        let began = Instant::now();
        let stage = Stage::OnItsWay { courier, stirs: 0, last: began };
        let may_run = self.of(pane).all(|sending| sending.may_run);
        self.all.push(Sending { id, pane, what, host, pieces, began, stage, held: vec![], may_run });
    }

    fn of(&self, pane: u32) -> impl Iterator<Item = &Sending> {
        self.all.iter().filter(move |sending| sending.pane == pane)
    }

    pub const fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Says in this pane that something wasn't sent, and why.
    pub fn refuse(&mut self, pane: u32, [what, host]: &[String; 2], why: &str) {
        self.wrong = Some((pane, said(what, host, why)));
    }

    /// The same with a complete message, for what was never to be sent. None takes the message away.
    pub fn complain(&mut self, pane: u32, why: Option<String>) {
        self.wrong.take_if(|(wrong, _)| *wrong == pane);
        self.wrong = why.map(|why| (pane, why)).or_else(|| self.wrong.take());
    }

    /// Keeps what is typed for this pane while something is on its way there. Otherwise gives it back.
    pub fn hold(&mut self, pane: u32, request: Request) -> Option<Request> {
        if let Some(last) = self.all.iter_mut().rfind(|sending| sending.pane == pane) {
            last.held.push(request);
            return None;
        }
        self.wrong.take_if(|(wrong, _)| *wrong == pane && is_press(&request));
        Some(request)
    }

    pub fn has(&self, id: u64) -> bool {
        self.all.iter().any(|sending| sending.id == id && sending.is_on_its_way())
    }

    /// Takes the result of a transfer: the paths there, or why it failed.
    pub fn end(&mut self, id: u64, how: Result<Vec<String>, String>) {
        let Some(at) = self.all.iter().position(|sending| sending.id == id && sending.is_on_its_way()) else { return };
        match how {
            Ok(paths) => self.all[at].stage = Stage::Arrived(there(&self.all[at].pieces, paths)),
            Err(why) => self.fail(at, Some(&why)),
        }
    }

    /// Gives up on the last one that goes to this pane. False if there's none.
    pub fn give_up(&mut self, pane: u32) -> bool {
        let last = self.all.iter().rposition(|sending| sending.pane == pane && sending.is_on_its_way());
        last.inspect(|at| self.fail(*at, None)).is_some()
    }

    /// Drops everything that this pane waits for, with what was typed after it, as a terminal does with Control C.
    pub fn forget(&mut self, pane: u32) {
        self.all.retain(|sending| sending.pane != pane);
    }

    /// What was typed after it still goes there, and runs nothing.
    fn fail(&mut self, at: usize, why: Option<&str>) {
        let failed = &mut self.all[at];
        failed.stage = Stage::Failed { when: Instant::now(), is_asked: false };
        let pane = failed.pane;
        if let Some(why) = why {
            self.wrong = Some((pane, said(&failed.what, &failed.host, why)));
        }
        self.all[at..].iter_mut().filter(|sending| sending.pane == pane).for_each(|sending| sending.may_run = false);
    }

    /// Gives up on what has been silent for too long. Returns the panes that have to be asked for an answer before
    /// `go_on`.
    pub fn look(&mut self) -> Vec<u32> {
        for at in 0..self.all.len() {
            if let Stage::OnItsWay { courier, stirs, last } = &mut self.all[at].stage {
                let now = courier.stirs();
                if now != *stirs {
                    (*stirs, *last) = (now, Instant::now());
                } else if last.elapsed() >= SILENCE && !courier.is_over() {
                    self.fail(at, Some(&format!("nothing moved for {} seconds", SILENCE.as_secs())));
                }
            }
        }
        let mut asked = vec![];
        for sending in &mut self.all {
            if let Stage::Failed { when, is_asked: is_asked @ false } = &mut sending.stage
                && when.elapsed() >= SETTLED
            {
                *is_asked = true;
                asked.push(sending.pane);
            }
        }
        asked
    }

    /// What each pane gets now, in order. `way` tells which of them would get it.
    pub fn go_on(&mut self, way: impl Fn(u32) -> Way) -> Vec<(u32, Vec<Request>)> {
        let panes: BTreeSet<_> = self.all.iter().map(|sending| sending.pane).collect();
        let mut free = vec![];
        for pane in panes {
            match way(pane) {
                Way::Open => free.push((pane, self.release(pane))),
                Way::Shut => {}
                Way::Gone => {
                    // Something else may run there by the time that it can be reached.
                    if self.of(pane).any(|sending| !sending.held.is_empty()) {
                        self.wrong = Some((pane, "what you typed is lost: what ran here had ended".into()));
                    }
                    self.forget(pane);
                }
            }
        }
        free
    }

    /// The path of the first one, if it arrived, and then what was typed after it, once the program has read the path.
    /// Then the same for the next.
    fn release(&mut self, pane: u32) -> Vec<Request> {
        let mut free = vec![];
        while let Some(at) = self.all.iter().position(|sending| sending.pane == pane) {
            match &mut self.all[at].stage {
                Stage::Arrived(text) => {
                    free.push(Request::Paste(mem::take(text)));
                    self.all[at].stage = Stage::Pasted(Instant::now());
                }
                Stage::Pasted(when) if when.elapsed() < BREATH => break,
                Stage::OnItsWay { .. } | Stage::Failed { is_asked: false, .. } => break,
                Stage::Pasted(_) | Stage::Failed { .. } => {
                    let Sending { held, may_run, .. } = self.all.remove(at);
                    free.extend(if may_run { held } else { unsent(held) });
                }
            }
        }
        free
    }

    /// What to say over this pane, once a transfer takes long enough to be noticed.
    pub fn note(&self, pane: u32) -> Option<String> {
        let wrong = || self.wrong.as_ref().filter(|(wrong, _)| *wrong == pane).map(|(_, why)| why.clone());
        for Sending { what, host, stage, began, .. } in self.of(pane) {
            match stage {
                Stage::OnItsWay { courier, .. } if began.elapsed() >= MOMENT => {
                    return Some(format!("sending {what} to {host} · {}% · Escape gives up", courier.progress()));
                }
                Stage::Failed { when, .. } if when.elapsed() >= WAIT => {
                    let why = wrong().map_or_default(|why| format!("{why} · "));
                    return Some(format!("{why}what you typed waits until {host} answers · Control C drops it"));
                }
                _ => {}
            }
        }
        wrong()
    }

    /// When there's something else to do or to say. What waits for a connection goes on when that is back.
    pub fn due(&self) -> Option<Instant> {
        let due = |Sending { stage, began, .. }: &Sending| match stage {
            // At fixed times, or frequent events, as during a film, would put it off forever.
            Stage::OnItsWay { .. } => {
                Some(*began + if began.elapsed() < MOMENT { MOMENT } else { PACE * (count(began.elapsed()) + 1) })
            }
            Stage::Arrived(_) => None,
            Stage::Pasted(when) => Some(*when + BREATH).filter(|due| *due > Instant::now()),
            Stage::Failed { when, is_asked: false } => Some(*when + SETTLED),
            Stage::Failed { when, .. } => Some(*when + WAIT).filter(|due| *due > Instant::now()),
        };
        self.all.iter().filter_map(due).min()
    }
}

impl Sending {
    const fn is_on_its_way(&self) -> bool {
        matches!(self.stage, Stage::OnItsWay { .. })
    }
}

/// What was typed, changed so that it runs nothing: from the first Enter on it's a paste, where an Enter is only a new
/// line. Keys with no text, such as arrows, are dropped. For a program that can't tell pastes, Sofya asks first.
fn unsent(mut held: Vec<Request>) -> Vec<Request> {
    let Some(enter) = held.iter().position(is_enter) else { return held };
    let mut text = String::new();
    for request in held.drain(enter..) {
        match request {
            request if is_enter(&request) && matches!(request, Request::Key(_)) => text.push('\n'),
            Request::Text(more)
                if more.contains(|letter: char| letter.is_control() && letter != '\n' && letter != '\r') => {}
            Request::Text(more) => text += &more.replace('\r', "\n"),
            Request::Paste(more) => text += &more,
            Request::Key(Key { action: Action::Release, .. }) => {}
            Request::Key(Key { code, .. }) if code == "Backspace" => drop(text.pop()),
            Request::Key(Key { text: Some(more), ctrl: false, alt: false, .. }) if !more.contains(char::is_control) => {
                text += &more;
            }
            _ => {}
        }
    }
    held.push(Request::Paste(text));
    held
}

fn count(elapsed: Duration) -> u32 {
    u32::try_from(elapsed.as_millis() / PACE.as_millis()).unwrap_or(u32::MAX - 1)
}

/// The same pieces, as they are typed on the other machine.
fn there(pieces: &[Piece], paths: Vec<String>) -> String {
    let mut paths = paths.into_iter().map(|path| Piece::File(path.into()));
    let mut there: Vec<_> = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::File(_) => paths.next(),
            Piece::Text(_) => Some(piece.clone()),
        })
        .collect();
    there.extend(paths);
    typed(&there)
}

const fn is_press(request: &Request) -> bool {
    !matches!(request, Request::Key(Key { action: Action::Release, .. }))
}

/// Whether this may run a line in a shell. Control J, M and O do too.
fn is_enter(request: &Request) -> bool {
    match request {
        Request::Key(Key { action: Action::Release, .. }) => false,
        Request::Key(Key { code, ctrl, plain, .. }) => {
            ["Enter", "NumpadEnter"].contains(&code.as_str()) || *ctrl && matches!(plain, Some('j' | 'm' | 'o'))
        }
        Request::Text(text) => text.contains(['\r', '\n']),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Request {
        Request::Text(text.into())
    }

    fn paste(text: &str) -> Request {
        Request::Paste(text.into())
    }

    fn key(code: &str, text: &str) -> Request {
        let (shift, ctrl, alt, text) = (false, false, false, Some(text.into()));
        Request::Key(Key { code: code.into(), action: Action::Press, shift, ctrl, alt, plain: None, text })
    }

    fn enter() -> Request {
        key("Enter", "\r")
    }

    /// A transfer for each of these panes, numbered from 0, with this typed after each.
    fn sending(panes: &[u32], typed: &[Request]) -> Sendings {
        let mut sendings = Sendings::default();
        for (id, pane) in panes.iter().enumerate() {
            sendings.begin(id as u64, *pane, ["a.png", "studio"].map(Into::into), vec![], Courier::idle());
            for request in typed {
                assert_eq!(sendings.hold(*pane, request.clone()), None);
            }
        }
        sendings
    }

    fn at(path: &str) -> Result<Vec<String>, String> {
        [path].map(|path| Ok(path.into())).into_iter().collect()
    }

    fn pass(sendings: &mut Sendings, time: Duration) {
        for sending in &mut sendings.all {
            sending.began -= time;
            match &mut sending.stage {
                Stage::OnItsWay { last: when, .. } | Stage::Pasted(when) | Stage::Failed { when, .. } => *when -= time,
                Stage::Arrived(_) => {}
            }
        }
    }

    /// All that this pane gets within a second.
    fn later(sendings: &mut Sendings, pane: u32) -> Vec<Request> {
        let mut all = vec![];
        for _ in 0..12 {
            sendings.look();
            let free = sendings.go_on(|_| Way::Open);
            all.extend(free.into_iter().filter(|(one, _)| *one == pane).flat_map(|(_, free)| free));
            pass(sendings, BREATH);
        }
        all
    }

    #[test]
    fn what_went_wrong_shows_over_its_window_until_somebody_types_there() {
        let mut sendings = Sendings::default();
        sendings.complain(1, Some("nothing answers there".into()));
        assert_eq!((sendings.note(1).as_deref(), sendings.note(2)), (Some("nothing answers there"), None));
        sendings.complain(2, None);
        assert_eq!(sendings.hold(2, text("a")), Some(text("a")));
        assert!(sendings.note(1).is_some(), "that was another window");
        sendings.hold(1, text("a"));
        assert_eq!(sendings.note(1), None);
        sendings.complain(1, Some("a".into()));
        sendings.complain(1, None);
        assert_eq!(sendings.note(1), None, "it's being tried again");
    }

    #[test]
    fn what_is_typed_after_a_picture_comes_after_it() {
        let mut sendings = sending(&[1, 1, 2], &[text("a"), enter()]);
        assert_eq!(sendings.hold(3, text("x")), Some(text("x")), "nothing goes there");
        sendings.end(1, at("/b c"));
        assert_eq!(later(&mut sendings, 1), [], "the first is still on its way");
        sendings.end(2, at("/c"));
        assert_eq!(sendings.go_on(|_| Way::Open), [(1, vec![]), (2, vec![paste("/c")])], "that's another window");
        assert_eq!(sendings.go_on(|_| Way::Open), [(1, vec![]), (2, vec![])], "and what takes it needs a moment");
        assert_eq!(later(&mut sendings, 2), [text("a"), enter()]);
        sendings.end(0, at("/a"));
        assert_eq!(sendings.hold(1, text("x")), None, "nor does anything pass before the rest");
        assert_eq!(
            later(&mut sendings, 1),
            [paste("/a"), text("a"), enter(), paste("/b\\ c"), text("a"), enter(), text("x")]
        );
        assert_eq!(sendings.hold(1, text("x")), Some(text("x")));
        assert!(!sendings.has(0) && sendings.is_empty());
    }

    #[test]
    fn nothing_typed_is_lost_and_no_line_runs_without_its_picture() {
        let line =
            [text("one"), enter(), key("KeyA", "a"), key("KeyB", "b"), key("Backspace", "\u{8}"), enter(), text("two")];
        let as_text = [text("one"), paste("\na\ntwo")];
        let mut sendings = sending(&[1], &line);
        sendings.end(0, Err("the way was cut".into()));
        assert_eq!(sendings.note(1).unwrap(), "a.png didn't go to studio: the way was cut");
        assert_eq!(later(&mut sendings, 1), as_text);
        assert!(sendings.note(1).is_some() && sendings.hold(1, text("x")).is_some());
        assert_eq!(sendings.note(1), None, "its user has read it");

        // The other one still arrives, and the line is about both.
        let mut sendings = sending(&[1, 1], &line);
        sendings.end(0, Err(String::new()));
        sendings.end(1, at("/b"));
        assert_eq!(later(&mut sendings, 1), [&as_text[..], &[paste("/b")], &as_text].concat());

        // What comes before a failure is complete.
        let mut sendings = sending(&[1, 1], &line);
        sendings.end(1, Err(String::new()));
        sendings.begin(2, 1, [String::new(), String::new()], vec![], Courier::idle());
        assert_eq!(sendings.hold(1, enter()), None);
        sendings.end(2, at("/c"));
        assert_eq!(later(&mut sendings, 1), [], "it waits for the first");
        sendings.end(0, at("/a"));
        let all = [&[paste("/a")][..], &line, &as_text, &[paste("/c"), paste("\n")]].concat();
        assert_eq!(later(&mut sendings, 1), all);
        for letter in ['j', 'm', 'o', 'k'] {
            let (action, shift, ctrl, alt) = (Action::Press, false, true, false);
            let code = format!("Key{}", letter.to_ascii_uppercase());
            let key = Request::Key(Key { code, action, shift, ctrl, alt, plain: Some(letter), text: None });
            let kept =
                if letter == 'k' { vec![text("a"), key.clone(), text("b")] } else { vec![text("a"), paste("\nb")] };
            assert_eq!(unsent(vec![text("a"), key, text("b")]), kept, "Control {letter}");
        }
        assert_eq!(unsent(vec![text("a\nb"), text("\u{1b}b"), key("ArrowLeft", "")]), [paste("a\nb")]);
    }

    #[test]
    fn what_is_typed_waits_for_a_way_that_was_cut() {
        let mut sendings = sending(&[1], &[text("a")]);
        sendings.end(0, Err("the way was cut".into()));
        assert_eq!(sendings.look(), [0; 0], "what is about to come was sent before");
        assert_eq!(sendings.go_on(|_| Way::Open), [(1, vec![])]);
        pass(&mut sendings, SETTLED);
        assert_eq!((sendings.look(), sendings.look()), (vec![1], vec![]), "asked once");
        pass(&mut sendings, WAIT);
        assert_eq!(sendings.go_on(|_| Way::Shut), []);
        assert!(
            sendings.note(1).unwrap().ends_with("cut · what you typed waits until studio answers · Control C drops it")
        );
        assert_eq!((sendings.hold(1, text("b")), sendings.due()), (None, None));
        assert_eq!(sendings.go_on(|_| Way::Open), [(1, vec![text("a"), text("b")])]);

        // It arrived, and then the connection was lost.
        let mut sendings = sending(&[1], &[enter()]);
        sendings.end(0, at("/a"));
        assert_eq!(sendings.go_on(|_| Way::Shut), []);
        assert_eq!(later(&mut sendings, 1), [paste("/a"), enter()]);

        let mut sendings = sending(&[1, 2], &[text("a")]);
        assert_eq!(sendings.go_on(|pane| if pane == 1 { Way::Gone } else { Way::Open }), [(2, vec![])]);
        assert!(!sendings.has(0) && sendings.has(1));
        assert!(sendings.note(1).unwrap().starts_with("what you typed is lost"));
    }

    #[test]
    fn nobody_waits_for_ever() {
        let mut sendings = sending(&[1, 1], &[text("a")]);
        assert_eq!(sendings.note(1), None, "it has just begun");
        pass(&mut sendings, MOMENT);
        assert_eq!(sendings.note(1).unwrap(), "sending a.png to studio · 0% · Escape gives up");
        pass(&mut sendings, SILENCE);
        sendings.look();
        assert!(!sendings.has(0) && !sendings.has(1));
        assert_eq!(sendings.note(1).unwrap(), "a.png didn't go to studio: nothing moved for 15 seconds");
        assert_eq!(later(&mut sendings, 1), [text("a"), text("a")]);

        // The app was busy, as with a question, and hasn't heard yet that it arrived.
        let mut sendings = sending(&[1], &[enter()]);
        if let Stage::OnItsWay { courier, .. } = &sendings.all[0].stage {
            courier.finish();
        }
        pass(&mut sendings, SILENCE);
        sendings.look();
        sendings.end(0, at("/a"));
        assert_eq!(later(&mut sendings, 1), [paste("/a"), enter()]);

        let mut sendings = sending(&[1, 1, 2], &[text("a")]);
        assert!(sendings.give_up(1), "at once");
        assert!(sendings.has(0) && !sendings.has(1), "the last one");
        assert!(sendings.give_up(1) && !sendings.give_up(1));
        assert_eq!(sendings.note(1), None, "whoever gave up knows");
        assert_eq!(later(&mut sendings, 1), [text("a"), text("a")]);
        sendings.forget(2);
        assert_eq!(sendings.hold(2, text("x")), Some(text("x")));
    }

    #[test]
    fn files_go_there_and_what_came_with_them_stays_beside_them() {
        let [file, word] = [Piece::File("/here/a b.png".into()), Piece::Text("and".into())];
        assert_eq!(loads(std::slice::from_ref(&word)), None);
        let pieces = [file.clone(), word, file.clone()];
        let found = loads(&pieces).unwrap();
        assert_eq!((name(&found), name(&found[..1])), ("2 files".into(), "a b.png".into()));
        let long = Load::File(format!("/here/{}\n.jpeg", "é".repeat(100)).into());
        assert_eq!(name(&[long]), format!("{}…{} .jpeg", "é".repeat(27), "é".repeat(6)));
        let keys = Piece::File("/here/keys.txt".into());
        assert!(pictures(&[file.clone(), file.clone()]).is_some());
        assert_eq!([pictures(&pieces), pictures(&[file, keys]), pictures(&[])], [None, None, None]);
        assert_eq!(there(&pieces, vec!["/there/1".into(), "/there/a b".into()]), "/there/1 and /there/a\\ b");
        assert_eq!(there(&[], vec!["/picture.png".into()]), "/picture.png", "it was in no file");
        // The other side says the path, and it's typed there, so nothing in it may act as a key.
        assert_eq!(there(&[], vec!["/a\u{1b}[201~\nid\n".into()]), "$'/a\\033[201~\\012id\\012'");
    }
}
