//! A fake host and fixture trees shared by the scan and apply tests.

// Every test binary compiles this module and uses a different part of it.
//  https://doc.rust-lang.org/book/ch11-03-test-organization.html#submodules-in-integration-tests
#![allow(dead_code, reason = "each test binary uses a different part")]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use purga_core::definitions::{self, Catalog, Layer, Origin, Os, Source};
use purga_core::host::{Host, Process, ToolError};
use purga_core::model::Action;
use purga_core::validator::CommandPolicy;

pub type TestResult = Result<(), Box<dyn Error>>;

pub const DAY: Duration = Duration::from_secs(86_400);

/// The variable naming a file `home` writes when another run holds the
/// fixtures, just before it waits for them.
pub const WAITING: &str = "PURGA_TEST_FIXTURE_WAITING";

pub struct FakeHost {
    pub operating_system: Os,
    pub home: PathBuf,
    pub root: Option<PathBuf>,
    pub env: HashMap<String, String>,
    pub programs: HashMap<String, PathBuf>,
    pub processes: Option<Vec<Process>>,
    /// Programs that start after the scan: every later `processes` call
    /// lists them too.
    pub started: RefCell<Vec<Process>>,
    /// What each tool prints; a test may change it after the scan.
    pub tools: RefCell<HashMap<Vec<String>, Result<String, ToolError>>>,
    pub now: SystemTime,
    /// Every argv `run` was called with, in order.
    pub runs: RefCell<Vec<Vec<String>>>,
    /// What `validate_sudo` answers, and how often it asked.
    pub sudo: Result<(), ToolError>,
    pub sudo_prompts: Cell<u32>,
}

impl FakeHost {
    pub fn new(home: &Path) -> Self {
        Self {
            operating_system: Os::Linux,
            home: home.to_path_buf(),
            root: None,
            env: HashMap::from([(String::from("PATH"), String::from("bin"))]),
            programs: HashMap::new(),
            processes: Some(Vec::new()),
            started: RefCell::new(Vec::new()),
            tools: RefCell::new(HashMap::new()),
            now: SystemTime::now() + 30 * DAY,
            runs: RefCell::new(Vec::new()),
            sudo: Ok(()),
            sudo_prompts: Cell::new(0),
        }
    }

    pub fn with_program(mut self, name: &str) -> Self {
        self.programs
            .insert(name.to_owned(), self.home.join("bin").join(name));

        self
    }

    /// A host that runs a tool has its program installed.
    pub fn with_tool(self, argv: &[&str], output: Result<&str, ToolError>) -> Self {
        let mut host = match argv.first() {
            Some(program) => self.with_program(program),
            None => self,
        };

        host.tools
            .get_mut()
            .insert(strings(argv), output.map(str::to_owned));

        host
    }
}

impl Host for FakeHost {
    fn operating_system(&self) -> Os {
        self.operating_system
    }

    fn home(&self) -> &Path {
        &self.home
    }

    fn root(&self) -> Option<PathBuf> {
        self.root.clone()
    }

    fn env(&self, name: &str) -> Option<String> {
        self.env
            .get(name)
            .filter(|value| !value.is_empty())
            .cloned()
    }

    fn is_set(&self, name: &str) -> bool {
        self.env.contains_key(name)
    }

    fn find_program(&self, name: &str) -> Option<PathBuf> {
        self.programs.get(name).cloned()
    }

    fn processes(&self) -> Option<Vec<Process>> {
        let mut processes = self.processes.clone()?;
        processes.extend(self.started.borrow().iter().cloned());

        Some(processes)
    }

    fn run(&self, argv: &[String], _timeout: Duration) -> Result<String, ToolError> {
        self.runs.borrow_mut().push(argv.to_vec());

        self.tools
            .borrow()
            .get(argv)
            .cloned()
            .unwrap_or_else(|| Err(ToolError::Start(String::from("not faked"))))
    }

    fn validate_sudo(&self) -> Result<(), ToolError> {
        self.sudo_prompts.set(self.sudo_prompts.get() + 1);

        self.sudo.clone()
    }

    fn now(&self) -> SystemTime {
        self.now
    }
}

pub fn strings(arguments: &[&str]) -> Vec<String> {
    arguments
        .iter()
        .map(|argument| (*argument).to_owned())
        .collect()
}

/// `argv` as a YAML flow list, so a test definition and the fake host share
/// one spelling of a tool command.
pub fn yaml_list(argv: &[&str]) -> String {
    let items: Vec<String> = argv
        .iter()
        .map(|argument| format!("{argument:?}"))
        .collect();

    format!("[{}]", items.join(", "))
}

pub fn delete(path: PathBuf) -> Action {
    Action::Delete { path }
}

