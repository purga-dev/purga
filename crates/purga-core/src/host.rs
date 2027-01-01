//! The outside world a scan reads: environment, `PATH`, running programs,
//! the clock, and the tools a definition asks for. A scan takes a [`Host`],
//! so tests run against a fake and never depend on the machine.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use sysinfo::{ProcessRefreshKind, RefreshKind, System, UpdateKind};

use crate::definitions::Os;

/// How long a tool may run during a scan before it is killed.
pub const SCAN_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a cleaning tool may run before it is killed.
pub const CLEAN_TIMEOUT: Duration = Duration::from_secs(30 * 60);

const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Where the system looks for a program by its bare name.
pub(crate) const PROGRAM_SEARCH_PATH: &str = "PATH";

/// The program that runs a clean with elevated rights.
pub(crate) const SUDO_PROGRAM: &str = "sudo";

/// Asks for the `sudo` password once, so the clean runs without a prompt.
const SUDO_VALIDATE: [&str; 2] = [SUDO_PROGRAM, "--validate"];

const WINDOWS_EXECUTABLE: &str = ".exe";

/// One running program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    /// The kernel's process name, at most 15 bytes on Linux, without
    /// `.exe` on Windows.
    pub name: String,
    /// The arguments joined by spaces.
    pub command_line: String,
}

/// Why a tool run produced no output to use.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolError {
    #[error("the command is empty")]
    Empty,
    #[error("cannot start: {0}")]
    Start(String),
    #[error("did not finish within {} seconds", .0.as_secs())]
    Timeout(Duration),
    #[error("exited with {0}")]
    Status(String),
    #[error("printed output that is not UTF-8")]
    Encoding,
}

pub trait Host {
    fn operating_system(&self) -> Os;
    fn home(&self) -> &Path;
    /// The filesystem root `{root}` names; `None` where there is none.
    fn root(&self) -> Option<PathBuf>;
    fn env(&self, name: &str) -> Option<String>;
    /// Whether the variable is set at all, even empty or not UTF-8.
    fn is_set(&self, name: &str) -> bool;
    /// The executable a bare program name resolves to on `PATH`.
    fn find_program(&self, name: &str) -> Option<PathBuf>;
    /// The current user's processes; another user's write their own
    /// caches, never this home's. `None` when the list cannot be read.
    fn processes(&self) -> Option<Vec<Process>>;
    /// Run an argv the caller already validated, without a shell, and
    /// return its standard output; the run is killed after `timeout`.
    fn run(&self, argv: &[String], timeout: Duration) -> Result<String, ToolError>;
    /// Ask for a `sudo` credential on the terminal, so the elevated actions
    /// that follow run under `sudo --non-interactive`.
    fn validate_sudo(&self) -> Result<(), ToolError>;
    fn now(&self) -> SystemTime;
}

/// Whether `home` can hold the places a definition names: an existing
/// absolute folder below the filesystem root.
pub fn is_usable_home(home: &Path) -> bool {
    home.is_absolute()
        && std::fs::canonicalize(home)
            .is_ok_and(|resolved| resolved.is_dir() && resolved.parent().is_some())
}

/// The real machine.
#[derive(Debug, Clone)]
pub struct SystemHost {
    home: PathBuf,
}

impl SystemHost {
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }
}

impl Host for SystemHost {
    fn operating_system(&self) -> Os {
        Os::current()
    }

    fn home(&self) -> &Path {
        &self.home
    }

    fn root(&self) -> Option<PathBuf> {
        cfg!(unix).then(|| PathBuf::from("/"))
    }

    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|value| !value.is_empty())
    }

    fn is_set(&self, name: &str) -> bool {
        std::env::var_os(name).is_some()
    }

    fn find_program(&self, name: &str) -> Option<PathBuf> {
        let path = std::env::var_os(PROGRAM_SEARCH_PATH)?;

        program_search_directories(&path)
            .iter()
            .flat_map(|directory| program_candidates(directory, name))
            .find(|candidate| is_executable(candidate))
    }

    fn processes(&self) -> Option<Vec<Process>> {
        let refresh = ProcessRefreshKind::nothing()
            .with_user(UpdateKind::Always)
            .with_cmd(UpdateKind::Always)
            .without_tasks();

        let system = System::new_with_specifics(RefreshKind::nothing().with_processes(refresh));
        let user = system
            .process(sysinfo::get_current_pid().ok()?)?
            .user_id()?;

        let processes = system
            .processes()
            .values()
            .filter(|process| process.user_id() == Some(user))
            .map(|process| Process {
                name: bare_name(&process.name().to_string_lossy()),
                command_line: process
                    .cmd()
                    .iter()
                    .map(|argument| argument.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" "),
            })
            .collect();

        Some(processes)
    }

    fn run(&self, argv: &[String], timeout: Duration) -> Result<String, ToolError> {
        run_with_deadline(argv, timeout)
    }

    fn validate_sudo(&self) -> Result<(), ToolError> {
        let [program, flag] = SUDO_VALIDATE;
        let status = Command::new(program)
            .arg(flag)
            .status()
            .map_err(|error| ToolError::Start(error.to_string()))?;

        if status.success() {
            return Ok(());
        }

        Err(ToolError::Status(status.to_string()))
    }

    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

