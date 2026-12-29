//! What's pasted or dropped into a tab of another machine and has to go there first: a file, or a picture. Its path there is
//! typed once all of it has arrived. What its user types meanwhile waits here, or a line would be sent without the picture that
//! it's about.

use std::{
    collections::BTreeSet,
    mem,
    time::{Duration, Instant},
};

use sofya_insert::{Piece, typed};
use sofya_wire::{Action, Key, Request};

use crate::{
    far::{Courier, Load},
    tab::one_line,
};

/// How long it may take before anything shows. Nobody notices less, and a picture takes less in most networks.
const MOMENT: Duration = Duration::from_millis(300);
/// Between two looks at how much has gone.
const PACE: Duration = Duration::from_millis(200);
/// Between a path and what was typed after it. Claude Code drops an Enter that comes while it takes the picture, which was
/// over in 50 ms each time.
const BREATH: Duration = Duration::from_millis(100);
/// Of a name, in characters, with what it is at its end. A longer one leaves no room for what's said of it.
const LONGEST: usize = 40;
const ENDING: usize = 12;

enum Stage {
    OnItsWay,
    /// What to paste.
    Arrived(String),
    /// Since when.
    Pasted(Instant),
}

struct Sending {
    /// No other has it.
    id: u64,
    /// The window that it's for, wherever its user is by then.
    pane: u32,
    what: String,
    /// What its machine is called.
    host: String,
    pieces: Vec<Piece>,
    courier: Courier,
    began: Instant,
    stage: Stage,
    held: Vec<Request>,
}

/// Those of a window of the app, in the order that they were asked for.
#[derive(Default)]
pub struct Sendings {
    all: Vec<Sending>,
    /// Why the last one for a window went nowhere, until its user types there.
    wrong: Option<(u32, String)>,
}

/// What a clipboard or a drag has that has to go to another machine before it's of any use there. None if it's only text.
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

impl Sendings {
    /// These are on their way to the window `pane`, to be pasted in the place of the files of `pieces`, or alone if there are none.
    pub fn begin(&mut self, id: u64, pane: u32, [what, host]: [String; 2], pieces: Vec<Piece>, courier: Courier) {
        self.wrong = None;
        let (began, stage, held) = (Instant::now(), Stage::OnItsWay, vec![]);
        self.all.push(Sending { id, pane, what, host, pieces, courier, began, stage, held });
    }

    /// Something didn't go to this window, for this reason.
    pub fn refuse(&mut self, pane: u32, [what, host]: &[String; 2], why: &str) {
        self.wrong = Some((pane, said(what, host, why)));
    }

    /// Keeps what's typed for this window, if something is on its way there. Gives it back if nothing is.
    pub fn hold(&mut self, pane: u32, request: Request) -> Option<Request> {
        self.wrong.take_if(|(wrong, _)| *wrong == pane && is_press(&request));
        match self.all.iter_mut().rfind(|sending| sending.pane == pane) {
            Some(last) => {
                last.held.push(request);
                None
            }
            None => Some(request),
        }
    }

    /// The window that this one is for. None if nobody waits for it any more.
    pub fn pane(&self, id: u64) -> Option<u32> {
        self.all.iter().find(|sending| sending.id == id).map(|sending| sending.pane)
    }

    /// It arrived, at these paths, or it didn't. Returns what its window gets now, in order.
    pub fn end(&mut self, id: u64, how: Result<Vec<String>, String>) -> Vec<Request> {
        let Some(at) = self.all.iter().position(|sending| sending.id == id) else { return vec![] };
        let sending = &mut self.all[at];
        let pane = sending.pane;
        match how {
            Ok(paths) => {
                sending.stage = Stage::Arrived(there(&sending.pieces, paths));
                self.release(pane)
            }
            Err(why) => {
                self.wrong = Some((pane, said(&sending.what, &sending.host, &why)));
                self.drop_at(at)
            }
        }
    }

    /// Its user doesn't want to wait for what goes to this window. Returns what they typed meanwhile, as `end`.
    pub fn give_up(&mut self, pane: u32) -> Vec<Request> {
        let last = self.all.iter().rposition(|sending| sending.pane == pane && sending.is_on_its_way());
        last.map_or_default(|at| self.drop_at(at))
    }

    /// What was typed after it stays for whoever comes before, or goes now. No line is sent that would be without it: from an
    /// Enter on nothing counts.
    fn drop_at(&mut self, at: usize) -> Vec<Request> {
        let Sending { pane, mut held, .. } = self.all.remove(at);
        if let Some(enter) = held.iter().position(is_enter) {
            held.truncate(enter);
            let mut index = 0;
            self.all.retain(|sending| {
                index += 1;
                sending.pane != pane || index <= at
            });
        }
        match self.all[..at].iter_mut().rfind(|sending| sending.pane == pane) {
            Some(before) => {
                before.held.extend(held);
                vec![]
            }
            None => held.into_iter().chain(self.release(pane)).collect(),
        }
    }

