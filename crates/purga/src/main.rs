use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use purga::cli::{self, Console, FAILURE, Run, USAGE};
use purga::tui;
use purga_core::host::{self, SystemHost};
use purga_core::places;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().collect();
    let home = std::env::home_dir().unwrap_or_default();

    if cli::reads_home(&arguments) && !host::is_usable_home(&home) {
        let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let _ = writeln!(
            io::stderr(),
            "purga: the home directory `{}` must be an existing absolute folder below the filesystem root; set `{variable}` to your own",
            home.display()
        );

        return ExitCode::from(FAILURE);
    }

    if let Some(problem) = places::folders_problem() {
        let _ = writeln!(
            io::stderr(),
            "purga: the built-in folders.yaml does not parse: {problem}"
        );

        return ExitCode::from(FAILURE);
    }

    let host = SystemHost::new(home);
    let run = cli::run(
        arguments,
        &host,
        &mut Console {
            stdout: &mut io::stdout().lock(),
            stderr: &mut io::stderr().lock(),
        },
    );

    if let Run::Exit(code) = run {
        return ExitCode::from(code);
    }

    if !io::stdout().is_terminal() {
        let _ = writeln!(
            io::stderr(),
            "purga: the tree needs a terminal; see `purga --help`"
        );

        return ExitCode::from(USAGE);
    }

    match tui::run(&host) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "purga: the tree failed: {error}");

            ExitCode::from(FAILURE)
        }
    }
}
