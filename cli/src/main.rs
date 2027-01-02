//! The commands alone, for a machine that has no window to show.

use std::{
    env,
    io::{self, Write as _},
    process::ExitCode,
};

use sofya_cli::{
    Outcome, USAGE, asks_for_report, called, go_to_last, is_called_from_afar, is_in_another_terminal, report, run,
    without_help_first,
};
use sofya_wire::name_and_version;

fn main() -> ExitCode {
    let arguments = without_help_first(env::args_os().skip(1).collect());
    if asks_for_report(&arguments) {
        return print(&report()); // no window here, so no GPU
    }
    match arguments.first().and_then(|first| first.to_str()) {
        Some("--version" | "-V" | "-v") => return print(&name_and_version("sofya", option_env!("SOFYA_COMMIT"))),
        Some("--help" | "-h" | "help") => return print(USAGE),
        _ => {}
    }
    let outcome = if !arguments.is_empty() {
        run(&arguments)
    } else if is_called_from_afar() || is_in_another_terminal() {
        go_to_last()
    } else {
        eprint!("{USAGE}");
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
            eprintln!("sofya: %{pane} is there, and there's no app here to show it");
            ExitCode::FAILURE
        }
        Outcome::Keys(_) => {
            eprintln!("sofya: the keys are of the app, and there's none here");
            ExitCode::FAILURE
        }
        Outcome::Status { .. } => {
            eprintln!("sofya: the status line is of the app, and there's none here");
            ExitCode::FAILURE
        }
        Outcome::Visit(hop) => {
            eprintln!("sofya: this machine has no app to show {}", hop.host());
            ExitCode::FAILURE
        }
    }
}

fn print(text: &str) -> ExitCode {
    if io::stdout().write_all(text.as_bytes()).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
