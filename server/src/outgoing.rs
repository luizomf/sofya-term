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
    then: Option<Given>,
}

#[derive(Debug, Default)]
pub struct Outgoing(VecDeque<Piece>);

impl Outgoing {
    pub fn push(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        match self.last() {
            Some(piece) => piece.bytes.extend_from_slice(bytes),
            None => self.0.push_back(Piece { bytes: bytes.into(), ..Piece::default() }),
        }
    }

    pub fn then(&mut self, given: Given) {
        match self.last() {
            Some(piece) => piece.then = Some(given),
            None => self.0.push_back(Piece { then: Some(given), ..Piece::default() }),
        }
    }

    /// What is added next waits until the program has read everything before it.
    pub fn wait(&mut self) {
        self.0.push_back(Piece { waits: true, ..Piece::default() });
    }

    fn last(&mut self) -> Option<&mut Piece> {
        self.0.back_mut().filter(|piece| piece.then.is_none())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn waits(&self) -> bool {
        self.0.front().is_some_and(|piece| piece.waits)
    }

    /// The program has read everything, or won't.
    pub fn go_on(&mut self) {
        if let Some(piece) = self.0.front_mut() {
            piece.waits = false;
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Writes what `stream` has room for, up to a piece that waits, and returns what happened by that.
    pub fn write(&mut self, stream: &mut impl Write) -> io::Result<Vec<Given>> {
        let mut given = vec![];
        while let Some(piece) = self.0.front_mut().filter(|piece| !piece.waits) {
            write_some(stream, &mut piece.bytes)?;
            if !piece.bytes.is_empty() {
                break;
            }
            given.extend(mem::take(&mut piece.then));
            self.0.pop_front();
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
}
