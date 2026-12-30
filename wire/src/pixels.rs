//! Where a window keeps the pixels of a picture.

use std::{io, ops::Deref};

use memmap2::MmapMut;

/// A list of bytes with room of its own, straight from the system, which gets it back with the picture.
///
/// What a `Vec` leaves,
/// macOS keeps ready for the next one, hundreds of megabytes of it, for as long as the program runs.
#[derive(Debug, Default)]
pub struct Pixels {
    /// None for no bytes, which no system gives room for.
    room: Option<MmapMut>,
    length: usize,
}

impl Pixels {
    /// Of none yet, and with room for so many bytes.
    pub(crate) fn with_room(bytes: usize) -> io::Result<Self> {
        let room = if bytes == 0 { None } else { Some(MmapMut::map_anon(bytes)?) };
        Ok(Self { room, length: 0 })
    }

    pub(crate) fn room(&self) -> usize {
        self.room.as_ref().map_or(0, |room| room.len())
    }

    /// Takes in more, or nothing if there's no room for all of it.
    pub(crate) fn extend(&mut self, more: &[u8]) {
        let end = self.length.saturating_add(more.len());
        if let Some(free) = self.room.as_mut().and_then(|room| room.get_mut(self.length..end)) {
            free.copy_from_slice(more);
            self.length = end;
        }
    }
}

impl Deref for Pixels {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.room.as_ref().and_then(|room| room.get(..self.length)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_what_came_and_takes_no_more_than_there_is_room_for() {
        let mut pixels = Pixels::with_room(5).unwrap();
        assert_eq!((&*pixels, pixels.room()), (&[][..], 5));
        pixels.extend(&[1, 2, 3]);
        pixels.extend(&[4, 5, 6]);
        assert_eq!(*pixels, [1, 2, 3], "half of a piece is of no use");
        pixels.extend(&[4, 5]);
        assert_eq!(*pixels, [1, 2, 3, 4, 5]);
        let mut none = Pixels::with_room(0).unwrap();
        none.extend(&[1]);
        assert_eq!((&*none, none.room()), (&[][..], 0));
    }
}