    /// The path of the first, if it arrived, and what was typed after it once that was read. Then the same for the next.
    fn release(&mut self, pane: u32) -> Vec<Request> {
        let mut free = vec![];
        while let Some(at) = self.all.iter().position(|sending| sending.pane == pane) {
            match &mut self.all[at].stage {
                Stage::Pasted(when) if when.elapsed() >= BREATH => free.extend(self.all.remove(at).held),
                Stage::OnItsWay | Stage::Pasted(_) => break,
                Stage::Arrived(text) => {
                    free.push(Request::Paste(mem::take(text)));
                    self.all[at].stage = Stage::Pasted(Instant::now());
                }
            }
        }
        free
    }

    /// What windows get by now, each by its number.
    pub fn go_on(&mut self) -> Vec<(u32, Vec<Request>)> {
        let panes: BTreeSet<_> = self.all.iter().map(|sending| sending.pane).collect();
        panes.into_iter().map(|pane| (pane, self.release(pane))).collect()
    }

    /// Only those for these windows go on.
    pub fn keep(&mut self, is_there: impl Fn(u32) -> bool) {
        self.all.retain(|sending| is_there(sending.pane));
    }

    /// What to say over this window. None as long as nobody would have noticed anything.
    pub fn note(&self, pane: u32) -> Option<String> {
        let slow = |sending: &&Sending| sending.pane == pane && sending.is_slow();
        if let Some(Sending { what, host, courier, .. }) = self.all.iter().find(slow) {
            return Some(format!("sending {what} to {host} · {}% · Escape gives up", courier.progress()));
        }
        self.wrong.as_ref().filter(|(wrong, _)| *wrong == pane).map(|(_, why)| why.clone())
    }

    /// Whether Escape is for one of these, as `note` says.
    pub fn takes_escape(&self, pane: u32) -> bool {
        self.all.iter().any(|sending| sending.pane == pane && sending.is_slow())
    }

    /// When there's something else to do or to say.
    pub fn due(&self) -> Option<Instant> {
        let due = |sending: &Sending| match sending.stage {
            Stage::Pasted(when) => when + BREATH,
            _ if sending.began.elapsed() < MOMENT => sending.began + MOMENT,
            // At a time that no other event puts off, as a film would.
            _ => sending.began + PACE * (count(sending.began.elapsed()) + 1),
        };
        self.all.iter().map(due).min()
    }
}

impl Sending {
    const fn is_on_its_way(&self) -> bool {
        matches!(self.stage, Stage::OnItsWay)
    }

    /// Its user may wonder where it is.
    fn is_slow(&self) -> bool {
        self.is_on_its_way() && self.began.elapsed() >= MOMENT
    }
}

/// How many times it was time to look.
fn count(elapsed: Duration) -> u32 {
    u32::try_from(elapsed.as_millis() / PACE.as_millis()).unwrap_or(u32::MAX - 1)
}

/// The same pieces, as they are typed there.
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

