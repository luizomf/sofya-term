//! The colors of the title bar, which is the desktop's: those of the terminal, so that both look like one. KDE takes them from a
//! file, as its other schemes; the others have no way to be told.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use sofya_panes::replace;
use sofya_wire::{Colors, Rgb};

use crate::theme::mix;

/// How much is left of the title in a window without the keyboard.
const FAINT: f32 = 0.55;

/// The file with these, in a folder of its own there. Its name tells of the colors: a desktop doesn't look at one again.
pub fn keep(state: &Path, colors: &Colors) -> io::Result<PathBuf> {
    let folder = state.join("bar");
    let name = |[r, g, b]: Rgb| format!("{r:02x}{g:02x}{b:02x}");
    let file = folder.join(format!("{}-{}.colors", name(colors.background), name(colors.foreground)));
    if !file.exists() {
        // Those of before are of no use.
        let _ = fs::remove_dir_all(&folder); // there may be none
        fs::create_dir_all(&folder)?;
        replace(&file, scheme(colors).as_bytes())?;
    }
    Ok(file)
}

/// Whether the text is darker than what is behind it.
pub fn is_light(&Colors { background, foreground, .. }: &Colors) -> bool {
    let [back, front] = [background, foreground].map(|color| color.map(u32::from).iter().sum::<u32>());
    back > front
}

fn scheme(&Colors { background, foreground, .. }: &Colors) -> String {
    let [back, front, faint] =
        [background, foreground, mix(background, foreground, FAINT)].map(|[r, g, b]| format!("{r},{g},{b}"));
    let group = |name: &str, text: &str| {
        format!("[{name}]\nBackgroundNormal={back}\nBackgroundAlternate={back}\nForegroundNormal={text}\n\n")
    };
    let groups = [("Colors:Header", &front), ("Colors:Header][Inactive", &faint), ("Colors:Window", &front)];
    let groups: String = groups.iter().map(|(name, text)| group(name, text)).collect();
    // What it was before the bars had a group.
    let old = format!("activeBackground={back}\nactiveForeground={front}\n");
    format!("{groups}[General]\nName=Sofya\n\n[WM]\n{old}inactiveBackground={back}\ninactiveForeground={faint}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{folder::Folder, theme::OWN};

    #[test]
    fn there_is_one_file_and_it_is_of_the_colors_of_now() {
        let folder = Folder::new();
        let first = keep(&folder, &OWN.colors).unwrap();
        assert_eq!(first, keep(&folder, &OWN.colors).unwrap());
        let light = Colors { background: [250, 251, 252], foreground: [0, 0, 0], ..OWN.colors };
        assert!(is_light(&light) && !is_light(&OWN.colors));
        let second = keep(&folder, &light).unwrap();
        assert!(!first.exists(), "it's of before");
        let written = fs::read_to_string(second).unwrap();
        assert!(written.starts_with("[Colors:Header]\nBackgroundNormal=250,251,252\n"), "{written}");
        assert!(written.contains("inactiveForeground=113,113,113\n"), "{written}");
    }
}
