//! The command line: `scan`, `apply`, `clean`, `lint` and `config`, or the interactive
//! tree with no command. [`run`] takes the host and the output streams, so
//! tests drive it without the machine.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use clap::{Parser, Subcommand};

use purga_core::apply::{self, ApplyError, ApplyReport, Mode, Outcome, Plan};
use purga_core::definitions::{self, Catalog, Layer, LoadProblem, Origin, Source};
use purga_core::detect::{self, Reason, ScanReport, TargetReport};

use purga_core::host::Host;
use purga_core::model::{Risk, SelectedItem, Selection};
use purga_core::places::Places;
use purga_core::validator::Validator;

use crate::format::{count, is_problem, outcome_line, total_size};

pub const SUCCESS: u8 = 0;
/// Something was refused, failed or is invalid.
pub const FAILURE: u8 = 1;
/// The command line itself is wrong, or `clean` ran without `--yes` with
/// anything to clean.
pub const USAGE: u8 = 2;

#[derive(Debug, Parser)]
#[command(
    name = "purga",
    version,
    about = "Safe, declarative disk cleanup; with no command, the interactive tree",
    after_help = concat!("Docs: ", env!("CARGO_PKG_HOMEPAGE")),
    help_expected = true
)]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show what every detected entity would clean; changes nothing.
    Scan {
        /// Print the scan report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Apply a selection file; only items a fresh scan still offers are cleaned.
    Apply {
        /// The JSON file naming the items to clean.
        selection: PathBuf,
        /// Run every check and print the plan; change and log nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Clean the safe and risky targets of the named entities or tags, for timers and scripts.
    Clean {
        /// Clean for real; without it, print the plan and exit with 2 when there is anything to clean.
        #[arg(long)]
        yes: bool,
        /// Entity ids or tags.
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Check definition files; with none given, every layer.
    Lint {
        /// Definition files to check.
        files: Vec<PathBuf>,
    },
    /// Print the built-in `config.yaml` with the default keys and layouts.
    Config,
}

pub struct Console<'out> {
    pub stdout: &'out mut dyn Write,
    pub stderr: &'out mut dyn Write,
}

/// Whether the command needs a usable home directory.
pub fn reads_home(arguments: &[OsString]) -> bool {
    Arguments::try_parse_from(arguments).is_ok_and(|parsed| match parsed.command {
        Some(Command::Config) => false,
        Some(Command::Lint { files }) => files.is_empty(),
        _ => true,
    })
}

/// What `main` does after [`run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Exit(u8),
    /// No command was given: open the tree.
    Tree,
}

/// Parse `arguments` (the program name first) and run the command.
pub fn run(arguments: Vec<OsString>, host: &dyn Host, console: &mut Console) -> Run {
    let parsed = match Arguments::try_parse_from(arguments) {
        Ok(parsed) => parsed,
        Err(error) => return Run::Exit(usage_error(&error, console)),
    };

    let Some(command) = parsed.command else {
        return Run::Tree;
    };

    let context = Context { host };
    let result = match command {
        Command::Scan { json } => context.scan(json, console),
        Command::Apply { selection, dry_run } => context.apply(&selection, dry_run, console),
        Command::Clean { yes, names } => context.clean(yes, &names, console),
        Command::Lint { files } => context.lint(&files, console),
        Command::Config => console
            .stdout
            .write_all(crate::tui::keys::BUILT_IN.as_bytes())
            .map(|()| SUCCESS)
            .map_err(CliError::from),
    };

    Run::Exit(result.unwrap_or_else(|error| {
        // Nothing is left to report to when standard error is gone too.
        let _ = writeln!(console.stderr, "purga: {error}");

        FAILURE
    }))
}

fn usage_error(error: &clap::Error, console: &mut Console) -> u8 {
    let stream = if error.use_stderr() {
        &mut *console.stderr
    } else {
        &mut *console.stdout
    };

    if write!(stream, "{}", error.render()).is_err() {
        return FAILURE;
    }

    u8::try_from(error.exit_code()).unwrap_or(USAGE)
}

#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error("cannot write the output: {0}")]
    Output(#[from] io::Error),
    #[error("cannot read the selection `{path}`: {message}")]
    Selection { path: String, message: String },
    #[error(transparent)]
    Apply(ApplyError),
    #[error("asking for the administrator password failed, nothing was changed: {0}")]
    Sudo(String),
}

struct Context<'run> {
    host: &'run dyn Host,
}

