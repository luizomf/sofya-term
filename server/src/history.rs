//! What bash makes of a line before it runs it: a `!` or a `^` may stand for something from its history.

/// Whether bash would change this line as it reads it ("History Expansion" in its manual). Then it would run another
/// line, or none and print an error. zsh can be told on the line itself to leave it alone, and bash can't.
///
/// If it's hard to tell this is true: `!(` is only a pattern with `extglob`.
pub fn bash_changes(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let is_after = |at: usize, wanted: char| chars.iter().skip(at + 1).any(|char| *char == wanted);
    let (mut at, mut is_quoted, mut before) = (0, false, None);
    while let Some(&char) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        match char {
            '^' if !is_quoted && before.is_none_or(|before| before == '\n') => return true,
            '\\' => at += 1,
            '\'' if !is_quoted => at = closing_quote(&chars, at, before == Some('$')),
            '"' => is_quoted = !is_quoted,
            // bash also takes the rest of the line for a comment.
            '#' if !is_quoted && before.is_none_or(|before| before.is_whitespace() || ";&|()<>".contains(before)) => {
                at += chars.iter().skip(at).take_while(|char| **char != '\n').count();
                before = Some('\n');
                continue;
            }
            '!' => {
                let two_before = at.checked_sub(2).and_then(|at| chars.get(at)).copied();
                let is_plain = match (before, next) {
                    (_, None | Some(' ' | '\t' | '\n' | '\r' | '=')) | (Some('$'), _) => true,
                    (_, Some('"')) => is_quoted,
                    (Some('['), _) => is_after(at, ']'),
                    (Some('{'), _) => two_before == Some('$') && is_after(at, '}'),
                    _ => false,
                };
                if !is_plain {
                    return true;
                }
            }
            _ => {}
        }
        before = chars.get(at).copied();
        at += 1;
    }
    false
}

/// Where the quote that opens here closes. Only in `$'…'` may a backslash escape a quote.
fn closing_quote(chars: &[char], opening: usize, escapes: bool) -> usize {
    let mut at = opening + 1;
    while let Some(&char) = chars.get(at) {
        match char {
            '\'' => break,
            '\\' if escapes => at += 2,
            _ => at += 1,
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answers of `history -p` in bash 5.1, 5.2 and 5.3.
    #[test]
    fn a_line_that_bash_would_change_is_told_from_one_that_it_leaves() {
        let changed = [
            "echo a!b",
            "echo \"c!d\"",
            "echo \"it's !x\"",
            "echo 'it'\\''s' !x",
            "echo \"a 'b!c' d\"",
            "git commit -m \"feat!: x\"",
            "echo !!",
            "echo $(echo a!b)",
            "echo `echo a!b`",
            "echo !\"x\"",
            "echo \"$x\"!y",
            "^a^b",
            "echo one\n^one^two",
            "x=1; echo !$",
            "cat <<'E' !x",
            "echo !-1",
            "echo a;!b",
            "echo \"a\\\"!b\"",
        ];
        let left = [
            "echo 'e!f'",
            "echo wow!",
            "echo \"wow!\"",
            "echo \"wow!\" more",
            "echo wow! more",
            "[[ ! -f x ]]",
            "[ a != b ]",
            "if ! grep x y; then :; fi",
            "echo $!",
            "echo ${!var}",
            "echo ${!arr[@]}",
            "ls [!a]*",
            "echo \\!x",
            "echo \"\\!x\"",
            "echo $'a\\'b!c'",
            "echo 'a \"b!c\" d'",
            "git commit -m 'feat!: x'",
            "echo a # c!d",
            "echo a!",
            "echo \"!\"",
            "echo a!=b",
            " ^a^b",
            "echo a^b",
            "echo \"a\"'!b'\"c\"",
            "echo 'a\n!b'",
            "",
        ];
        for line in changed {
            assert!(bash_changes(line), "{line}");
        }
        for line in left {
            assert!(!bash_changes(line), "{line}");
        }
        assert!(bash_changes("ls !(x)"), "a pattern, or not: nobody says which here");
    }
}
