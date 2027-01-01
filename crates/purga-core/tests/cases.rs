//! Runs every case file in `tests/cases/`: one file a built-in definition,
//! named after its id, holding what the definition must keep (its tags, and
//! each target's risk, owners, commands and whether it runs through `sudo`)
//! and fixture homes with what a scan of each must offer.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use common::{DAY, FakeHost, home, write};
use purga_core::definitions::{self, Definition, Os, Owner};
use purga_core::detect::{self, ScanReport};
use purga_core::host::{Process, ToolError};
use purga_core::model::{Action, Risk};
use purga_core::validator::{CommandPolicy, Validator};
use serde::Deserialize;
use serde_json::Value;

const HOME: &str = "{home}";

const ROOT: &str = "{root}";

/// One block on common filesystems, so a root file measures the same on
/// every system.
const ROOT_FILE_BYTES: usize = 4096;

/// `../` once for each folder of the current directory, so a relative path
/// starting with it leads to the root.
const UP_TO_ROOT: &str = "{up_to_root}";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    pins: Pins,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    tags: Vec<String>,
    targets: BTreeMap<String, TargetPins>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetPins {
    risk: Risk,
    #[serde(default)]
    owners: Vec<Owner>,
    #[serde(default)]
    commands: Vec<String>,
    #[serde(default)]
    elevate: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    #[serde(default)]
    unix_only: bool,
    /// Each system the scan runs as, on the same files.
    systems: Vec<Os>,
    /// How many days after the files were written the scan runs.
    #[serde(default)]
    days_later: u32,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    programs: Vec<String>,
    #[serde(default)]
    processes: Vec<RunningProcess>,
    /// Files under the home, each written with one byte.
    #[serde(default)]
    files: Vec<String>,
    /// Files under a root folder beside the home, each `ROOT_FILE_BYTES`
    /// long; the scan runs with that root only when there is one.
    #[serde(default)]
    root_files: Vec<String>,
    /// Links under the home, each to the target written after it.
    #[serde(default)]
    links: BTreeMap<String, String>,
    #[serde(default)]
    tools: Vec<Tool>,
    #[serde(default)]
    offered: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    held: BTreeMap<String, Vec<Value>>,
    #[serde(default)]
    sizes: BTreeMap<String, Vec<Option<u64>>>,
    /// Each process, running alone beside `processes`, leaves every target
    /// under `offered` offering nothing.
    #[serde(default)]
    held_while: Vec<RunningProcess>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunningProcess {
    name: String,
    command_line: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tool {
    argv: Vec<String>,
    stdout: Option<String>,
    /// The tool exits with this status message instead of printing.
    error: Option<String>,
}

fn cases_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases")
}

#[test]
fn every_definition_keeps_what_its_case_file_pins_and_offers_what_it_expects()
-> Result<(), Box<dyn Error>> {
    let mut failures: Vec<String> = Vec::new();
    let built_in = definitions::built_in_definitions();

    for definition in &built_in {
        let path = cases_folder().join(format!("{}.yaml", definition.id));
        if !path.exists() {
            continue;
        }

        let file: CaseFile = serde_saphyr::from_str(&fs::read_to_string(&path)?)
            .map_err(|error| format!("{}: {error}", path.display()))?;

        check_pins(definition, &file.pins, &mut failures);

        let checked: Vec<(&String, Os)> = file
            .cases
            .iter()
            .flat_map(|case| {
                expecting(&case.offered)
                    .chain(expecting(&case.sizes))
                    .chain(expecting(&case.held))
                    .flat_map(|target| case.systems.iter().map(move |system| (target, *system)))
            })
            .collect();

        let unchecked = definition
            .targets
            .iter()
            .flat_map(|target| target.os.iter().map(move |system| (&target.id, *system)))
            .filter(|pair| !checked.contains(pair));

        for (target, system) in unchecked {
            failures.push(format!(
                "{}: no case checks {target} on {system:?}",
                definition.id
            ));
        }

        for (number, case) in file.cases.iter().enumerate() {
            let expected = case
                .offered
                .keys()
                .chain(case.sizes.keys())
                .chain(case.held.keys());

            for target in expected.filter(|target| !file.pins.targets.contains_key(*target)) {
                failures.push(format!(
                    "{} \"{}\": {target} is not a target of the definition",
                    definition.id, case.name
                ));
            }

            for problem in checks_nothing(case) {
                failures.push(format!("{} \"{}\" {problem}", definition.id, case.name));
            }

            if case.unix_only && cfg!(not(unix)) {
                continue;
            }

            for problem in run_everywhere(&definition.id, number, case)? {
                failures.push(format!("{} \"{}\" {problem}", definition.id, case.name));
            }
        }
    }

    assert!(failures.is_empty(), "\n{}", failures.join("\n"));

    Ok(())
}

#[test]
fn every_definition_has_a_case_file() -> Result<(), Box<dyn Error>> {
    let mut problems: Vec<String> = Vec::new();
    let mut known: BTreeSet<String> = BTreeSet::new();

    for definition in definitions::built_in_definitions() {
        let has_case = cases_folder()
            .join(format!("{}.yaml", definition.id))
            .exists();

        if !has_case {
            problems.push(format!("{}: has no case file", definition.id));
        }

        known.insert(definition.id);
    }

    for entry in fs::read_dir(cases_folder())? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let definition_id = name.trim_end_matches(".yaml");
        if !known.contains(definition_id) {
            problems.push(format!("{name}: no built-in definition has this id"));
        }
    }

    assert!(problems.is_empty(), "\n{}", problems.join("\n"));

    Ok(())
}

