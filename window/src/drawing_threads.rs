//! A pool of threads that draws many characters at once.

use std::{
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use compact_str::CompactString;

use crate::font::{Font, Image, Style};

type Text = (CompactString, Style);

/// Threads that draw characters, each with fonts of its own. They end when this is dropped.
pub struct DrawingThreads {
    ask: Vec<Sender<Vec<Text>>>,
    drawn: Receiver<Vec<(Text, Image)>>,
}

impl DrawingThreads {
    /// `size` is the font's, in pixels.
    pub fn new(size: f64) -> Self {
        // One is left for the server, which has the program's next frame to read.
        let threads = thread::available_parallelism().map_or(1, |threads| threads.get().saturating_sub(1).clamp(1, 8));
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
