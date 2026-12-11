use std::io::{self, Write};
use std::process::ExitCode;

use purga::cli::{self, Console, FAILURE};
use purga_core::host::SystemHost;

fn main() -> ExitCode {
    let Some(home) = std::env::home_dir() else {
        let _ = writeln!(io::stderr(), "purga: cannot find the home directory");
        return ExitCode::from(FAILURE);
    };

    let host = SystemHost::new(home);
    let code = cli::run(
        std::env::args_os().collect(),
        &host,
        &mut Console {
            stdout: &mut io::stdout().lock(),
            stderr: &mut io::stderr().lock(),
        },
    );

    ExitCode::from(code)
}