/// The folders a launch searches for a bare program name, in its order. On
/// Windows it looks beside the running executable first and skips an empty
/// `PATH` entry. Its system folders are left out: a stock `PATH` lists them.
///  https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/sys/process/windows.rs#L544-L600
fn program_search_directories(path: &OsStr) -> Vec<PathBuf> {
    let entries = std::env::split_paths(path);

    if !cfg!(windows) {
        return entries.collect();
    }

    let beside = std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(Path::to_path_buf));

    beside
        .into_iter()
        .chain(entries.filter(|entry| !entry.as_os_str().is_empty()))
        .collect()
}

fn program_candidates(directory: &Path, name: &str) -> Vec<PathBuf> {
    if cfg!(windows) {
        return vec![directory.join(format!("{name}.exe")), directory.join(name)];
    }

    vec![directory.join(name)]
}

fn is_executable(candidate: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(candidate) else {
        return false;
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }

    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

/// Windows names a process after its executable, `.exe` included.
fn bare_name(name: &str) -> String {
    let stem_length = name.len().saturating_sub(WINDOWS_EXECUTABLE.len());
    let has_exe = stem_length > 0
        && name
            .get(stem_length..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(WINDOWS_EXECUTABLE));

    if has_exe {
        return name[..stem_length].to_owned();
    }

    name.to_owned()
}

fn run_with_deadline(argv: &[String], timeout: Duration) -> Result<String, ToolError> {
    let Some((program, arguments)) = argv.split_first() else {
        return Err(ToolError::Empty);
    };

    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| ToolError::Start(error.to_string()))?;

    let Some(mut stdout) = child.stdout.take() else {
        return Err(ToolError::Start(String::from("no standard output pipe")));
    };

    // Reading on a thread keeps a tool that fills the pipe buffer from
    //  blocking on write while we wait for it to exit.
    //  https://doc.rust-lang.org/std/process/struct.Child.html#method.wait
    let reader = std::thread::spawn(move || {
        let mut output = Vec::new();

        stdout.read_to_end(&mut output).map(|_| output)
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| ToolError::Start(error.to_string()))?
        {
            break status;
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ToolError::Timeout(timeout));
        }

        std::thread::sleep(POLL_INTERVAL);
    };

    let output = reader
        .join()
        .map_err(|_| ToolError::Start(String::from("the output reader panicked")))?
        .map_err(|error| ToolError::Start(error.to_string()))?;

    if !status.success() {
        return Err(ToolError::Status(status.to_string()));
    }

    String::from_utf8(output).map_err(|_| ToolError::Encoding)
}

#[cfg(test)]
mod tests {
    use super::bare_name;

    #[cfg(target_os = "linux")]
    #[test]
    fn lists_only_the_current_users_processes() {
        use super::{Host, SystemHost};
        use std::os::unix::fs::MetadataExt;
        use std::path::PathBuf;

        let owner = |path: &str| std::fs::metadata(path).ok().map(|metadata| metadata.uid());
        let processes = SystemHost::new(PathBuf::from("/"))
            .processes()
            .unwrap_or_default();

        let lists_kernel_thread = processes.iter().any(|process| process.name == "kthreadd");

        assert!(owner("/proc/2") == owner("/proc/self") || !lists_kernel_thread);
    }

    #[test]
    fn drops_exe_from_a_windows_process_name() {
        assert_eq!(bare_name("cargo.exe"), "cargo");
        assert_eq!(bare_name("Cargo.EXE"), "Cargo");
        assert_eq!(bare_name("cargo"), "cargo");
        assert_eq!(bare_name(".exe"), ".exe");
    }
}
