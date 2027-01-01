//! What is on its way to the program, in the order it was typed. The text of one command is never mixed with that of
//! another, nor with a line typed by hand.

use std::{
    collections::VecDeque,
    io::{self, Write},
    mem,
};

use crate::client::write_some;

/// What happens once everything before it was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Given {
    /// An Enter went, by hand in a window or from a command.
    Enter { has_text: bool, by_hand: bool },
    /// A key that answers a question, if there's one. `stops` tells whether it's one that has a program stop.
    Choice { stops: bool },
    /// Everything that this client had to type.
    All(u64),
}

#[derive(Debug, Default)]
struct Piece {
    bytes: Vec<u8>,
    /// Goes only after the program has read what went before.
    waits: bool,
    /// Only an agent may get it, from this client.
    told_by: Option<u64>,
    /// Whoever typed it wants no question answered by it.
    heeds: bool,
    then: Option<Given>,
}

#[derive(Debug, Default)]
pub struct Outgoing {
    pieces: VecDeque<Piece>,
    /// Who tells an agent what is added now.
    pub told_by: Option<u64>,
    /// Whether what is added now should answer no question that the program asks before it gets there.
    pub heeds_questions: bool,
    /// Whether a window or a command ever gave the program anything.
    pub touched: bool,
}

impl Outgoing {
    /// Adds what a window or a command gives the program.
    pub fn push(&mut self, bytes: &[u8]) {
        self.touched |= !bytes.is_empty();
        self.push_unasked(bytes);
    }

    /// Adds what the terminal says by itself, such as an answer. Nobody gave the program anything by that.
    pub fn push_unasked(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        match self.last() {
            Some(piece) => piece.bytes.extend_from_slice(bytes),
            None => self.add(Piece { bytes: bytes.into(), ..Piece::default() }),
        }
    }

    pub fn then(&mut self, given: Given) {
        match self.last() {
            Some(piece) => piece.then = Some(given),
            None => self.add(Piece { then: Some(given), ..Piece::default() }),
        }
    }

    /// What is added next waits until the program has read everything before it.
    pub fn wait(&mut self) {
        self.add(Piece { waits: true, ..Piece::default() });
    }

    fn add(&mut self, piece: Piece) {
        self.pieces.push_back(Piece { told_by: self.told_by, heeds: self.heeds_questions, ..piece });
    }

    fn last(&mut self) -> Option<&mut Piece> {
        let (told_by, heeds) = (self.told_by, self.heeds_questions);
        self.pieces.back_mut().filter(|piece| piece.then.is_none() && piece.told_by == told_by && piece.heeds == heeds)
    }

    /// Whether an agent is still being told something, and by this client if one is given.
    pub fn tells(&self, client: Option<u64>) -> bool {
        self.pieces
            .iter()
            .any(|piece| piece.told_by.is_some() && client.is_none_or(|client| piece.told_by == Some(client)))
    }

    /// How much an agent is still to be told.
    pub fn left_to_tell(&self) -> usize {
        self.pieces.iter().filter(|piece| piece.told_by.is_some()).map(|piece| piece.bytes.len()).sum()
    }

    /// Who told an agent what it has yet to read before it gets the rest.
    pub fn waits_for_an_agent(&self) -> Option<u64> {
        self.pieces.front().filter(|piece| piece.waits)?.told_by
    }

    /// Leaves out whatever only an agent may get.
    pub fn hush(&mut self) {
        self.pieces.retain(|piece| piece.told_by.is_none());
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    pub fn waits(&self) -> bool {
        self.pieces.front().is_some_and(|piece| piece.waits)
    }

    /// The program has read everything, or won't.
    pub fn go_on(&mut self) {
        if let Some(piece) = self.pieces.front_mut() {
            piece.waits = false;
        }
    }

    /// Takes back the rest of what a command typed, if the next of it waits and should answer no question. Returns
    /// whose it was. None if nothing of it is left to write: then no key would answer anything.
    pub fn take_back(&mut self) -> Option<u64> {
        self.pieces.front().filter(|piece| piece.waits && piece.heeds)?;
        let (last, whose) = self.pieces.iter().enumerate().find_map(|(index, piece)| match piece.then {
            Some(Given::All(whose)) => Some((index, whose)),
            _ => None,
        })?;
        self.pieces.iter().take(last + 1).find(|piece| !piece.bytes.is_empty())?;
        self.pieces.drain(..=last);
        Some(whose)
    }

    pub fn clear(&mut self) {
        self.pieces.clear();
    }

    /// Writes what `stream` has room for, up to a piece that waits, and returns what happened by that.
    pub fn write(&mut self, stream: &mut impl Write) -> io::Result<Vec<Given>> {
        let mut given = vec![];
        while let Some(piece) = self.pieces.front_mut().filter(|piece| !piece.waits) {
            write_some(stream, &mut piece.bytes)?;
            if !piece.bytes.is_empty() {
                break;
            }
            given.extend(mem::take(&mut piece.then));
            self.pieces.pop_front();
        }
        Ok(given)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_in_order_and_tells_what_came_to_be() {
        let enter = Given::Enter { has_text: false, by_hand: true };
        let (mut outgoing, mut written) = (Outgoing::default(), vec![]);
        outgoing.push(b"by ");
        outgoing.push(b"hand\r");
        outgoing.then(enter);
        outgoing.push(b"text");
        outgoing.wait();
        outgoing.push(b"\r");
        outgoing.then(enter);
        outgoing.then(Given::All(3));
        outgoing.push(b"later");
        assert_eq!(outgoing.write(&mut written).unwrap(), [enter]);
        assert_eq!((written.as_slice(), outgoing.waits()), (b"by hand\rtext".as_slice(), true));
        assert_eq!(outgoing.write(&mut written).unwrap(), []);
        outgoing.go_on();
        assert_eq!(outgoing.write(&mut written).unwrap(), [enter, Given::All(3)]);
        assert_eq!((written.as_slice(), outgoing.is_empty()), (b"by hand\rtext\rlater".as_slice(), true));
    }

    #[test]
    fn only_what_heeds_questions_is_taken_back_and_only_of_that_command() {
        let (mut outgoing, mut written) = (Outgoing::default(), vec![]);
        for (heeds, whose) in [(false, 1), (true, 2)] {
            outgoing.heeds_questions = heeds;
            outgoing.push(b"text");
            outgoing.wait();
            outgoing.push(b"\r");
            outgoing.then(Given::All(whose));
            outgoing.heeds_questions = false;
            outgoing.push(b"by hand");
            assert_eq!(outgoing.write(&mut written).unwrap(), []);
            assert_eq!(outgoing.take_back(), heeds.then_some(whose));
            outgoing.go_on();
            assert_eq!(outgoing.write(&mut written).unwrap(), if heeds { vec![] } else { vec![Given::All(whose)] });
            assert!(outgoing.is_empty());
        }
        assert_eq!(written, b"text\rby handtextby hand");
        // A text with no key after it only waits to be read.
        outgoing.heeds_questions = true;
        outgoing.push(b"text");
        outgoing.wait();
        outgoing.then(Given::All(3));
        assert_eq!(outgoing.write(&mut written).unwrap(), []);
        assert_eq!(outgoing.take_back(), None);
    }
}