fn is_enter(request: &Request) -> bool {
    match request {
        Request::Key(Key { code, action, .. }) => {
            *action != Action::Release && ["Enter", "NumpadEnter"].contains(&code.as_str())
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

    fn enter() -> Request {
        let (shift, ctrl, alt) = (false, false, false);
        Request::Key(Key { code: "Enter".into(), action: Action::Press, shift, ctrl, alt, plain: None, text: None })
    }

    /// With one on its way for each of these windows, by the numbers 0, 1 and so on.
    fn sending(panes: &[u32]) -> Sendings {
        let mut sendings = Sendings::default();
        for (id, pane) in panes.iter().enumerate() {
            sendings.begin(id as u64, *pane, ["a.png", "studio"].map(Into::into), vec![], Courier::idle());
            assert_eq!(sendings.hold(*pane, text(&format!("after {id}"))), None);
        }
        sendings
    }

    fn at(path: &str) -> Vec<String> {
        vec![path.into()]
    }

    /// All that this window gets, now that a while has passed.
    fn later(sendings: &mut Sendings, pane: u32) -> Vec<Request> {
        let mut all = vec![];
        for _ in 0..9 {
            for sending in &mut sendings.all {
                if let Stage::Pasted(when) = &mut sending.stage {
                    *when -= BREATH;
                }
            }
            all.extend(sendings.go_on().into_iter().filter(|(one, _)| *one == pane).flat_map(|(_, free)| free));
        }
        all
    }

    #[test]
    fn what_is_typed_after_a_picture_comes_after_it() {
        let mut sendings = sending(&[1, 1, 2]);
        assert_eq!(sendings.hold(3, text("x")), Some(text("x")), "nothing goes there");
        assert_eq!(sendings.hold(1, enter()), None);
        assert_eq!(sendings.end(1, Ok(at("/b c"))), [], "the first is still on its way");
        assert_eq!(sendings.end(2, Ok(at("/c"))), [paste("/c")], "that's another window");
        assert_eq!(sendings.go_on(), [(1, vec![]), (2, vec![])], "and what takes it needs a moment");
        assert_eq!(later(&mut sendings, 2), [text("after 2")]);
        assert_eq!(sendings.end(0, Ok(at("/a"))), [paste("/a")]);
        assert_eq!(sendings.hold(1, text("x")), None, "nor does anything pass before the rest");
        assert_eq!(later(&mut sendings, 1), [text("after 0"), paste("/b\\ c"), text("after 1"), enter(), text("x")]);
        assert_eq!(sendings.hold(1, text("x")), Some(text("x")));
        assert_eq!(sendings.end(0, Ok(at("/a"))), [], "nobody waits for it");
    }

    #[test]
    fn a_line_never_goes_without_its_picture() {
        let mut sendings = sending(&[1]);
        assert_eq!(sendings.hold(1, enter()), None);
        assert_eq!(sendings.hold(1, text("more")), None);
        assert_eq!(sendings.end(0, Err("the way was cut".into())), [text("after 0")], "it waits at the prompt");
        assert_eq!(sendings.note(1).unwrap(), "a.png didn't go to studio: the way was cut");
        assert_eq!(sendings.note(2), None);
        assert!(sendings.hold(1, text("x")).is_some());
        assert_eq!(sendings.note(1), None, "its user has read it");

        let mut sendings = sending(&[1, 1]);
        assert_eq!(sendings.end(0, Err(String::new())), [text("after 0")], "the other one still comes");
        assert_eq!(sendings.end(1, Ok(at("/b"))), [paste("/b")]);
        assert_eq!(later(&mut sendings, 1), [text("after 1")]);

        let mut sendings = sending(&[1, 1]);
        assert_eq!(sendings.end(1, Err(String::new())), []);
        assert_eq!(sendings.end(0, Ok(at("/a"))), [paste("/a")]);
        assert_eq!(later(&mut sendings, 1), [text("after 0"), text("after 1")]);

        let mut sendings = Sendings::default();
        for id in 0..2 {
            sendings.begin(id, 1, ["a.png", "studio"].map(Into::into), vec![], Courier::idle());
            assert_eq!(sendings.hold(1, enter()), None);
        }
        assert_eq!(sendings.end(0, Err(String::new())), [], "nor what was for the next line");
        assert_eq!(sendings.end(1, Ok(at("/b"))), []);
    }

    #[test]
    fn whoever_waits_too_long_hears_of_it_and_may_give_up() {
        let mut sendings = sending(&[1, 1]);
        assert_eq!((sendings.note(1), sendings.takes_escape(1)), (None, false), "it has just begun");
        for sending in &mut sendings.all {
            sending.began -= MOMENT;
        }
        assert_eq!(sendings.note(1).unwrap(), "sending a.png to studio · 0% · Escape gives up");
        assert!(sendings.takes_escape(1) && !sendings.takes_escape(2) && sendings.due().is_some());
        assert_eq!(sendings.give_up(1), [], "the last one, and the other goes on");
        assert_eq!(sendings.give_up(1), [text("after 0"), text("after 1")]);
        assert_eq!((sendings.note(1), sendings.takes_escape(1), sendings.due()), (None, false, None));

        let mut sendings = sending(&[1, 2]);
        sendings.keep(|pane| pane == 2);
        assert_eq!((sendings.pane(0), sendings.pane(1)), (None, Some(2)));
    }

    #[test]
    fn files_go_there_and_what_came_with_them_stays_beside_them() {
        let [file, word] = [Piece::File("/here/a b.png".into()), Piece::Text("and".into())];
        assert_eq!(loads(std::slice::from_ref(&word)), None);
        let pieces = [file.clone(), word, file];
        let found = loads(&pieces).unwrap();
        assert_eq!((name(&found), name(&found[..1])), ("2 files".into(), "a b.png".into()));
        let long = Load::File(format!("/here/{}\n.jpeg", "é".repeat(100)).into());
        assert_eq!(name(&[long]), format!("{}…{} .jpeg", "é".repeat(27), "é".repeat(6)));
        assert_eq!(there(&pieces, vec!["/there/1".into(), "/there/a b".into()]), "/there/1 and /there/a\\ b");
        assert_eq!(there(&[], vec!["/picture.png".into()]), "/picture.png", "it was in no file");
        // Whoever is there says where it is, and it's typed there: nothing in it is a key.
        assert_eq!(there(&[], vec!["/a\u{1b}[201~\nid\n".into()]), "$'/a\\033[201~\\012id\\012'");
    }
}