impl Context<'_> {
    fn scan(&self, json: bool, console: &mut Console) -> Result<u8, CliError> {
        let catalog = self.catalog(console)?;
        let report = detect::scan(&catalog, self.host, &self.validator());

        if json {
            serde_json::to_writer_pretty(&mut *console.stdout, &report).map_err(io::Error::from)?;
            writeln!(console.stdout)?;
            return Ok(SUCCESS);
        }

        print_scan(&report, console.stdout)?;

        Ok(SUCCESS)
    }

    fn apply(
        &self,
        selection_path: &std::path::Path,
        dry_run: bool,
        console: &mut Console,
    ) -> Result<u8, CliError> {
        let selection_error = |message: String| CliError::Selection {
            path: selection_path.display().to_string(),
            message,
        };

        let text = fs::read_to_string(selection_path)
            .map_err(|error| selection_error(error.to_string()))?;

        let selection: Selection =
            serde_json::from_str(&text).map_err(|error| selection_error(error.to_string()))?;

        let mode = if dry_run { Mode::DryRun } else { Mode::Apply };
        let catalog = self.catalog(console)?;
        let plan = apply::plan(&selection, &catalog, self.host).map_err(CliError::Apply)?;

        self.run_plan(&plan, mode, console)
    }

    fn run_plan(&self, plan: &Plan<'_>, mode: Mode, console: &mut Console) -> Result<u8, CliError> {
        if mode == Mode::Apply && plan.needs_elevation() {
            self.host
                .validate_sudo()
                .map_err(|error| CliError::Sudo(error.to_string()))?;
        }

        finish(plan.run(mode), console)
    }

    fn clean(&self, yes: bool, names: &[String], console: &mut Console) -> Result<u8, CliError> {
        let catalog = self.catalog(console)?;

        let unknown: Vec<&String> = names
            .iter()
            .filter(|name| !is_known(&catalog, name))
            .collect();

        if !unknown.is_empty() {
            for name in unknown {
                writeln!(
                    console.stderr,
                    "purga: no definition has the id or tag `{name}`"
                )?;
            }

            return Ok(USAGE);
        }

        let report = detect::scan(&catalog, self.host, &self.validator());
        let Headless {
            selection,
            is_tool_missing,
        } = headless_selection(&report, names, console.stderr)?;

        let skipped = if is_tool_missing { FAILURE } else { SUCCESS };
        if selection.items.is_empty() {
            writeln!(console.stdout, "nothing to clean")?;
            return Ok(skipped);
        }

        let plan = apply::plan(&selection, &catalog, self.host).map_err(CliError::Apply)?;
        if yes {
            return Ok(self.run_plan(&plan, Mode::Apply, console)?.max(skipped));
        }

        let report = plan.run(Mode::DryRun).map_err(CliError::Apply)?;
        let code = print_outcomes(&report, console.stdout)?;

        if !report
            .outcomes
            .iter()
            .any(|item| item.outcome == Outcome::Planned)
        {
            return Ok(code);
        }

        writeln!(
            console.stderr,
            "purga: nothing changed; pass `--yes` to clean"
        )?;

        Ok(USAGE)
    }

    fn lint(&self, files: &[PathBuf], console: &mut Console) -> Result<u8, CliError> {
        let catalog = if files.is_empty() {
            load_catalog(self.host)
        } else {
            load_files(files)
        };

        for problem in &catalog.problems {
            writeln!(console.stdout, "{problem}")?;
        }

        writeln!(
            console.stdout,
            "{}, {}",
            count(catalog.definitions.len(), "definition"),
            count(catalog.problems.len(), "problem")
        )?;

        if catalog.problems.is_empty() {
            return Ok(SUCCESS);
        }

        Ok(FAILURE)
    }

    fn validator(&self) -> Validator {
        Validator::for_host(self.host)
    }

    /// Every layer, its problems reported as warnings; a bad file is skipped.
    fn catalog(&self, console: &mut Console) -> Result<Catalog, CliError> {
        let catalog = load_catalog(self.host);
        for problem in &catalog.problems {
            writeln!(console.stderr, "warning: {problem}")?;
        }

        Ok(catalog)
    }
}

/// The built-in definitions and the user layer in `purga`'s config
/// directory; a bad file is a problem in the catalog, never a stop.
pub fn load_catalog(host: &dyn Host) -> Catalog {
    definitions::load_installed(&Places::for_host(host).config)
}

/// The named files as one user layer.
fn load_files(files: &[PathBuf]) -> Catalog {
    let mut sources = Vec::new();
    let mut problems = Vec::new();

    for file in files {
        let origin = Origin {
            layer: Layer::User,
            file: file.display().to_string(),
        };

        match fs::read_to_string(file) {
            Ok(text) => sources.push(Source { origin, text }),
            Err(error) => problems.push(LoadProblem::Read {
                origin,
                message: error.to_string(),
            }),
        }
    }

    definitions::load_with_problems(sources, problems)
}

