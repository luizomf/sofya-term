//! The commands that use a window without showing it: they type in it, wait for it and read it. A script or an agent
//! has another one work by these, and none of them guesses.

use std::{
    ffi::{OsStr, OsString},
    io::{self, IsTerminal as _, Read as _, Write as _},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane, Start, readable};
use sofya_wire::{Capture, How, Part, Reply, Request, Step, Stop, Typing, Until};

use crate::{
    Done, Failure, SIZE, environment, is_from_afar, keys::key, options::Given, own, parse, parse_with, talk::Talk,
    unsaid, window,
};

/// How long to wait while somebody has a line begun there.
const PATIENCE: Duration = Duration::from_secs(10);
/// What `type` has of its own. How many bytes its input has is for `--host` to say, which knows that all of it left.
const WORDS: [&str; 7] = ["enter", "no-wait", "anyway", "timeout=", "text=", "quiet=", "bytes="];

pub fn type_in(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("type", arguments, "", "t", &WORDS)?;
    let enter = given.has_word("enter");
    check_order(&given, arguments)?;
    let timeout = seconds(&given, "timeout")?;
    let until = until(&given)?;
    if !enter && (until.is_some() || given.has_word("no-wait")) {
        return Err(Failure::Usage("type only waits after an --enter".into()));
    }
    if until.is_some() && given.has_word("no-wait") {
        return Err(Failure::Usage("--no-wait is for not waiting".into()));
    }
    let text = text(&given, enter)?;
    let anyway = given.has_word("anyway");
    let waits = enter && !given.has_word("no-wait");
    let (pane, from) = other(list, &given, "type")?;
    if waits && from == Some(pane.number) {
        return Err("this window can't be done while it waits for itself: --no-wait only types".to_owned().into());
    }
    let mut steps = vec![];
    steps.extend((!text.is_empty()).then(|| Step::Paste(text.clone())));
    steps.extend(enter.then(|| key("Enter").map(Step::Key)).flatten());
    if steps.is_empty() {
        return Err(Failure::Usage("type needs something to type, in its words or in its input".into()));
    }
    let patience = (!anyway && !text.is_empty()).then(|| timeout.unwrap_or(PATIENCE));
    let typing = Typing { steps, patience: patience.map(milliseconds), anyway, awaited: waits && until.is_none() };
    let mut requests = vec![Request::Type(Box::new(typing))];
    requests.extend(waits.then(|| Request::Wait(until.clone().unwrap_or(Until::Stop))));
    let mut talk = wake(list, &pane)?;
    talk.ask(&requests)?;
    let late = timeout.map(|timeout| Instant::now() + timeout);
    // A little more, for a server that is about to say that somebody else was typing.
    typed(&mut talk, late.map(|late| late + Duration::from_millis(500)))?;
    if waits { finish(list, pane.number, &mut talk, until.as_ref(), late) } else { Ok(None) }
}

/// An option after the text would be typed, by whoever thought that it was one.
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

/// Whether `type` with these takes what comes in, for lack of words.
pub fn reads(arguments: &[OsString]) -> bool {
    let words = |given: Given| given.rest;
    !io::stdin().is_terminal()
        && parse_with("type", arguments, "", "t", &WORDS).map(words).is_ok_and(|words| words.is_empty())
}

/// The words, or else what comes in. A file ends in a line break that is no Enter.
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
        let why = "there's no --quiet, since silence may be a pause: --text waits for something that it prints";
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

