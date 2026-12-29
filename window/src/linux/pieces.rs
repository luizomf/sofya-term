//! What is pasted, told apart: a file manager copies files as their addresses, a line each.
//!
//! How a path is typed is Ghostty 1.4.0's way in `Ghostty.Shell.swift`, as in `../../../insert/src/dropped.rs`.
//! Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors; MIT, in licenses/ghostty.txt.

use std::{fmt::Write as _, path::PathBuf};

use crate::open::file;

/// One of the things that are pasted together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    File(PathBuf),
    /// Any other text, or an address.
    Text(String),
}

/// Files only when there's nothing else: a text may have the address of one in it.
pub fn pieces(text: String) -> Vec<Piece> {
    let files: Option<Vec<_>> = text.lines().map(|line| file(line).map(|path| Piece::File(path.into()))).collect();
    files.filter(|files| !files.is_empty()).unwrap_or_else(|| vec![Piece::Text(text)])
}

/// Those of a `text/uri-list`, whose notes begin with a `#`.
pub fn listed(list: &str) -> Vec<Piece> {
    let lines = list.lines().map(str::trim_end).filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines.map(|line| file(line).map_or_else(|| Piece::Text(line.into()), |path| Piece::File(path.into()))).collect()
}

/// What to type for these: the paths of files as a shell wants them, and any other text as it is.
pub fn typed(pieces: &[Piece]) -> String {
    let texts = pieces.iter().map(|piece| match piece {
        Piece::File(path) => escaped(&path.to_string_lossy()),
        Piece::Text(text) => text.clone(),
    });
    texts.collect::<Vec<_>>().join(" ")
}

/// The path as someone would type it, a backslash before each character that means something to a shell. One with a line
/// break, which could run what is on the line, or with another control code, goes in `$'…'`, where they're letters.
fn escaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let has_codes = path.contains(char::is_control);
    if has_codes {
        out.push_str("$'");
    }
    for character in path.chars() {
        if character.is_control() {
            let mut bytes = [0; 4];
            for byte in character.encode_utf8(&mut bytes).bytes() {
                let _ = write!(out, "\\{byte:03o}"); // a string takes anything
            }
            continue;
        }
        let means_something =
            if has_codes { "\\'".contains(character) } else { "\\ ()[]{}<>\"'`!#$&;|*?\t~=^".contains(character) };
        if means_something {
            out.push('\\');
        }
        out.push(character);
    }
    if has_codes {
        out.push('\'');
    }
    out
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn files_are_told_from_text_that_speaks_of_one() {
        let file = |path: &str| Piece::File(path.into());
        assert_eq!(pieces("file:///a%20b/c.png".into()), [file("/a b/c.png")]);
        assert_eq!(pieces("file:///a\r\nfile:///b\r\n".into()), [file("/a"), file("/b")]);
        for text in ["see file:///a", "file:///a\nand more", "https://a.b", "", "\n"] {
            assert_eq!(pieces(text.into()), [Piece::Text(text.into())], "{text:?}");
        }
    }

    #[test]
    fn a_list_of_addresses_has_files_and_others_and_no_line_break_of_its_own() {
        let list = "# from somewhere\r\nfile:///a%20b\r\nhttps://a.b/#c\r\n";
        assert_eq!(listed(list), [Piece::File("/a b".into()), Piece::Text("https://a.b/#c".into())]);
        assert_eq!(typed(&listed(list)), "/a\\ b https://a.b/#c");
        assert_eq!(listed("\r\n"), []);
    }

    #[test]
    fn a_shell_gets_the_path_whatever_is_in_it() {
        let hard =
            ["/plain", "/it's \"$HOME\" `x`", "/~a=b^c", "/a\nb\t'\\", "/*?[a]{b,c}", "/é 👋", "/a;b&c|d<e>f#g!h"];
        for shell in ["/bin/bash", "/bin/sh"] {
            for path in hard {
                if shell == "/bin/sh" && path.contains('\n') {
                    continue; // not every one of these knows $'…'
                }
                let line = typed(&[Piece::File(path.into())]);
                assert!(!line.contains(char::is_control), "{line}");
                let printed = Command::new(shell).args(["-c", &format!("printf %s {line}")]).output().unwrap().stdout;
                assert_eq!(String::from_utf8_lossy(&printed), path, "{shell}: {line}");
            }
        }
    }
}
