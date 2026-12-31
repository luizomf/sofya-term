//! A pool of threads that draws many characters at once.

use std::{
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use compact_str::CompactString;

use crate::{
    font::{Font, Image, Style},
    typeface::AT_ONCE,
};

type Text = (CompactString, Style);

/// Threads that draw characters, each with its own fonts. They end when this is dropped.
pub struct DrawingThreads {
    ask: Vec<Sender<Vec<Text>>>,
    drawn: Receiver<Vec<(Text, Image)>>,
}

impl DrawingThreads {
    pub fn new(size: f64) -> Self {
        // One core is left for the server, which has to read the next output of the program.
        let threads =
            thread::available_parallelism().map_or(1, |threads| threads.get().saturating_sub(1).clamp(1, AT_ONCE));
        let (done, drawn) = channel();
        let ask = (0..threads).map(|_| {
            let (ask, asked) = channel::<Vec<Text>>();
            let done = done.clone();
            thread::spawn(move || {
                let font = Font::new(size);
                for texts in asked {
                    let images = texts.into_iter().map(|(text, style)| {
                        let image = font.draw(&text, style);
                        ((text, style), image)
                    });
                    if done.send(images.collect()).is_err() {
                        break;
                    }
                }
            });
            ask
        });
        Self { ask: ask.collect(), drawn }
    }

    pub fn draw(&self, texts: &[Text]) -> Vec<(Text, Image)> {
        let share = texts.len().div_ceil(self.ask.len()).max(1);
        let asked = self.ask.iter().zip(texts.chunks(share)).filter(|(ask, texts)| ask.send(texts.to_vec()).is_ok());
        let asked = asked.count();
        self.drawn.iter().take(asked).flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::font::Room;

    /// On Linux, seven threads once took ten times as long as one, since they waited for each other.
    #[test]
    #[ignore = "a second of drawing, as fast as it goes"]
    fn many_threads_are_no_slower_than_one() {
        let style = Style { bold: false, italic: false, room: Room::Wide };
        let texts: Vec<Text> =
            ('\u{4e00}'..).take(1000).map(|character| (character.to_string().into(), style)).collect();
        let time = |draw: &dyn Fn()| {
            let start = Instant::now();
            draw();
            start.elapsed()
        };
        let alone = time(&|| {
            let font = Font::new(26.0);
            for (text, style) in &texts {
                font.draw(text, *style);
            }
        });
        let together = time(&|| drop(DrawingThreads::new(26.0).draw(&texts)));
        assert!(together < 2 * alone + Duration::from_millis(50), "{together:?}, and one {alone:?}");
    }
}
