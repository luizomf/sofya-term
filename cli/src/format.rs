//! The formats of tmux: `#{pane_id} #{pane_current_path}`, or `#S:#I`.

use std::{io, path::PathBuf};

use sofya_panes::{List, Pane, Window as Tiles, Windows, readable};
use sofya_wire::{Details, Status};

use crate::{SIZE, answered, drive::activity, is_awake};

struct Window<'a> {
    list: &'a List,
    windows: &'a Windows<'a>,
    /// The window of the pane, with all its others.
    whole: Option<&'a Tiles<'a>>,
    pane: &'a Pane,
    /// Any shell of the window, and this one.
    is_awake: bool,
    is_own_awake: bool,
    status: Option<Status>,
    details: Option<Details>,
}

/// What each name stands for. Yes and no are 1 and 0, as in tmux.
type Value = fn(&Window<'_>) -> String;

const VALUES: [(&str, Value); 23] = [
    ("session_name", |window| window.pane.session.clone()),
    ("session_windows", |window| window.windows.session(&window.pane.session).count().to_string()),
    ("session_attached", |window| {
        let mut others = window.windows.session(&window.pane.session).flat_map(Tiles::panes);
        flag(others.any(|pane| window.is_shown(pane)))
    }),
    // That of the shell, and not one for all those of a window: whoever asked for their own would type in another.
    ("window_id", |window| format!("%{}", window.pane.number)),
    ("window_index", |window| window.whole.map_or(1, |whole| window.windows.index(whole)).to_string()),
    ("window_name", |window| {
        let first = window.whole.map_or(window.pane, Tiles::first);
        let other = (first.number != window.pane.number).then(|| window.list.status(first.number).ok().flatten());
        let status = other.as_ref().unwrap_or(&window.status).as_ref();
        let runs = || status.and_then(|status| status.programs.first().cloned());
        if first.name.is_empty() { runs().unwrap_or_else(|| first.wakes_with()) } else { first.name.clone() }
    }),
    ("window_active", |window| flag(window.others().any(|pane| window.is_shown(pane)))),
    ("window_activity", |window| {
        let printed = window.others().filter_map(|pane| window.list.printed(pane.number).ok().flatten()).max();
        printed.map_or_default(|printed| (printed / 1000).to_string())
    }),
    ("window_asleep", |window| flag(!window.is_awake)),
    ("pane_id", |window| format!("%{}", window.pane.number)),
    ("window_panes", |window| window.others().count().to_string()),
    ("pane_index", |window| window.whole.map_or(1, |whole| whole.index(window.pane)).to_string()),
    ("pane_active", |window| flag(window.whole.is_none_or(|whole| whole.current().number == window.pane.number))),
    ("pane_activity", |window| {
        let printed = window.list.printed(window.pane.number).ok().flatten();
        printed.map_or_default(|printed| (printed / 1000).to_string())
    }),
    ("pane_asleep", |window| flag(!window.is_own_awake)),
    ("pane_pid", |window| window.of_status(|status| status.shell.map(|shell| shell.to_string()))),
    ("pane_tty", |window| {
        window.of_status(|status| Some(sofya_kernel::terminal(status.shell?)?.display().to_string()))
    }),
    ("pane_current_command", |window| window.of_status(|status| status.programs.first().cloned())),
    ("pane_current_path", |window| {
        let now = window.status.as_ref().and_then(|status| status.folder.as_ref()).map(PathBuf::from);
        now.or_else(|| window.pane.folder.clone()).map_or_default(|folder| folder.display().to_string())
    }),
    ("pane_title", |window| window.of_status(|status| Some(status.title.clone()))),
    ("pane_status", |window| window.of_details(|details| activity(&details.activity))),
    // What its server notes, up to a second after it changes. One that never ran would begin with the usual size.
    ("pane_width", |window| window.pane.size.unwrap_or(SIZE)[0].to_string()),
    ("pane_height", |window| window.pane.size.unwrap_or(SIZE)[1].to_string()),
];

/// The one-letter names that tmux has for some of them.
const LETTERS: [(char, &str); 6] = [
    ('S', "session_name"),
    ('I', "window_index"),
    ('W', "window_name"),
    ('T', "pane_title"),
    ('D', "pane_id"),
    ('P', "pane_index"),
];

#[cfg(test)]
pub fn names() -> impl Iterator<Item = &'static str> {
    VALUES.iter().map(|(name, _)| *name)
}

fn flag(is: bool) -> String {
    u8::from(is).to_string()
}

