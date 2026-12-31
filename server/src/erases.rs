//! Finds where the screen is erased, in all that a program prints. The terminal does it and tells nobody.

const ESCAPE: u8 = 0x1b;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erase {
    /// The whole screen: `ESC [ 2 J`.
    All,
    /// From the cursor on, which is the whole screen too when that is at its top: `ESC [ J` or `ESC [ 0 J`.
    Below,
}

/// How much of such a sequence has come. The rest may come with the next output.
#[derive(Clone, Copy, Debug, Default)]
enum Begun {
    #[default]
    Nothing,
    Escape,
    Sequence(Erase),
}

#[derive(Debug, Default)]
pub struct Erases(Begun);

impl Erases {
    /// Splits the output after the first erase in it. Without one it's all in the first half.
    pub fn split<'b>(&mut self, bytes: &'b [u8]) -> (&'b [u8], Option<Erase>, &'b [u8]) {
        let mut at = 0;
        while let Some(byte) = bytes.get(at) {
            at += 1;
            self.0 = match (self.0, byte) {
                (_, &ESCAPE) => Begun::Escape,
                (Begun::Escape, b'[') | (Begun::Sequence(Erase::Below), b'0') => Begun::Sequence(Erase::Below),
                (Begun::Sequence(Erase::Below), b'2') => Begun::Sequence(Erase::All),
                (Begun::Sequence(erase), b'J') => {
                    self.0 = Begun::Nothing;
                    let (before, after) = bytes.split_at_checked(at).unwrap_or((bytes, &[]));
                    return (before, Some(erase), after);
                }
                _ => {
                    // Most of the output is text, and this looks at all of it.
                    let text = bytes.get(at..).unwrap_or_default().iter().position(|byte| *byte == ESCAPE);
                    at = text.map_or(bytes.len(), |text| at + text);
                    Begun::Nothing
                }
            };
        }
        (bytes, None, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(pieces: &[&str]) -> Vec<(String, Erase)> {
        let (mut erases, mut found, mut before) = (Erases::default(), vec![], String::new());
        for piece in pieces {
            let mut left = piece.as_bytes();
            while !left.is_empty() {
                let (some, erase, rest) = erases.split(left);
                before.push_str(str::from_utf8(some).unwrap());
                found.extend(erase.map(|erase| (std::mem::take(&mut before), erase)));
                left = rest;
            }
        }
        found
    }

    #[test]
    fn an_erase_is_found_wherever_the_output_is_cut() {
        let output = "a\x1b[Hb\x1b\x1b[2Jc\x1b[31md\x1b[Je";
        let wanted = [("a\x1b[Hb\x1b\x1b[2J".into(), Erase::All), ("c\x1b[31md\x1b[J".into(), Erase::Below)];
        for at in 0..=output.len() {
            assert_eq!(found(&<[&str; 2]>::from(output.split_at(at))), wanted, "{at}");
        }
        assert_eq!(found(&["\x1b[0J"]), [("\x1b[0J".into(), Erase::Below)]);
    }

    #[test]
    fn what_erases_less_is_left_out() {
        assert_eq!(found(&["2J [J \x1b[1J \x1b[3J \x1b[2K \x1b[?2J \x1b[22J \x1b[2 J \x1b]J\x07 \x1bJ \x1b["]), []);
    }
}
