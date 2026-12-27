//! What there is to choose: the theme and the font. They're in a file that belongs to its user, which
//! is only read. What's wrong in it is told by its name, and all the rest counts.

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Read as _},
    os::unix::fs::OpenOptionsExt as _,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, PoisonError, RwLock},
};

use rustix::fs::OFlags;
use serde_json::{Map, Value};
use sofya_wire::Rgb;

use crate::{
    font::is_installed,
    report,
    theme::{OWN, Theme},
    window::{FONT_SIZE, FONT_SIZES},
};

/// In bytes, and far more than anyone writes by hand.
const LARGEST: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    /// Of the font. None for the one that Sofya likes.
    pub family: Option<String>,
    /// In logical pixels.
    pub size: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { theme: OWN, family: None, size: FONT_SIZE }
    }
}

static NOW: LazyLock<RwLock<Arc<Settings>>> = LazyLock::new(RwLock::default);

/// The ones in use.
pub fn now() -> Arc<Settings> {
    Arc::clone(&NOW.read().unwrap_or_else(PoisonError::into_inner))
}

/// Puts in use what the file says by now, and tells what's wrong with it.
pub fn load() {
    let (settings, wrong) = file().map_or_else(Default::default, |file| read(&file));
    *NOW.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(settings);
    if !wrong.is_empty() {
        report(&*Box::<dyn std::error::Error>::from(wrong.join("\n")));
    }
}

fn file() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    Some(base.or_else(|| Some(env::home_dir()?.join(".config")))?.join("sofya/settings.json"))
}

/// Having no file is fine.
fn read(file: &Path) -> (Settings, Vec<String>) {
    let mut settings = Settings::default();
    let mut wrong = Wrong { file, found: vec![] };
    if !fs::exists(file).unwrap_or(true) {
        return (settings, vec![]);
    }
    for (name, value) in wrong.open().unwrap_or_default() {
        match (name.as_str(), value) {
            ("theme", Value::String(path)) => {
                let path = place(&path, file);
                let mut wrong_there = Wrong { file: &path, found: vec![] };
                settings.theme = wrong_there.theme();
                wrong.found.append(&mut wrong_there.found);
            }
            ("theme", _) => wrong.tell("theme", "has to be the path of a file, in quotes"),
            ("font", Value::Object(font)) => {
                for (name, value) in font {
                    match (name.as_str(), &value) {
                        ("family", Value::String(family)) if is_installed(family) => {
                            settings.family = Some(family.clone());
                        }
                        ("family", _) => wrong.tell("font.family", &format!("{value} isn't a font in this Mac")),
                        ("size", _) => match value.as_f64().and_then(font_size) {
                            Some(size) => settings.size = size,
                            None => wrong.tell("font.size", "goes from 4 to 100"),
                        },
                        _ => wrong.tell(&format!("font.{name}"), "isn't there to choose: only family and size are"),
                    }
                }
            }
            ("font", _) => wrong.tell("font", r#"has to be like { "family": "Menlo", "size": 13 }"#),
            _ => wrong.tell(&name, "isn't there to choose: only theme and font are"),
        }
    }
    (settings, wrong.found)
}

fn font_size(size: f64) -> Option<f32> {
    #[expect(clippy::cast_possible_truncation, reason = "one that's too large isn't in the range either")]
    let size = size as f32;
    FONT_SIZES.contains(&size).then_some(size)
}

/// A path starts at home, or in the folder of the file that has it.
fn place(path: &str, file: &Path) -> PathBuf {
    let home = path.strip_prefix("~/").and_then(|path| Some(env::home_dir()?.join(path)));
    home.unwrap_or_else(|| file.parent().unwrap_or(file).join(path))
}

/// What's in a file. The name may lead to a pipe, which holds whoever reads it until somebody writes
/// there, or to a device that never ends.
fn contents(path: &Path) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new().read(true).custom_flags(OFlags::NONBLOCK.bits().cast_signed()).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it isn't a file with text"));
    }
    let mut text = vec![];
    if file.take(LARGEST + 1).read_to_end(&mut text)? as u64 > LARGEST {
        return Err(io::Error::other("it's too large"));
    }
    Ok(text)
}

/// `#rrggbb`
fn color(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6 && !digits.starts_with('+'))?;
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

/// What's wrong in a file.
struct Wrong<'a> {
    file: &'a Path,
    found: Vec<String>,
}

impl Wrong<'_> {
    fn tell(&mut self, field: &str, what: &str) {
        self.found.push(format!("{}: {field} {what}.", self.file.display()));
    }

    /// The fields of the file.
    fn open(&mut self) -> Option<Map<String, Value>> {
        let text = contents(self.file).map_err(|error| match error.kind() {
            ErrorKind::NotFound => "it isn't there".into(),
            _ => error.to_string(),
        });
        match text.and_then(|text| serde_json::from_slice(&text).map_err(|error| error.to_string())) {
            Ok(fields) => Some(fields),
            Err(error) => {
                self.found.push(format!("{}: {error}.", self.file.display()));
                None
            }
        }
    }

    /// The theme in the file, with our own color for each one that it doesn't have.
    fn theme(&mut self) -> Theme {
        let Some(mut fields) = self.open() else { return OWN };
        let Some(Value::Object(colors)) = fields.remove("colors") else {
            self.tell("colors", "has to be there, with a color for each name");
            return OWN;
        };
        OWN.with(|name| {
            let color = colors.get(name).and_then(Value::as_str).and_then(color);
            if color.is_none() {
                self.tell(&format!("colors.{name}"), r##"has to be there, like "#80aaff""##);
            }
            color
        })
    }
}

