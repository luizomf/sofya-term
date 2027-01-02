//! The commands that use a window without showing it: they type in it, wait for it and read it. Scripts and agents
//! drive others with these.

use std::{
    ffi::{OsStr, OsString},
    io::{self, IsTerminal as _, Read as _, Write as _},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane, Start, Windows, readable};
use sofya_wire::{Activity, Capture, How, Part, Reply, Request, Step, Stop, Typing, Until};

use crate::{
    Done, Failure, SIZE,
    between::{Pair, Waiting},
    environment, first,
    give::{Order, milliseconds},
    is_from_afar,
    keys::key,
    options::Given,
    owed, own_number,
    paint::{self, Tone},
    parse, parse_with, suggested,
    talk::Talk,
    unsaid,
};

/// How long to wait while somebody has an unfinished line there. `--timeout` is for the work, which may take an hour,
/// so it only makes this shorter: whoever left that line may be asleep.
const PATIENCE: Duration = Duration::from_secs(10);
pub const FOUND: &str = "found";
pub const QUIET: &str = "quiet";
/// The long options of `type`. `--host` adds `bytes`, the size of the input, so that the other side knows whether all
/// of it came.
const WORDS: [&str; 9] = ["enter", "no-wait", "anyway", "shell", "untagged", "timeout=", "text=", "quiet=", "bytes="];

pub fn type_in(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("type", arguments, "", "t", &WORDS)?;
    let enter = given.has_word("enter");
    check_order(&given, arguments)?;
    let timeout = seconds(&given, "timeout")?;
    let until = until(&given)?;
    if !enter && until.is_some() {
        return Err(Failure::Usage("--text waits for what comes after an --enter, and there's none".into()));
    }
    if until.is_some() && given.has_word("no-wait") {
        return Err(Failure::Usage("--no-wait is for not waiting".into()));
    }
    let mut text = text(&given, enter)?;
    let anyway = given.has_word("anyway");
    let wants_to_wait = enter && !given.has_word("no-wait");
    let (pane, from) = other(list, &given, "type")?;
    if wants_to_wait && from == Some(pane.number) {
        return Err("this window can't be done while it waits for itself: --no-wait only types".to_owned().into());
    }
    if text.is_empty() && !enter {
        return Err(Failure::Usage("type needs something to type, in its words or in its input".into()));
    }
    let patience =
        (!anyway && !text.is_empty()).then(|| milliseconds(timeout.map_or(PATIENCE, |timeout| timeout.min(PATIENCE))));
    let late = timeout.map(|timeout| Instant::now() + timeout);
    let pair = Pair::of(list, from, pane.number);
    let agent = if given.has_word("shell") {
        pair.forget();
        None
    } else {
        pair.agent(timeout.map_or(PATIENCE, |timeout| timeout.min(PATIENCE)))?
    };
    // An answer to what it asks is no message, and has to be as it is.
    let is_message = !text.is_empty() && !is_command(&text) && is_heard(agent.as_ref());
    let is_message = is_message && pair.is_from_an_agent();
    if is_message && !enter && given.has_word("no-wait") {
        // It thinks that this sends it, and would wait for an answer for good.
        return Err(Failure::Usage("nothing was typed: --no-wait goes with --enter, which sends the message".into()));
    }
    if is_message && !given.has_word("untagged") {
        text = pair.sign(&text);
    }
    let mut steps = vec![];
    steps.extend((!text.is_empty()).then(|| Step::Paste(text.clone())));
    steps.extend(enter.then(|| key("Enter").map(Step::Key)).flatten());
    let for_agent = agent.is_some();
    let is_for_a_stop = wants_to_wait && until.is_none();
    let waiting = if is_for_a_stop { pair.wait() } else { None };
    let is_round = is_for_a_stop && waiting.is_none();
    let is_answer = is_for_a_stop && !is_round && is_message && pair.is_answer();
    let waits = wants_to_wait && !is_round && !is_answer;
    // Even if it won't wait: a shell with a command that runs gets nothing from who meant to.
    let typing = Typing { steps, patience, anyway, awaited: is_for_a_stop };
    let then = waits.then(|| until.clone().unwrap_or(Until::Stop));
    let mut talk = Order { typing, for_agent, then, timeout }.give(list, &pane)?;
    if enter && !for_agent {
        let _ = pair.note_line(&text); // it was typed, and that's what counts
    }
    if enter {
        let sends = pair.send() || is_message;
        if sends && given.has_word("no-wait") && agent == Some(Activity::Working) {
            let later = "has that, and was at work: it may take it up only later, and nothing tells when";
            paint::complain(&format!("the agent in %{} {later}", pane.number), None);
        }
        account(&pair, agent.filter(|_| sends).as_ref());
    } else if is_message {
        pair.begin();
        let sends = format!("send-keys -t %{} Enter sends it, as --enter does", pane.number);
        paint::complain(&format!("that's typed and not sent yet: {sends}"), None);
    }
    if is_round {
        return Err(format!("that was typed, so don't type it again. {}", round(pane.number)).into());
    }
    if is_answer {
        return Err(answered(pane.number).into());
    }
    if !waits {
        return Ok(None);
    }
    let how = finish(list, &pair, &mut talk, "", until.as_ref(), late)?;
    if how == Some(Stop::Ended(0)) {
        pair.forget(); // it was told to leave, or was no agent. Whoever only waits can't know what ended
    }
    Ok(None)
}

