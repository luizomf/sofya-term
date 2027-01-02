//! The commands alone, for a machine that has no window to show.

use std::{
    env,
    io::{self, Write as _},
    process::ExitCode,
};

use sofya_cli::{
    Outcome, USAGE, asks_for_report, called, go_to_last, is_called_from_afar, is_in_another_terminal, paint, report,
    run, without_help_first,
};
use sofya_wire::name_and_version;

fn main() -> ExitCode {
    let arguments = without_help_first(env::args_os().skip(1).collect());
    if asks_for_report(&arguments) {
        return print(&report()); // no window here, so no GPU
    }
    match arguments.first().and_then(|first| first.to_str()) {
        Some("--version" | "-V" | "-v") => return print(&name_and_version("sofya", option_env!("SOFYA_COMMIT"))),
        Some("--help" | "-h" | "help") => return told(paint::print(io::stdout(), USAGE).is_ok()),
        _ => {}
    }
    let outcome = if !arguments.is_empty() {
        run(&arguments)
    } else if is_called_from_afar() || is_in_another_terminal() {
        go_to_last()
    } else {
        let _ = paint::print(io::stderr(), USAGE);
        return ExitCode::from(2);
    };
    // This was typed in a window of Sofya that is shown on another machine.
    let outcome = match outcome {
        Outcome::Show { pane, from: Some(from) } => {
            called(Some(pane)).unwrap_or(Outcome::Show { pane, from: Some(from) })
        }
        outcome => outcome,
    };
    match outcome {
        Outcome::Over(code) => code,
        Outcome::Show { pane, .. } => {
            paint::complain(&format!("%{pane} is there, and there's no app here to show it"), None);
            ExitCode::FAILURE
        }
        Outcome::Keys(_) => {
            paint::complain("the keys are of the app, and there's none here", None);
            ExitCode::FAILURE
        }
        Outcome::Status { .. } => {
            paint::complain("the status line is of the app, and there's none here", None);
            ExitCode::FAILURE
        }
        Outcome::Visit(hop) => {
            paint::complain(&format!("this machine has no app to show {}", hop.host()), None);
            ExitCode::FAILURE
        }
    }
}

fn print(text: &str) -> ExitCode {
    told(io::stdout().write_all(text.as_bytes()).is_ok())
}

const fn told(is_written: bool) -> ExitCode {
    if is_written { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
