//! toyterm: one window, one shell, text on the GPU.
//!
//!     toyterm                        your shell
//!     toyterm -e COMMAND ARGS...     something else
//!     toyterm --font-size POINTS
//!     toyterm --shot FILE            after two seconds, save the window as a PPM image and leave

mod frame;
mod glyphs;
mod keys;
mod painter;
mod session;
mod view;

use std::{cell::RefCell, env, ffi::OsString, fs::File, io::Write, path::PathBuf, thread, time::Duration};

use iced::{
    Element, Size, Task,
    futures::channel::{mpsc, oneshot},
    window::{self, Screenshot},
};

use session::{GridSize, Nudge, Session};
use view::TerminalView;

const WINDOW: Size = Size::new(960.0, 640.0);
/// The window corrects it as soon as it knows its font.
const FIRST_GUESS: GridSize = GridSize { cols: 80, rows: 24, cell: [16, 32] };

struct Options {
    font_size: f32,
    shot: Option<PathBuf>,
    command: Vec<OsString>,
}

struct App {
    session: Session,
    font_size: f32,
    shot: Option<PathBuf>,
}

#[derive(Clone, Debug)]
enum Message {
    Session(Nudge),
    TimeForAShot,
    Shot(Screenshot),
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = parse(env::args_os().skip(1))?;
    let (session, nudges) = Session::start(&options.command, FIRST_GUESS)?;
    let app = App { session, font_size: options.font_size, shot: options.shot };
    // iced may boot an app more than once, in its tests; a window has one shell.
    let parts = RefCell::new(Some((app, nudges)));
    let boot = move || {
        let (app, nudges) = parts.take().expect("iced boots an app once");
        let tasks = app.first_tasks(nudges);
        (app, tasks)
    };
    iced::application(boot, App::update, App::view).title("toyterm").window_size(WINDOW).run()?;
    Ok(())
}

fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options { font_size: 13.0, shot: None, command: vec![] };
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{} needs a value", argument.display()));
        match argument.to_str() {
            Some("--font-size") => {
                let size = value()?;
                let size = size.to_str().and_then(|size| size.parse().ok()).filter(|size| (4.0..=100.0).contains(size));
                options.font_size = size.ok_or("--font-size goes from 4 to 100")?;
            }
            Some("--shot") => options.shot = Some(value()?.into()),
            Some("-e") => {
                options.command = arguments.by_ref().collect();
                if options.command.is_empty() {
                    return Err("-e needs a command".into());
                }
            }
            _ => return Err(format!("unknown argument {}; there are -e, --font-size and --shot", argument.display())),
        }
    }
    Ok(options)
}

impl App {
    fn first_tasks(&self, nudges: mpsc::Receiver<Nudge>) -> Task<Message> {
        let listen = Task::run(nudges, Message::Session);
        if self.shot.is_none() {
            return listen;
        }
        let (ring, alarm) = oneshot::channel();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(2));
            ring.send(())
        });
        Task::batch([listen, Task::perform(alarm, |_| Message::TimeForAShot)])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // Any message makes iced draw the window again, and that's all a new frame needs.
            Message::Session(Nudge::NewFrame) => Task::none(),
            Message::Session(Nudge::Closed) => iced::exit(),
            Message::TimeForAShot => window::latest().and_then(window::screenshot).map(Message::Shot),
            Message::Shot(shot) => {
                if let Some(path) = &self.shot
                    && let Err(error) = save(&shot, path)
                {
                    eprintln!("toyterm: {}: {error}", path.display());
                }
                iced::exit()
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        TerminalView { session: &self.session, font_size: self.font_size }.into()
    }
}

fn save(shot: &Screenshot, path: &PathBuf) -> std::io::Result<()> {
    let mut file = File::create(path)?;
    writeln!(file, "P6 {} {} 255", shot.size.width, shot.size.height)?;
    let rgb: Vec<u8> = shot.rgba.as_chunks().0.iter().flat_map(|&[r, g, b, _]| [r, g, b]).collect();
    file.write_all(&rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Options, String> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn everything_after_e_belongs_to_the_command() {
        let options = parsed("--font-size 11 -e vim --shot x").unwrap();
        assert!((options.font_size - 11.0).abs() < f32::EPSILON);
        assert_eq!(options.command, ["vim", "--shot", "x"]);
        assert_eq!(options.shot, None);
    }

    #[test]
    fn mistakes_are_named() {
        for line in ["-e", "--font-size", "--font-size huge", "--font-size 1000", "--tabs"] {
            assert!(parsed(line).is_err(), "{line}");
        }
    }
}