impl Window<'_> {
    /// All the panes of its window, with this one.
    fn others(&self) -> impl Iterator<Item = &Pane> {
        let alone = self.whole.is_none().then_some(self.pane);
        self.whole.into_iter().flat_map(Tiles::panes).chain(alone)
    }

    fn is_shown(&self, pane: &Pane) -> bool {
        matches!(self.list.status(pane.number), Ok(Some(status)) if status.shown)
    }

    fn of_status(&self, value: impl FnOnce(&Status) -> Option<String>) -> String {
        self.status.as_ref().and_then(value).unwrap_or_default()
    }

    fn of_details(&self, value: impl FnOnce(&Details) -> String) -> String {
        self.details.as_ref().map_or_default(value)
    }
}

enum Piece<'a> {
    Plain(&'a str),
    Value(Value),
}

pub struct Format<'a>(Vec<Piece<'a>>);

impl<'a> Format<'a> {
    pub fn parse(format: &'a str) -> Result<Self, String> {
        let mut pieces = vec![];
        let mut rest = format;
        while let Some((before, after)) = rest.split_once('#') {
            pieces.push(Piece::Plain(before));
            let letter = after.chars().next();
            if letter == Some('#') {
                pieces.push(Piece::Plain("#"));
                rest = after.get(1..).unwrap_or_default();
            } else if let Some((name, more)) = after.strip_prefix('{').and_then(|name| name.split_once('}')) {
                pieces.push(Piece::Value(value(name)?));
                rest = more;
            } else if let Some((_, name)) = LETTERS.iter().find(|(one, _)| Some(*one) == letter) {
                pieces.push(Piece::Value(value(name)?));
                rest = after.get(1..).unwrap_or_default();
            } else {
                return Err(format!("a format doesn't take #{}: ## is a #", letter.map_or_default(String::from)));
            }
        }
        pieces.push(Piece::Plain(rest));
        Ok(Self(pieces))
    }

    /// Always in one line, whatever a folder or a title has in it.
    ///
    /// # Errors
    /// When nobody can tell how the window is.
    pub fn say(&self, list: &List, windows: &Windows<'_>, pane: &Pane) -> io::Result<String> {
        let whole = windows.of_pane(pane.number);
        let is_own_awake = list.process(pane.number)?.is_some();
        let is_awake = is_own_awake || whole.map_or(Ok(false), |whole| is_awake(list, whole))?;
        let status = answered(list.status(pane.number))?;
        let details = if status.is_some() { answered(list.details(pane.number))? } else { None };
        let window = Window { list, windows, whole, pane, is_awake, is_own_awake, status, details };
        let pieces = self.0.iter().map(|piece| match piece {
            Piece::Plain(text) => (*text).to_owned(),
            Piece::Value(value) => readable(&value(&window)),
        });
        Ok(pieces.collect())
    }
}

fn value(name: &str) -> Result<Value, String> {
    let found = VALUES.iter().find(|(one, _)| *one == name).map(|(_, value)| *value);
    found.ok_or_else(|| {
        let names: Vec<_> = VALUES.iter().map(|(name, _)| *name).collect();
        format!("there's no #{{{name}}} here, only {}", names.join(" "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_is_said_or_refused_whole() {
        let state = std::env::temp_dir().join(format!("sofya-format-{}", std::process::id()));
        let list = List::at(&state).unwrap();
        let pane = |number, name: &str| Pane {
            number,
            session: "notes".into(),
            name: name.into(),
            folder: Some("/usr".into()),
            ..Pane::default()
        };
        let panes = [pane(3, "one"), pane(9, "two\nlines")];
        let windows = Windows::of(&panes, &sofya_panes::Splits::default());
        let say = |format: &str| Format::parse(format).map(|format| format.say(&list, &windows, &panes[1]).unwrap());
        assert_eq!(say("#{pane_id}").unwrap(), "%9");
        assert_eq!(say("#S:#I #D ##é").unwrap(), "notes:2 %9 #é");
        assert_eq!(
            say("#{window_asleep}#{session_attached}[#{pane_status}#{window_activity}]#{pane_current_path}").unwrap(),
            "10[]/usr"
        );
        assert_eq!(say("#{pane_width}x#{pane_height}").unwrap(), "80x24", "as it would begin");
        assert_eq!(say("#{window_name}\t.").unwrap().lines().count(), 1);
        for wrong in ["#{?window_active,a,b}", "#{pane_colour}", "#", "#{pane_id", "#[bold]", "#é"] {
            assert!(say(wrong).is_err(), "{wrong}");
        }
        std::fs::remove_dir_all(state).unwrap();
    }
}