/// A fresh home directory for one test, under Cargo's per-target scratch
/// directory and the test binary's name.
pub fn home(test: &str) -> Result<PathBuf, Box<dyn Error>> {
    let binary = Path::new(env!("CARGO_TARGET_TMPDIR")).join(env!("CARGO_CRATE_NAME"));
    hold(&binary)?;

    let root = binary.join(test);

    if root.exists() {
        #[cfg(unix)]
        unlock(&root)?;

        fs::remove_dir_all(&root)?;
    }

    let home = root.join("home");
    fs::create_dir_all(&home)?;

    Ok(home)
}

/// Locks the test binary's folder for the rest of this process, since two
/// runs of one test binary share it and the second would remove the fixtures
/// the first is using. One lock a binary, so two runs never each hold a lock
/// the other waits for.
fn hold(binary: &Path) -> std::io::Result<()> {
    static HELD: Mutex<Option<File>> = Mutex::new(None);

    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    if held.is_some() {
        return Ok(());
    }

    let mut lock_path = binary.as_os_str().to_owned();
    lock_path.push(".lock");

    if let Some(parent) = binary.parent() {
        fs::create_dir_all(parent)?;
    }

    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)?;

    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            if let Some(waiting) = std::env::var_os(WAITING) {
                fs::write(waiting, "")?;
            }

            lock.lock()?;
        }
        Err(TryLockError::Error(error)) => return Err(error),
    }

    *held = Some(lock);

    Ok(())
}

/// Opens every folder under `path` again, since a run stopped while a test
/// held one at mode `000` leaves it locked for the next run.
#[cfg(unix)]
fn unlock(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    if !fs::symlink_metadata(path)?.is_dir() {
        return Ok(());
    }

    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    for entry in fs::read_dir(path)? {
        unlock(&entry?.path())?;
    }

    Ok(())
}

pub fn write(path: &Path, contents: &str) -> TestResult {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    fs::write(path, contents)?;

    Ok(())
}

/// A catalog of one user definition that must load without problems.
pub fn catalog(yaml: &str) -> Catalog {
    catalog_of(&[yaml])
}

/// A catalog of user definitions, one file each, that must load without
/// problems.
pub fn catalog_of(texts: &[&str]) -> Catalog {
    let sources = texts
        .iter()
        .map(|text| Source {
            origin: Origin {
                layer: Layer::User,
                file: String::from("sample.yaml"),
            },
            text: (*text).to_owned(),
        })
        .collect();

    let catalog = definitions::load(sources, &CommandPolicy::built_in());

    assert_eq!(catalog.problems, Vec::new());

    catalog
}

/// One `sample` definition with one `cache` target, written as YAML; an
/// empty field leaves its key out, so a test can drop a required one, and a
/// value starting with a newline is a block under its key.
pub struct Sample<'text> {
    pub schema: &'text str,
    pub id: &'text str,
    pub name: &'text str,
    pub tags: &'text str,
    pub detect: &'text str,
    pub target_id: &'text str,
    pub description: &'text str,
    pub risk: &'text str,
    pub os: &'text str,
    pub elevate: bool,
    pub select: &'text str,
    pub clean: &'text str,
    /// More keys of the target, each line indented under it.
    pub extra: &'text str,
}

impl Default for Sample<'_> {
    fn default() -> Self {
        Self {
            schema: "1",
            id: "sample",
            name: "Sample",
            tags: "",
            detect: "always",
            target_id: "cache",
            description: "Files the sample tool downloads again.",
            risk: "safe",
            os: "[linux]",
            elevate: false,
            select: r#"{ path: "{cache}/sample" }"#,
            clean: "delete",
            extra: "",
        }
    }
}

impl Sample<'_> {
    pub fn yaml(&self) -> String {
        format!("{}targets:\n{}", self.header(), self.target())
    }

    /// Every key above `targets`.
    pub fn header(&self) -> String {
        keys(
            "",
            &[
                ("schema", self.schema),
                ("id", self.id),
                ("kind", "toolchain"),
                ("name", self.name),
                ("tags", self.tags),
                ("detect", self.detect),
            ],
        )
    }

    /// The one item of the `targets` list.
    pub fn target(&self) -> String {
        let elevate = if self.elevate { "true" } else { "" };
        let keys = keys(
            "    ",
            &[
                ("label", "Sample cache"),
                ("description", self.description),
                ("risk", self.risk),
                ("os", self.os),
                ("elevate", elevate),
                ("select", self.select),
                ("clean", self.clean),
            ],
        );

        format!("  - id: {}\n{keys}{}", self.target_id, self.extra)
    }
}

fn keys(indent: &str, pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| {
            let separator = if value.starts_with('\n') { "" } else { " " };

            format!("{indent}{key}:{separator}{value}\n")
        })
        .collect()
}