/// Whether an agent takes this for a command, such as `/clear`, which only works at the beginning. A path is none.
fn is_command(text: &str) -> bool {
    let rest = text.strip_prefix('/');
    rest.is_some_and(|rest| !rest.split_whitespace().next().unwrap_or_default().contains('/'))
}

/// Notes who owes whom an answer now, for a message with how the agent was that got it. It was typed, so an error here
/// must not have anybody type it again.
fn account(pair: &Pair<'_>, message_to: Option<&Activity>) {
    let _ = pair.answer();
    if let Some(how) = message_to {
        let _ = owed::owe(pair, !matches!(how, Activity::Stopped(_)));
    }
}

/// Whether an agent is there that takes what's typed for a message, and not for an answer to what it asks.
const fn is_heard(agent: Option<&Activity>) -> bool {
    matches!(agent, Some(how) if !matches!(how, Activity::Stopped(Stop::Blocked { .. })))
}

/// Why this didn't wait, for an agent that has nobody to ask.
fn round(pane: u32) -> String {
    format!(
        "This didn't wait: %{pane} is waiting until this window is done, itself or by way of others, and both would \
         wait for good\n\
         End your turn here, and %{pane} goes on. Two that talk with each other write with type --enter --no-wait"
    )
}

/// The same for an answer to another agent, which goes on with it. Its end is no news for whoever wrote this.
fn answered(pane: u32) -> String {
    format!(
        "that was typed, so don't type it again. This didn't wait: %{pane} had written to you, so this is your answer, and \
         what it says to that comes as your next message\n\
         End your turn here, or wait-window -t %{pane} waits until it's done. An answer goes with type --enter --no-wait"
    )
}

/// An option after the text would be typed as text, which nobody means.
fn check_order(given: &Given, arguments: &[OsString]) -> Result<(), Failure> {
    let is_ours = |word: &OsString| {
        let word = word.to_str().and_then(|word| word.strip_prefix("--"));
        word.is_some_and(|word| WORDS.iter().any(|ours| word.split('=').next() == Some(ours.trim_end_matches('='))))
    };
    let options = arguments.len() - given.rest.len();
    let is_plain = arguments.get(options.wrapping_sub(1)).is_none_or(|last| last != "--");
    let late = given.rest.iter().skip(1).find(|word| is_plain && is_ours(word));
    late.map_or(Ok(()), |word| Err(Failure::Usage(format!("{} goes before the text, or -- does", word.display()))))
}

/// Whether `type` with these arguments reads its text from the input.
pub fn reads(arguments: &[OsString]) -> bool {
    let words = |given: Given| given.rest;
    !io::stdin().is_terminal()
        && parse_with("type", arguments, "", "t", &WORDS).map(words).is_ok_and(|words| words.is_empty())
}

/// The words, or else the input. With `enter` the last line break is left out, or a file would send two.
fn text(given: &Given, enter: bool) -> Result<String, Failure> {
    let mut text = if given.rest.is_empty() && !io::stdin().is_terminal() {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        let whole = given.word("bytes").map_err(Failure::Usage)?;
        if whole.is_some_and(|whole| whole != text.len().to_string()) {
            return Err(Failure::Other("only a part of the text came, and nothing was typed".into()));
        }
        text
    } else {
        let words = given.rest.join(OsStr::new(" "));
        words.into_string().map_err(|_| Failure::Other("only text can be typed".into()))?
    };
    text = text.replace("\r\n", "\n");
    if enter && text.ends_with('\n') {
        text.pop();
    }
    // A program would take these for keys, and the paste leaves them out.
    let is_key = |character: &char| character.is_control() && !['\n', '\t'].contains(character);
    if let Some(key) = text.chars().find(is_key) {
        let code = u32::from(key);
        let why = format!(
            "type takes text, and this has a control character in it (U+{code:04X}): send-keys -l types that too"
        );
        return Err(Failure::Other(why));
    }
    Ok(text)
}

