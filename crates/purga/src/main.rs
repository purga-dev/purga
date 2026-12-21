use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

use purga::cli::{self, Console, FAILURE};
use purga_core::host::SystemHost;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().collect();
    let home = std::env::home_dir().unwrap_or_default();

    let below_root = home.is_absolute()
        && fs::canonicalize(&home)
            .is_ok_and(|resolved| resolved.is_dir() && resolved.parent().is_some());

    if cli::reads_home(&arguments) && !below_root {
        let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let _ = writeln!(
            io::stderr(),
            "purga: the home directory `{}` must be an existing absolute folder below the filesystem root; set `{variable}` to your own",
            home.display()
        );

        return ExitCode::from(FAILURE);
    }

    let host = SystemHost::new(home);
    let code = cli::run(
        arguments,
        &host,
        &mut Console {
            stdout: &mut io::stdout().lock(),
            stderr: &mut io::stderr().lock(),
        },
    );

    ExitCode::from(code)
}
