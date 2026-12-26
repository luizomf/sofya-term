//! The windows, all in one process: a Mac gives each process an icon in the Dock.

use std::{ffi::OsString, path::PathBuf, time::Instant};

use winit::{
    application::ApplicationHandler,
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::WindowId,
};

use crate::{
    Outcome,
    link::{News, Which},
    painter::Gpu,
    report,
    window::{TerminalWindow, Wish},
};

#[derive(Clone)]
pub struct Options {
    /// In logical pixels.
    pub font_size: f32,
    /// Where to save a picture, instead of opening a window.
    pub shot: Option<PathBuf>,
    /// Where to write, for each frame, when it was drawn and how long that took.
    pub pace: Option<PathBuf>,
    /// Which one to join, or start, whether or not a window has it.
    pub session: Option<String>,
    /// Empty for the user's shell.
    pub command: Vec<OsString>,
}

impl Options {
    pub fn which(&self) -> Which<'_> {
        match &self.session {
            Some(session) => Which::Named(session, &self.command),
            None if self.command.is_empty() => Which::Free,
            None => Which::New(&self.command),
        }
    }
}

/// Until the last window is closed, which the shells don't notice.
pub fn run(options: Options) -> Outcome<()> {
    let events = EventLoop::with_user_event().build()?;
    let mut app = App { options, proxy: events.create_proxy(), gpu: None, windows: vec![], error: None };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

struct App {
    options: Options,
    proxy: EventLoopProxy<(WindowId, News)>,
    /// All the windows draw with the same one. The first of them finds it.
    gpu: Option<Gpu>,
    windows: Vec<TerminalWindow>,
    /// Why the last window closed, when it wasn't the user's wish.
    error: Option<Box<dyn std::error::Error>>,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop, which: Which<'_>, beside: Option<WindowId>) -> Outcome<()> {
        let beside = self.windows.iter().find(|window| Some(window.id()) == beside);
        let font_size = beside.map_or(self.options.font_size, TerminalWindow::font_size);
        // It has room for the frames of one window.
        let pace = self.options.pace.as_deref().filter(|_| beside.is_none());
        let window = TerminalWindow::open(events, &mut self.gpu, &self.proxy, which, font_size, beside, pace)?;
        self.windows.push(window);
        Ok(())
    }

    fn close(&mut self, events: &ActiveEventLoop, id: WindowId, result: Outcome<()>) {
        self.windows.retain(|window| window.id() != id);
        self.settle(events, result);
    }

    /// Leaves when no window is left, and otherwise says what went wrong while the others go on.
    fn settle(&mut self, events: &ActiveEventLoop, result: Outcome<()>) {
        if self.windows.is_empty() {
            self.error = result.err();
            events.exit();
        } else if let Err(error) = result {
            report(&*error);
        }
    }
}

impl ApplicationHandler<(WindowId, News)> for App {
    /// winit gives a window only once the app is running.
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.windows.is_empty() {
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::ActiveEventLoopExtMacOS;
                // Or a Mac set to prefer tabs makes one of each new window.
                events.set_allows_automatic_window_tabbing(false);
            }
            let options = self.options.clone();
            let opened = self.open(events, options.which(), None);
            self.settle(events, opened);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, (id, news): (WindowId, News)) {
        match news {
            News::Over(result) => self.close(events, id, result.map_err(Into::into)),
            news => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                    window.hear(news);
                }
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            self.windows.iter().for_each(TerminalWindow::blink);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        match window.handle(event) {
            Some(Wish::Close) => self.close(events, id, Ok(())),
            Some(Wish::Open) => {
                let opened = self.open(events, Which::Free, Some(id));
                self.settle(events, opened);
            }
            None => {}
        }
        let next: Option<Instant> = self.windows.iter().filter_map(TerminalWindow::next_blink).min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