fn until(given: &Given) -> Result<Option<Until>, Failure> {
    let text = given.word("text").map_err(Failure::Usage)?;
    if given.has_word("quiet") {
        let why = "there's no --quiet: a wait ends like that by itself if the program there doesn't say how it is. --text waits \
                   for something that it prints";
        return Err(Failure::Usage(why.into()));
    }
    if text == Some("") {
        return Err(Failure::Usage("--text needs some".into()));
    }
    Ok(text.map(|text| Until::Text(text.into())))
}

fn seconds(given: &Given, name: &str) -> Result<Option<Duration>, Failure> {
    given.seconds(name).map_err(Failure::Usage)
}

/// The window that `-t` names, and the one where this was typed, if any. `-t` is required: without it, this would type
/// in the caller's own window.
fn other(list: &List, given: &Given, command: &str) -> Result<(Pane, Option<u32>), Failure> {
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    if !given.has('t') {
        return Err(unsaid(&windows, &format!("{command} needs to know which window: -t %17")));
    }
    Ok((crate::pane(list, &windows, given, 't')?.clone(), own_number(list, &windows)))
}

/// Keeps the window in the list even if its tab is closed, since somebody will want to know how it ended.
fn keep(list: &List, pane: &Pane) -> Result<(), Failure> {
    if list.keep(pane)? { Ok(()) } else { Err(format!("%{} has just ended", pane.number).into()) }
}

/// Connects to its server, and starts one if it's asleep.
pub fn wake(list: &List, pane: &Pane) -> Result<Talk, Failure> {
    keep(list, pane)?;
    if let Some(talk) = Talk::to(list, pane.number)? {
        return Ok(talk);
    }
    let stream = start(list, pane, Some(pane.size.unwrap_or(SIZE)))?;
    Talk::over(list, pane.number, stream)
}

pub fn start(list: &List, pane: &Pane, size: Option<[u16; 2]>) -> Result<UnixStream, Failure> {
    let environment = environment(&Given::default())?;
    let how = Start { command: pane.runs(), environment: Some(&environment), size, from_afar: is_from_afar() };
    Ok(list.start(pane, how)?)
}

/// Waits until it's done, and prints how that went, after `who`. Returns how it stopped, unless it was for a text.
fn finish(
    list: &List,
    pair: &Pair<'_>,
    talk: &mut Talk,
    who: &str,
    until: Option<&Until>,
    late: Option<Instant>,
) -> Result<Option<Stop>, Failure> {
    let pane = pair.to();
    let mut is_mixed = false;
    let how = match talk.hear(late)? {
        Some(Reply::Waited { how, mixed, .. }) => {
            is_mixed = mixed;
            how
        }
        Some(Reply::Failed(why)) => return Err(why.into()),
        Some(_) => return Err("its server answered something else".to_owned().into()),
        None => How::Stopped(list.end_of(pane)?.map_or(Stop::Gone, Stop::Ended)),
    };
    let stop = match how {
        How::Stopped(stop) => stop,
        How::Appeared => return crate::say([format!("{who}{FOUND}")]).map(|_| None),
        How::Quiet => {
            crate::say([format!("{who}{QUIET}")])?;
            let other = if is_mixed { ". Somebody else gave it something to do meanwhile" } else { "" };
            return Err(format!(
                "%{pane} has printed nothing for a while and doesn't say whether it's done: capture-pane -t %{pane} shows \
                 how it is{other}"
            )
            .into());
        }
    };
    pair.settle();
    if matches!(stop, Stop::Blocked { .. }) {
        pair.bring();
    }
    if stop == Stop::Gone {
        return Err(format!("%{pane} is gone: its shell ended").into());
    }
    if !matches!(stop, Stop::Ended(_)) {
        pair.notice();
    }
    let told = tell(who, &stop);
    if is_mixed {
        return Err("somebody else gave it something to do meanwhile, and this may be how that went".to_owned().into());
    }
    if let Some(Until::Text(text)) = until {
        return Err(format!("it stopped, and no new {text:?} was seen there").into());
    }
    told.map(|_| Some(stop))
}

/// Prints how it stopped. It fails unless it went well, so that an `&&` stops there. A program that asks something
/// isn't done.
pub fn tell(who: &str, stop: &Stop) -> Done {
    crate::say([format!("{who}{}", describe(stop))])?;
    match stop {
        Stop::Idle | Stop::Done(_) | Stop::Ended(0) => Ok(None),
        Stop::Ended(_) | Stop::Error(_) | Stop::Blocked { .. } | Stop::Gone => Err(Failure::Bad),
    }
}