fn is_known(catalog: &Catalog, name: &str) -> bool {
    catalog.definitions.iter().any(|loaded| {
        loaded.definition.id == name || loaded.definition.tags.iter().any(|tag| tag == name)
    })
}

/// What headless `clean` runs, and whether a named target waits on a
/// missing tool, which no later run fixes by itself.
struct Headless {
    selection: Selection,
    is_tool_missing: bool,
}

/// Every item of the named entities' targets, except unsafe and protected
/// ones, which are checked in the `purga` tree or a selection file for `apply`.
fn headless_selection(
    report: &ScanReport,
    names: &[String],
    stderr: &mut dyn Write,
) -> io::Result<Headless> {
    let names: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let mut items = Vec::new();
    let mut is_tool_missing = false;

    let entities = report.entities.iter().filter(|entity| {
        names.contains(entity.id.as_str())
            || entity.tags.iter().any(|tag| names.contains(tag.as_str()))
    });

    for entity in entities {
        for target in &entity.targets {
            let is_checked_by_hand = matches!(target.risk, Risk::Unsafe | Risk::Protected);
            let held_back = report.not_cleaned.iter().find(|held| {
                held.item.is_none() && held.entity_id == entity.id && held.target_id == target.id
            });

            if let Some(held) = held_back {
                writeln!(
                    stderr,
                    "skipped {}/{}: {}",
                    entity.id, target.id, held.reason
                )?;

                is_tool_missing |=
                    !is_checked_by_hand && matches!(held.reason, Reason::ToolMissing { .. });

                continue;
            }

            if is_checked_by_hand {
                writeln!(
                    stderr,
                    "skipped {}/{}: {}, check it in `purga`, or use a selection file for `purga apply`",
                    entity.id,
                    target.id,
                    target.risk.name()
                )?;

                continue;
            }

            items.extend(target.items.iter().map(|item| SelectedItem {
                entity_id: entity.id.clone(),
                target_id: target.id.clone(),
                action: item.action.clone(),
            }));
        }
    }

    Ok(Headless {
        selection: Selection {
            schema: definitions::SCHEMA_VERSION,
            items,
            protected_overrides: Vec::new(),
        },
        is_tool_missing,
    })
}

fn finish(result: Result<ApplyReport, ApplyError>, console: &mut Console) -> Result<u8, CliError> {
    if let Err(ApplyError::Log { report, .. }) = &result {
        print_outcomes(report, console.stdout)?;
    }

    match result {
        Ok(report) => print_outcomes(&report, console.stdout),
        Err(error) => Err(CliError::Apply(error)),
    }
}

fn print_scan(report: &ScanReport, stdout: &mut dyn Write) -> Result<(), CliError> {
    let targets: Vec<(&str, &TargetReport)> = report
        .entities
        .iter()
        .flat_map(|entity| {
            entity
                .targets
                .iter()
                .map(|target| (entity.id.as_str(), target))
        })
        .filter(|(_, target)| !target.items.is_empty())
        .collect();

    if targets.is_empty() {
        writeln!(stdout, "nothing to clean")?;
    }

    for (entity_id, target) in targets {
        let sizes: Vec<Option<u64>> = target.items.iter().map(|item| item.size_bytes).collect();
        writeln!(
            stdout,
            "{entity_id}/{}  {}  {}  {}  {}",
            target.id,
            target.risk.name(),
            total_size(&sizes),
            count(target.items.len(), "item"),
            target.label
        )?;
    }

    let mut held_items: BTreeMap<String, usize> = BTreeMap::new();
    for held in &report.not_cleaned {
        let key = format!("{}/{}", held.entity_id, held.target_id);
        if held.item.is_some() {
            *held_items.entry(key).or_default() += 1;
            continue;
        }

        writeln!(stdout, "held back  {key}: {}", held.reason)?;
    }

    for (key, held) in held_items {
        writeln!(
            stdout,
            "held back  {key}  {}, `--json` gives each reason",
            count(held, "item")
        )?;
    }

    Ok(())
}

fn print_outcomes(report: &ApplyReport, stdout: &mut dyn Write) -> Result<u8, CliError> {
    for item in &report.outcomes {
        writeln!(stdout, "{}", outcome_line(item))?;
    }

    if report.outcomes.iter().any(is_problem) {
        return Ok(FAILURE);
    }

    Ok(SUCCESS)
}
