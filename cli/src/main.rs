//! The commands by themselves, for a machine where there's no window to show.

use std::{
    env,
    io::{self, Write as _},
    process::ExitCode,
};

use sofya_cli::{Outcome, USAGE, called, go_to_last, is_called_from_afar, is_command, is_in_another_terminal, run};
use sofya_wire::name_and_version;

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    match arguments.first().and_then(|first| first.to_str()) {
        Some("--version") => return print(&name_and_version("sofya", option_env!("SOFYA_COMMIT"))),
        Some("--help" | "-h") => return print(&format!("{USAGE}sofya --version says which version this is.\n")),
        _ => {}
    }
    let outcome = if arguments.is_empty() && (is_called_from_afar() || is_in_another_terminal()) {
        go_to_last()
    } else if arguments.first().is_some_and(|first| is_command(first)) {
        run(&arguments)
    } else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    // One typed in a window of Sofya is seen on another machine.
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
        Outcome::Keys => {
            eprintln!("sofya: the keys are of the app, and there's none here");
            ExitCode::FAILURE
        }
        Outcome::Visit(hop) => {
            eprintln!("sofya: this machine has no app to show {}", hop.host());
            ExitCode::FAILURE
        }
    }
}

/// It fails when nobody reads it.
fn print(text: &str) -> ExitCode {
    if io::stdout().write_all(text.as_bytes()).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