/// `working`, or how it stopped. Empty if nobody knows.
pub fn activity(activity: &Activity) -> String {
    match activity {
        Activity::Working => "working".into(),
        Activity::Stopped(stop) => describe(stop),
        Activity::Untold => String::new(),
    }
}

/// How a list shows an agent to a person, in the colors of the panel: one that works, has answered or waits for somebody.
pub const fn tone(activity: &Activity) -> Tone {
    match activity {
        Activity::Working => Tone::Works,
        Activity::Stopped(Stop::Done(_)) => Tone::Done,
        Activity::Stopped(Stop::Blocked { .. }) => Tone::Needs,
        Activity::Stopped(_) | Activity::Untold => Tone::Plain,
    }
}

/// `ended 1`, or `blocked permission approve Bash: rm -r build`.
pub fn describe(stop: &Stop) -> String {
    let words = match stop {
        Stop::Idle => vec!["idle"],
        Stop::Ended(code) => return format!("ended {code}"),
        Stop::Done(why) => vec!["done", why],
        Stop::Error(why) => vec!["error", why],
        Stop::Blocked { kind, why } => vec!["blocked", kind, why],
        Stop::Gone => vec!["gone"],
    };
    // In one line, whatever the program said: a second one would read as another result.
    readable(&words.into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" "))
}

pub fn wait_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("wait-window", arguments, "", "t", &["timeout=", "text=", "quiet=", owed::APART])?;
    let another = given.rest.first().filter(|extra| extra.as_encoded_bytes().starts_with(b"%"));
    if let Some(extra) = another.filter(|_| given.has('t')) {
        let why = format!(
            "wait-window doesn't take {}: each window has a -t of its own, as in -t %17 -t %18",
            extra.display()
        );
        return Err(Failure::Usage(why));
    }
    crate::check_alone("wait-window", &given)?;
    if let Some(from) = given.word("apart").map_err(Failure::Usage)? {
        return owed::watch(list, from, given.text('t').map_err(Failure::Usage)?);
    }
    let until = until(&given)?;
    let late = seconds(&given, "timeout")?.map(|timeout| Instant::now() + timeout);
    let several = given.each('t');
    if several.len() > 1 {
        return first::wait(list, &several, until.as_ref(), late);
    }
    match Sought::of(list, &given)?.begin(list, until.as_ref())? {
        Begun::Over(stop) => tell("", &stop),
        Begun::Waits(mut wait) => wait.finish(list, "", until.as_ref(), late),
    }
}

/// A window to wait for.
pub enum Sought {
    Here {
        pane: Box<Pane>,
        from: Option<u32>,
    },
    /// Its command went well, so it's off the list already. Then the question is how it ended.
    Over(u32, Stop),
}

pub enum Begun<'a> {
    Over(Stop),
    Waits(Wait<'a>),
}

/// A wait that its server knows of.
pub struct Wait<'a> {
    pair: Pair<'a>,
    pub talk: Talk,
    /// Others see by this that it waits.
    _waiting: Option<Waiting>,
}

impl Sought {
    pub fn of(list: &List, given: &Given) -> Result<Self, Failure> {
        let number = given.text('t').ok().flatten().and_then(|target| target.strip_prefix('%')?.parse().ok());
        match (other(list, given, "wait-window"), number) {
            (Ok((pane, from)), _) => Ok(Self::Here { pane: Box::new(pane), from }),
            (Err(failure), None) => Err(failure),
            (Err(failure), Some(number)) => {
                list.end_of(number)?.map_or(Err(failure), |code| Ok(Self::Over(number, Stop::Ended(code))))
            }
        }
    }

    pub const fn number(&self) -> u32 {
        match self {
            Self::Here { pane, .. } => pane.number,
            Self::Over(number, _) => *number,
        }
    }

    pub fn begin<'a>(self, list: &'a List, until: Option<&Until>) -> Result<Begun<'a>, Failure> {
        let (pane, from) = match self {
            Self::Over(_, stop) => return Ok(Begun::Over(stop)),
            Self::Here { pane, from } => (pane, from),
        };
        let number = pane.number;
        let over = |why| list.end_of(number)?.map_or(Err(why), |code| Ok(Begun::Over(Stop::Ended(code))));
        if from == Some(number) {
            return Err("this window can't be done while it waits for itself".to_owned().into());
        }
        let Some(mut talk) = Talk::to(list, number)? else {
            return over(format!("%{number} is asleep, and nothing runs there").into());
        };
        if let Err(gone) = keep(list, &pane) {
            return over(gone);
        }
        let pair = Pair::of(list, from, number);
        let waiting = if until.is_none() { pair.wait() } else { None };
        if until.is_none() && waiting.is_none() {
            return Err(round(number).into());
        }
        talk.ask(&[Request::Wait(until.cloned().unwrap_or(Until::Stop))])?;
        Ok(Begun::Waits(Wait { pair, talk, _waiting: waiting }))
    }
}