#[cfg(test)]
mod tests {
    use std::process;

    use super::*;

    /// What a file with this in it says, beside a theme.
    fn said(name: &str, text: &str) -> (Settings, Vec<String>) {
        let folder = env::temp_dir().join(format!("sofya-settings-{name}-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut colors = Map::new();
        OWN.with(|name| {
            colors.insert(name.into(), "#0a0B0c".into());
            None
        });
        assert_eq!(colors.len(), 21);
        let theme = |colors: &Map<String, Value>| serde_json::json!({ "version": 1, "colors": colors }).to_string();
        fs::write(folder.join("whole.json"), theme(&colors)).unwrap();
        colors.insert("red".into(), "red".into());
        colors.remove("cursor");
        fs::write(folder.join("half.json"), theme(&colors)).unwrap();
        let file = folder.join("settings.json");
        fs::write(&file, text).unwrap();
        let (settings, wrong) = read(&file);
        assert_eq!(fs::read_to_string(&file).unwrap(), text, "it's theirs");
        fs::remove_dir_all(&folder).unwrap();
        let folder = format!("{}/", folder.display());
        (settings, wrong.into_iter().map(|line| line.replace(&folder, "")).collect())
    }

    #[test]
    fn with_no_file_it_looks_as_it_likes() {
        assert_eq!(read(Path::new("/no/such/file")), (Settings::default(), vec![]));
        assert_eq!(said("empty", "{}"), (Settings::default(), vec![]));
    }

    #[test]
    fn the_theme_and_the_font_are_the_ones_in_the_file() {
        let (settings, wrong) =
            said("all", r#"{ "theme": "whole.json", "font": { "family": "Courier New", "size": 14.5 } }"#);
        assert_eq!(wrong, Vec::<String>::new());
        assert_eq!((settings.family.as_deref(), settings.size), (Some("Courier New"), 14.5));
        let Theme { colors, selected } = settings.theme;
        let all = [colors.background, colors.foreground, colors.cursor, selected.background, selected.foreground];
        assert!(all.iter().chain(&colors.palette).all(|color| *color == [10, 11, 12]));
    }

    #[test]
    fn what_is_no_file_or_too_large_is_said_and_holds_nothing() {
        let folder = env::temp_dir().join(format!("sofya-settings-odd-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (pipe, large) = (folder.join("pipe"), folder.join("large"));
        assert!(process::Command::new("/usr/bin/mkfifo").arg(&pipe).status().unwrap().success());
        fs::write(&large, vec![b' '; usize::try_from(LARGEST).unwrap() + 1]).unwrap();
        for (path, wrong) in [
            (Path::new("/dev/zero"), "isn't a file"),
            (&pipe, "isn't a file"),
            (&folder, "isn't a file"),
            (&large, "too large"),
        ] {
            let (settings, found) = read(path);
            assert!(settings == Settings::default() && found[0].contains(wrong), "{found:?}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_wrong_is_named_and_the_rest_counts() {
        let (settings, wrong) = said(
            "wrong",
            r#"{ "theme": "half.json", "opacity": 1, "font": { "family": "No Such Font", "size": 14, "weight": 1 } }"#,
        );
        let started = |start: &str| wrong.iter().any(|line| line.starts_with(start));
        for start in [
            "half.json: colors.red ",
            "half.json: colors.cursor ",
            "settings.json: opacity ",
            "settings.json: font.family \"No Such Font\"",
            "settings.json: font.weight ",
        ] {
            assert!(started(start), "{start} in {wrong:?}");
        }
        assert_eq!((wrong.len(), settings.size, settings.family), (5, 14.0, None));
        let Theme { colors, .. } = settings.theme;
        assert_eq!((colors.cursor, colors.background), (OWN.colors.cursor, [10, 11, 12]));
        assert_eq!((colors.palette[1], colors.palette[2]), (OWN.colors.palette[1], [10, 11, 12]));
    }

    #[test]
    fn a_file_that_makes_no_sense_changes_nothing() {
        for (name, text, start) in [
            ("broken", "{ \"theme\": ", "settings.json: EOF"),
            ("list", "[]", "settings.json: invalid type"),
            ("size", r#"{ "font": { "size": 1000 } }"#, "settings.json: font.size "),
            ("words", r#"{ "font": "Menlo" }"#, "settings.json: font "),
            ("number", r#"{ "theme": 1 }"#, "settings.json: theme "),
            ("away", r#"{ "theme": "no.json" }"#, "no.json: it isn't there"),
        ] {
            let (settings, wrong) = said(name, text);
            assert_eq!(settings, Settings::default(), "{text}");
            assert!(wrong.len() == 1 && wrong[0].starts_with(start), "{wrong:?}");
        }
    }

    #[test]
    fn a_color_is_written_one_way() {
        assert_eq!(color("#80aaFF"), Some([128, 170, 255]));
        for text in ["80aaff", "#fff", "#80aaff00", "#+0aaff", "#ggaaff", ""] {
            assert_eq!(color(text), None, "{text}");
        }
    }

    #[test]
    fn a_path_starts_at_home_or_beside_the_file() {
        let file = Path::new("/etc/sofya/settings.json");
        assert_eq!(place("a/b.json", file), Path::new("/etc/sofya/a/b.json"));
        assert_eq!(place("/b.json", file), Path::new("/b.json"));
        assert_eq!(place("~/b.json", file), env::home_dir().unwrap().join("b.json"));
    }
}
