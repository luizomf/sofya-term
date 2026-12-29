//! The commands by themselves, for a machine where there's no window to show.

use std::{env, process::ExitCode};

use sofya_cli::{Outcome, called, is_called_from_afar, is_command, refused, run};

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let outcome = if arguments.is_empty() && is_called_from_afar() {
        called(None).unwrap_or_else(refused)
    } else if arguments.first().is_some_and(|first| is_command(first)) {
        run(&arguments)
    } else {
        eprint!("{}", sofya_cli::USAGE);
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