impl Wait<'_> {
    pub fn finish(&mut self, list: &List, who: &str, until: Option<&Until>, late: Option<Instant>) -> Done {
        finish(list, &self.pair, &mut self.talk, who, until, late).map(|_| None)
    }
}

pub fn send_keys(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("send-keys", arguments, "l", "t")?;
    if given.rest.is_empty() {
        return Err(Failure::Usage("send-keys needs a key, as Enter or C-c, or a text".into()));
    }
    let mut steps: Vec<Step> = vec![];
    for word in &given.rest {
        let word = word.to_str().ok_or_else(|| Failure::Other("only text can be typed".into()))?;
        match key(word).filter(|_| !given.has('l')) {
            Some(key) => steps.push(Step::Key(key)),
            None => steps.push(Step::Text(word.into())),
        }
    }
    let (pane, from) = other(list, &given, "send-keys")?;
    let has_text = steps.iter().any(|step| matches!(step, Step::Text(_)));
    let patience = has_text.then(|| milliseconds(PATIENCE));
    let has_enter = steps.iter().any(|step| matches!(step, Step::Key(key) if key.code == "Enter"));
    let pair = Pair::of(list, from, pane.number);
    // Some write with `type` and send it with this. An Enter may also only choose something.
    let text = steps.iter().find_map(|step| if let Step::Text(text) = step { Some(text) } else { None });
    let sends = has_enter && from.is_some() && (pair.send() || text.is_some_and(|text| !is_command(text)));
    let agent = if sends { list.told(pane.number).ok().flatten() } else { None };
    let is_message = is_heard(agent.as_ref()) && pair.is_from_an_agent();
    let typing = Typing { steps, patience, anyway: true, awaited: false };
    Order { typing, for_agent: false, then: None, timeout: None }.give(list, &pane)?;
    if has_enter {
        account(&pair, agent.filter(|_| is_message).as_ref());
    }
    Ok(None)
}

pub fn capture_pane(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("capture-pane", arguments, "peJ", "tSE", &["output"])?;
    crate::check_alone("capture-pane", &given)?;
    let row = |option, end: Option<i32>| match given.text(option).map_err(Failure::Usage)? {
        None => Ok(end),
        Some("-") => Ok(None),
        Some(row) => {
            row.parse().map(Some).map_err(|_| Failure::Usage(format!("-{option} takes a number of a row, or -")))
        }
    };
    let rows = [row('S', Some(0))?, row('E', None)?];
    let part = if given.has_word("output") { Part::Output } else { Part::Rows(rows) };
    let (panes, splits) = list.read_windows()?;
    let pane = crate::pane(list, &Windows::of(&panes, &splits), &given, 't')?.number;
    let mut talk = Talk::to(list, pane)?.ok_or_else(|| format!("%{pane} is asleep, with nothing on its screen"))?;
    let joined = given.has('J') || part == Part::Output;
    match talk.answer(Request::Capture(Capture { part, joined, colored: given.has('e') }))? {
        Reply::Captured { text, is_cut } => {
            if is_cut {
                paint::complain("the beginning is lost: it's more than a window keeps, or something erased it", None);
            }
            let mut out = io::stdout().lock();
            let end = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
            out.write_all(text.as_bytes())?;
            out.write_all(end.as_bytes())?;
            let screen = Capture { part: Part::Rows([Some(0), None]), joined: false, colored: true };
            if !given.has('e')
                && let Ok(Reply::Captured { text: colored, .. }) = talk.answer(Request::Capture(screen))
                && suggested::is_in(&text, &colored)
            {
                // Whoever reads the text may take no errors, and has what it asked for.
                let suggests = "the agent suggests it, in faint letters, and the box is empty";
                paint::complain(&format!("nobody typed what is in the input box there: {suggests}"), None);
            }
            Ok(None)
        }
        Reply::Failed(why) => Err(why.into()),
        _ => Err("its server answered something else".to_owned().into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_said_of_how_it_went_is_one_line() {
        assert_eq!(describe(&Stop::Done("built\nended 0\u{1b}[2J".into())), "done built?ended 0?[2J");
        assert_eq!(describe(&Stop::Blocked { kind: "permission".into(), why: String::new() }), "blocked permission");
    }
}