fn expecting<Expected>(entries: &BTreeMap<String, Vec<Expected>>) -> impl Iterator<Item = &String> {
    entries
        .iter()
        .filter(|(_, expected)| !expected.is_empty())
        .map(|(target, _)| target)
}

fn check_pins(definition: &Definition, pins: &Pins, failures: &mut Vec<String>) {
    if definition.tags != pins.tags {
        failures.push(format!(
            "{}: tags are {:?}, the case file pins {:?}",
            definition.id, definition.tags, pins.tags
        ));
    }

    let actual: BTreeMap<String, TargetPins> = definition
        .targets
        .iter()
        .map(|target| {
            let pins = TargetPins {
                risk: target.risk,
                owners: target.owners.clone(),
                commands: target
                    .commands()
                    .iter()
                    .map(|command| format!("{:?} {}", command.role, command.argv.join(" ")))
                    .collect(),
                elevate: target.elevate,
            };

            (target.id.clone(), pins)
        })
        .collect();

    if actual != pins.targets {
        failures.push(format!(
            "{}: targets are\n{actual:#?}\nthe case file pins\n{:#?}",
            definition.id, pins.targets
        ));
    }
}

fn checks_nothing(case: &Case) -> Vec<&'static str> {
    let mut problems = Vec::new();
    if case.systems.is_empty() {
        problems.push("names no system under `systems`, so it never runs");
    }

    if case.offered.is_empty() && case.sizes.is_empty() && case.held.is_empty() {
        problems.push("expects nothing under `offered`, `sizes` or `held`");
    }

    problems
}

fn run_everywhere(id: &str, number: usize, case: &Case) -> Result<Vec<String>, Box<dyn Error>> {
    let mut problems = Vec::new();
    for system in &case.systems {
        let home = home(&format!("case-{id}-{number}-{system:?}"))?;
        let found = run(id, case, *system, &home)?;

        problems.extend(
            found
                .iter()
                .map(|problem| format!("on {system:?}: {problem}")),
        );
    }

    Ok(problems)
}

fn run(id: &str, case: &Case, system: Os, home: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let fill = |text: &str| fill(text, home);

    for file in &case.files {
        write(&home.join(file), "x")?;
    }

    for (link, target) in &case.links {
        make_link(&fill(target), &home.join(link))?;
    }

    let mut host = FakeHost::new(home);
    host.operating_system = system;

    for file in &case.root_files {
        write(&root(home).join(file), &"x".repeat(ROOT_FILE_BYTES))?;
    }

    if !case.root_files.is_empty() {
        host.root = Some(root(home));
    }
    host.now = SystemTime::now() + case.days_later * DAY;

    for program in &case.programs {
        host = host.with_program(program);
    }

    for tool in &case.tools {
        let argv: Vec<&str> = tool.argv.iter().map(String::as_str).collect();
        let output = match (&tool.stdout, &tool.error) {
            (Some(stdout), None) => Ok(fill(stdout)),
            (None, Some(error)) => Err(ToolError::Status(error.clone())),
            _ => return Err(format!("{:?}: give `stdout` or `error`", tool.argv).into()),
        };

        host = host.with_tool(&argv, output.as_deref().map_err(Clone::clone));
    }

    host.env.extend(
        case.env
            .iter()
            .map(|(name, value)| (name.clone(), fill(value))),
    );

    let running = |process: &RunningProcess| Process {
        name: process.name.clone(),
        command_line: fill(&process.command_line),
    };

    host.processes = Some(case.processes.iter().map(running).collect());

    let mut problems = compare(id, case, &scan(&host), home);

    for program in &case.programs {
        if case
            .tools
            .iter()
            .any(|tool| tool.argv.first() == Some(program))
        {
            problems.push(format!(
                "`{program}` under `programs` is installed by `tools` already"
            ));
        }
    }

    let proves_nothing = case.offered.is_empty() || case.offered.values().any(Vec::is_empty);
    if !case.held_while.is_empty() && proves_nothing {
        problems.push("`held_while` needs every target under `offered` to offer something".into());
    }

    for holder in &case.held_while {
        host.processes = Some(case.processes.iter().chain([holder]).map(running).collect());

        let shown = if holder.command_line.is_empty() {
            &holder.name
        } else {
            &holder.command_line
        };

        let report = scan(&host);
        for target in case.offered.keys() {
            let offered = report
                .entities
                .iter()
                .flat_map(|entity| &entity.targets)
                .flat_map(|target| &target.items)
                .filter(|item| item.entity_id == id && &item.target_id == target)
                .count();

            if offered > 0 {
                problems.push(format!(
                    "while `{shown}` runs, {target} offers {offered} item(s), expected none"
                ));
            }
        }
    }

    Ok(problems)
}

