//! Who's asked before the app quits, and that a logout never waits for an answer, not even with a question
//! open: the one before quitting, or another that came while winit was busy.
#![cfg(target_os = "macos")]

use std::{
    env,
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

use block2::RcBlock;
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventSendOptions, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use sofya_app::Question;
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::WindowId,
};

/// What each copy of this program tries, and what it says until it's over.
const PARTS: [(&str, &str); 6] = [
    ("nothing to ask", ""),
    ("no and then yes", "asked 1\nasked 2\n"),
    ("logout", ""),
    ("logout right after", ""),
    ("logout with that question open", "open\n"),
    ("logout with another open", "open\n"),
];

static ASKED: AtomicU32 = AtomicU32::new(0);

struct App {
    part: String,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, _: &ActiveEventLoop) {
        assert!(sofya_app::ask_first(match self.part.as_str() {
            "nothing to ask" => || None,
            "no and then yes" => || Some(Box::new(second) as Question),
            _ => || Some(Box::new(ask) as Question),
        }));
        match self.part.as_str() {
            "nothing to ask" => quit(false),
            "no and then yes" => [0.2, 0.4].into_iter().for_each(|after| quit_after(after, false)),
            "logout" => quit(true),
            "logout right after" => {
                quit(false);
                quit(true);
            }
            part => {
                // The second of three only brings the question back to the front.
                quit_after(0.3, false);
                quit_after(0.8, true);
                if part == "logout with another open" {
                    ask();
                } else {
                    quit(false);
                }
            }
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

fn second() -> bool {
    let asked = ASKED.fetch_add(1, Relaxed) + 1;
    println!("asked {asked}");
    asked == 2
}

fn ask() -> bool {
    println!("open");
    let answer = sofya_app::ask("Is it a test?", "It is.", &["Yes"]);
    println!("answered {answer:?}");
    answer.is_some()
}

/// So many seconds from now, with a question open or not.
fn quit_after(seconds: f64, is_logout: bool) {
    let tell = RcBlock::new(move |_| quit(is_logout));
    // SAFETY: the block stays on this thread, whose loop runs the timer.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &tell) };
    // SAFETY: it's the name of the modes that a question's is among.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
}

/// As the Dock does, or whoever ends the user's session, which says why.
fn quit(is_logout: bool) {
    let [class, quit, why, reason] = [*b"aevt", *b"quit", *b"why?", *b"rlgo"].map(u32::from_be_bytes);
    let event = NSAppleEventDescriptor::appleEventWithEventClass_eventID_targetDescriptor_returnID_transactionID(
        class,
        quit,
        Some(&NSAppleEventDescriptor::currentProcessDescriptor()),
        -1, // any
        0,
    );
    if is_logout {
        event.setAttributeDescriptor_forKeyword(&NSAppleEventDescriptor::descriptorWithTypeCode(reason), why);
    }
    event.sendEventWithOptions_timeout_error(NSAppleEventSendOptions::NoReply, 5.0).expect("it was sent");
}

fn main() {
    if let Some(part) = env::args().nth(1).filter(|part| PARTS.iter().any(|(name, _)| name == part)) {
        let mut events = EventLoop::builder();
        events.with_activation_policy(ActivationPolicy::Prohibited).with_activate_ignoring_other_apps(false);
        events.build().expect("an event loop").run_app(&mut App { part }).expect("it runs");
        return;
    }
    for (part, said) in PARTS {
        let mut copy = Command::new(env::current_exe().expect("this program"));
        let mut copy = copy.arg(part).stdout(Stdio::piped()).spawn().expect("it starts");
        let end = Instant::now() + Duration::from_secs(10);
        while copy.try_wait().expect("it can be asked").is_none() {
            if Instant::now() > end {
                copy.kill().expect("it's ours");
            }
            thread::sleep(Duration::from_millis(20));
        }
        let output = copy.wait_with_output().expect("it said something");
        assert!(output.status.success(), "{part}: {}", output.status);
        assert_eq!(String::from_utf8_lossy(&output.stdout), said, "{part}");
    }
}