fn milliseconds(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// The window that `-t` names, which has to: whoever forgets it would type where they are. And the one where this was
/// typed, if it was in one.
fn other(list: &List, given: &Given, command: &str) -> Result<(Pane, Option<u32>), Failure> {
    let panes = list.read_all()?;
    if !given.has('t') {
        return Err(unsaid(&panes, &format!("{command} needs to know which window: -t %17")));
    }
    let own = own(list, &panes).ok().map(|pane| pane.number);
    Ok((window(list, &panes, given, 't')?.clone(), own))
}

/// Has it stay in the list, for who will want to know how it went, even if whoever shows it closes the tab.
fn keep(list: &List, pane: &Pane) -> Result<(), Failure> {
    if list.keep(pane)? { Ok(()) } else { Err(format!("%{} has just ended", pane.number).into()) }
}

/// Its server, which starts if it's asleep, with a shell of few variables.
fn wake(list: &List, pane: &Pane) -> Result<Talk, Failure> {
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

fn typed(talk: &mut Talk, late: Option<Instant>) -> Result<(), Failure> {
    match talk.hear(late)? {
        Some(Reply::Typed(_)) => Ok(()),
        Some(Reply::Held) => Err(Failure::Held),
        Some(Reply::Failed(why)) => Err(why.into()),
        Some(_) => Err("its server answered something else".to_owned().into()),
        None => Err("it ended before that was typed".to_owned().into()),
    }
}

/// Hears how it went, and says it.
fn finish(list: &List, pane: u32, talk: &mut Talk, until: Option<&Until>, late: Option<Instant>) -> Done {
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
    let How::Stopped(stop) = how else {
        return crate::say(["found".into()]);
    };
    if stop == Stop::Gone {
        return Err(format!("%{pane} is gone: its shell ended").into());
    }
    crate::say([describe(&stop)])?;
    if is_mixed {
        return Err("somebody else gave it something to do meanwhile, and this may be how that went".to_owned().into());
    }
    if let Some(Until::Text(text)) = until {
        return Err(format!("it stopped, and there's no {text:?} in what it printed").into());
    }
    Ok(None)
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
    // In one line, whatever the program said: a second one would read as how something else went.
    readable(&words.into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" "))
}

pub fn wait_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("wait-window", arguments, "", "t", &["timeout=", "text=", "quiet="])?;
    crate::check_alone("wait-window", &given)?;
    let until = until(&given)?;
    let late = seconds(&given, "timeout")?.map(|timeout| Instant::now() + timeout);
    // One whose command did well is gone with it, and what's asked is how that went.
    let number = given.text('t').ok().flatten().and_then(|target| target.strip_prefix('%')?.parse().ok());
    let over = |number| Ok::<_, io::Error>(list.end_of(number)?.map(|code| describe(&Stop::Ended(code))));
    let (pane, from) = match other(list, &given, "wait-window") {
        Err(failure) => return number.map_or(Ok(None), over)?.map_or(Err(failure), |how| crate::say([how])),
        Ok(found) => found,
    };
    if from == Some(pane.number) {
        return Err("this window can't be done while it waits for itself".to_owned().into());
    }
    let Some(mut talk) = Talk::to(list, pane.number)? else {
        let asleep = || Err(format!("%{} is asleep, and nothing runs there", pane.number).into());
        return over(pane.number)?.map_or_else(asleep, |how| crate::say([how]));
    };
    if let Err(gone) = keep(list, &pane) {
        return over(pane.number)?.map_or(Err(gone), |how| crate::say([how]));
    }
    talk.ask(&[Request::Wait(until.clone().unwrap_or(Until::Stop))])?;
    finish(list, pane.number, &mut talk, until.as_ref(), late)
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
    let (pane, _) = other(list, &given, "send-keys")?;
    let has_text = steps.iter().any(|step| matches!(step, Step::Text(_)));
    let patience = has_text.then(|| milliseconds(PATIENCE));
    let typing = Typing { steps, patience, anyway: true, awaited: false };
    let mut talk = wake(list, &pane)?;
    talk.ask(&[Request::Type(Box::new(typing))])?;
    typed(&mut talk, None)?;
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
    let panes = list.read_all()?;
    let pane = window(list, &panes, &given, 't')?.number;
    let mut talk = Talk::to(list, pane)?.ok_or_else(|| format!("%{pane} is asleep, with nothing on its screen"))?;
    let joined = given.has('J') || part == Part::Output;
    match talk.answer(Request::Capture(Capture { part, joined, colored: given.has('e') }))? {
        Reply::Captured { text, is_cut } => {
            if is_cut {
                eprintln!("sofya: the beginning is lost: it's more than a window keeps, or something erased it");
            }
            let mut out = io::stdout().lock();
            let end = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
            out.write_all(text.as_bytes())?;
            out.write_all(end.as_bytes())?;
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