fn scan(host: &FakeHost) -> ScanReport {
    let catalog = definitions::load(definitions::built_in_sources(), &CommandPolicy::built_in());

    detect::scan(&catalog, host, &Validator::for_host(host))
}

fn compare(id: &str, case: &Case, report: &ScanReport, home: &Path) -> Vec<String> {
    let unfill = |text: &str| unfill(text, home);
    let items = || {
        report
            .entities
            .iter()
            .flat_map(|entity| &entity.targets)
            .flat_map(|target| &target.items)
            .filter(move |item| item.entity_id == id)
    };

    let mut problems: Vec<String> = Vec::new();

    for (target, expected) in &case.offered {
        let mut actual: Vec<String> = items()
            .filter(|item| &item.target_id == target)
            .map(|item| match &item.action {
                Action::Delete { path } => unfill(&path.display().to_string()),
                Action::RunTool { argv } => format!("run {}", argv.join(" ")),
            })
            .collect();

        let mut expected = expected.clone();
        actual.sort();
        expected.sort();

        if actual != expected {
            problems.push(format!("{target} offers {actual:?}, expected {expected:?}"));
        }
    }

    for (target, expected) in &case.sizes {
        let actual: Vec<Option<u64>> = items()
            .filter(|item| &item.target_id == target)
            .map(|item| item.size_bytes)
            .collect();

        if &actual != expected {
            problems.push(format!("{target} sizes {actual:?}, expected {expected:?}"));
        }
    }

    for (target, expected) in &case.held {
        let actual: Vec<Value> = report
            .not_cleaned
            .iter()
            .filter(|held| held.entity_id == id && &held.target_id == target)
            .filter_map(|held| serde_json::to_string(&held.reason).ok())
            .filter_map(|json| serde_json::from_str(&unfill(&json)).ok())
            .collect();

        if &actual != expected {
            problems.push(format!(
                "{target} holds back {actual:?}, expected {expected:?}"
            ));
        }
    }

    problems
}

fn fill(text: &str, home: &Path) -> String {
    let up_to_root = std::env::current_dir()
        .map(|folder| "../".repeat(folder.components().count()))
        .unwrap_or_default();

    text.replace(UP_TO_ROOT, &up_to_root)
        .replace(HOME, &home.display().to_string())
        .replace(ROOT, &root(home).display().to_string())
}

fn root(home: &Path) -> PathBuf {
    home.with_file_name("root")
}

/// Puts `{home}` and `{root}` back and writes every separator as `/`, so one case file
/// reads the same on every system.
fn unfill(text: &str, home: &Path) -> String {
    let mut text = text.to_owned();
    for (folder, token) in [(home.to_path_buf(), HOME), (root(home), ROOT)] {
        let folder = folder.display().to_string();

        text = text
            .replace(&folder, token)
            .replace(&folder.replace('\\', "\\\\"), token);
    }

    if cfg!(windows) {
        return text.replace("\\\\", "/").replace('\\', "/");
    }

    text
}

#[cfg(unix)]
fn make_link(target: &str, link: &Path) -> std::io::Result<()> {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent)?;
    }

    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn make_link(_target: &str, link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other(format!(
        "{}: a case with links sets `unix_only`",
        link.display()
    )))
}
