//! The command line: `scan`, `apply`, `clean` and `lint`. [`run`] takes the
//! host and the output streams, so tests drive it without the machine.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use clap::{Parser, Subcommand};

use purga_core::apply::{self, ApplyError, ApplyReport, Mode, Outcome, Plan, Removal};
use purga_core::definitions::{self, Catalog, Layer, LoadProblem, Origin, Source};
use purga_core::detect::{self, ScanReport, TargetReport};

use purga_core::host::Host;
use purga_core::model::{Risk, SelectedItem, Selection};
use purga_core::places::Places;
use purga_core::validator::{CommandPolicy, Validator};

use crate::format::{count, is_problem, outcome_line, total_size};

pub const SUCCESS: u8 = 0;
/// Something failed, is invalid, or was refused for a reason other than
/// `--trash`.
pub const FAILURE: u8 = 1;
/// The command line itself is wrong, or `clean` ran without `--yes` with
/// anything to clean.
pub const USAGE: u8 = 2;

/// The user layer's folder inside `purga`'s config directory.
const USER_DEFINITIONS: &str = "definitions";

#[derive(Debug, Parser)]
#[command(
    name = "purga",
    version,
    about = "Safe, declarative disk cleanup",
    arg_required_else_help = true,
    help_expected = true
)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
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
        #[command(flatten)]
        removal: RemovalFlag,
    },
    /// Clean the safe and risky targets of the named entities or tags, for timers and scripts.
    Clean {
        /// Clean for real; without it, print the plan and exit with 2 when there is anything to clean.
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        removal: RemovalFlag,
        /// Entity ids or tags.
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Check definition files; with none given, every layer.
    Lint {
        /// Definition files to check.
        files: Vec<PathBuf>,
    },
}

#[derive(Debug, clap::Args)]
struct RemovalFlag {
    /// Move each item to the system trash instead of deleting it; refuse an
    /// item a tool or `sudo` cleans.
    #[arg(long)]
    trash: bool,
}

impl RemovalFlag {
    fn removal(&self) -> Removal {
        if self.trash {
            return Removal::Trash;
        }

        Removal::Delete
    }
}

pub struct Console<'out> {
    pub stdout: &'out mut dyn Write,
    pub stderr: &'out mut dyn Write,
}

/// Whether `arguments` name a command that reads the home: help, the version,
/// a usage error and `lint` of named files do not.
pub fn reads_home(arguments: &[OsString]) -> bool {
    Arguments::try_parse_from(arguments)
        .is_ok_and(|parsed| !matches!(parsed.command, Command::Lint { files } if !files.is_empty()))
}

/// Parse `arguments` (the program name first), run the command and return
/// the exit code.
pub fn run(arguments: Vec<OsString>, host: &dyn Host, console: &mut Console) -> u8 {
    let parsed = match Arguments::try_parse_from(arguments) {
        Ok(parsed) => parsed,
        Err(error) => return usage_error(&error, console),
    };

    let removal = match &parsed.command {
        Command::Apply { removal, .. } | Command::Clean { removal, .. } => removal.removal(),
        Command::Scan { .. } | Command::Lint { .. } => Removal::Delete,
    };

    let context = Context { host, removal };
    let result = match parsed.command {
        Command::Scan { json } => context.scan(json, console),
        Command::Apply {
            selection, dry_run, ..
        } => context.apply(&selection, dry_run, console),
        Command::Clean { yes, names, .. } => context.clean(yes, &names, console),
        Command::Lint { files } => context.lint(&files, console),
    };

    result.unwrap_or_else(|error| {
        // Nothing is left to report to when standard error is gone too.
        let _ = writeln!(console.stderr, "purga: {error}");

        FAILURE
    })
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
    #[error("`sudo --validate` failed, nothing was changed: {0}")]
    Sudo(String),
}

struct Context<'run> {
    host: &'run dyn Host,
    removal: Removal,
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
        if mode == Mode::Apply && self.removal == Removal::Delete && plan.needs_elevation() {
            self.host
                .validate_sudo()
                .map_err(|error| CliError::Sudo(error.to_string()))?;
        }

        finish(plan.run(mode, self.removal), console)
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
        let selection = headless_selection(&report, names, console.stderr)?;
        if selection.items.is_empty() {
            writeln!(console.stdout, "nothing to clean")?;
            return Ok(SUCCESS);
        }

        let plan = apply::plan(&selection, &catalog, self.host).map_err(CliError::Apply)?;
        if yes {
            return self.run_plan(&plan, Mode::Apply, console);
        }

        let report = plan
            .run(Mode::DryRun, self.removal)
            .map_err(CliError::Apply)?;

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
            self.load()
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
        let catalog = self.load();
        for problem in &catalog.problems {
            writeln!(console.stderr, "warning: {problem}")?;
        }

        Ok(catalog)
    }

    /// The built-in definitions and the user layer in `purga`'s config
    /// directory; a bad file is a problem in the catalog, never a stop.
    fn load(&self) -> Catalog {
        let directory = Places::for_host(self.host).config.join(USER_DEFINITIONS);
        let mut sources = definitions::built_in_sources();
        let user = definitions::read_layer(Layer::User, &directory);
        sources.extend(user.sources);

        with_read_problems(sources, user.problems)
    }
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

    with_read_problems(sources, problems)
}

/// The loaded catalog, the files that could not be read listed first.
fn with_read_problems(sources: Vec<Source>, mut problems: Vec<LoadProblem>) -> Catalog {
    let mut catalog = definitions::load(sources, &CommandPolicy::built_in());
    problems.append(&mut catalog.problems);
    catalog.problems = problems;

    catalog
}

fn is_known(catalog: &Catalog, name: &str) -> bool {
    catalog.definitions.iter().any(|loaded| {
        loaded.definition.id == name || loaded.definition.tags.iter().any(|tag| tag == name)
    })
}

/// Every item of the named entities' targets, except unsafe and protected
/// ones, which only a selection file for `apply` cleans.
fn headless_selection(
    report: &ScanReport,
    names: &[String],
    stderr: &mut dyn Write,
) -> io::Result<Selection> {
    let names: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let mut items = Vec::new();

    let entities = report.entities.iter().filter(|entity| {
        names.contains(entity.id.as_str())
            || entity.tags.iter().any(|tag| names.contains(tag.as_str()))
    });

    for entity in entities {
        for target in &entity.targets {
            if matches!(target.risk, Risk::Unsafe | Risk::Protected) {
                writeln!(
                    stderr,
                    "skipped {}/{}: {}, clean it with a selection file for `purga apply`",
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

    Ok(Selection {
        schema: definitions::SCHEMA_VERSION,
        items,
        protected_overrides: Vec::new(),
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
