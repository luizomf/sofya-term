//! The commands by themselves, for a machine where there's no window to show.

use std::{env, process::ExitCode};

use sofya_cli::{Outcome, is_command, run};

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if !arguments.first().is_some_and(|first| is_command(first)) {
        eprint!("{}", sofya_cli::USAGE);
        return ExitCode::from(2);
    }
    match run(&arguments) {
        Outcome::Over(code) => code,
        Outcome::Show { pane, .. } => {
            eprintln!("sofya: %{pane} is there, and there's no app here to show it");
            ExitCode::FAILURE
        }
        Outcome::Visit(hop) => {
            eprintln!("sofya: there's no app here to show {}: this is for a Mac", hop.host());
            ExitCode::FAILURE
        }
    }
}
