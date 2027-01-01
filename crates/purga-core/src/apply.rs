//! The only code that changes anything. It scans again, acts only on a
//! selected item the fresh scan still offers, checks every path once more
//! after resolving its parent's symlinks, and logs each item.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::definitions::{Catalog, SCHEMA_VERSION};
use crate::detect::{self, SECONDS_PER_DAY, ScanReport};
use crate::host::{CLEAN_TIMEOUT, Host};
use crate::model::{Action, CleanupItem, Risk, SelectedItem, Selection};
use crate::places::Places;
use crate::validator::{self, Validator};

/// Why an elevated action fails when the safety file holds no `elevation`.
const NO_ELEVATION: &str = "the safety file doesn't parse, so nothing runs elevated";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Apply,
    /// Every check runs, except that whether a program holds an item is
    /// the scan's answer; nothing is changed and nothing is logged.
    DryRun,
}

/// Why a whole run was refused before or while it acted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplyError {
    #[error("selection schema {0} is not supported, only {SCHEMA_VERSION}")]
    Schema(u32),
    #[error("cannot resolve the home directory `{path}`: {message}")]
    Home { path: String, message: String },
    #[error("cannot write the operations log `{path}`: {message}")]
    Log {
        path: String,
        message: String,
        /// What happened before the log failed.
        report: ApplyReport,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApplyReport {
    pub outcomes: Vec<ItemOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemOutcome {
    pub entity_id: String,
    pub target_id: String,
    pub action: Action,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    /// Removed, or cleaned by its tool.
    Cleaned {
        size_bytes: Option<u64>,
    },
    /// What a dry run would do.
    Planned,
    Refused {
        refusal: Refusal,
    },
    Failed {
        message: String,
    },
    /// Left alone because the run was stopped before it.
    Untouched,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    #[error("the scan no longer offers this item")]
    NotOffered,
    /// The fresh scan held the item's target back, for this reason.
    #[error("{message}")]
    HeldBack { message: String },
    #[error("the item is protected and the selection does not confirm it")]
    ProtectedWithoutOverride,
    #[error("{message}")]
    Invalid { message: String },
    #[error("the item's parent cannot be resolved: {message}")]
    Unresolvable { message: String },
    /// A program holds the item, started since the scan, or its listing
    /// tool failed, so whether one runs can no longer be told.
    #[error("{message}")]
    Busy { message: String },
}

/// Check the selection and scan again, without acting yet, so a caller can
/// ask for the `sudo` password between the scan and the first action.
pub fn plan<'run>(
    selection: &'run Selection,
    catalog: &'run Catalog,
    host: &'run dyn Host,
) -> Result<Plan<'run>, ApplyError> {
    if selection.schema != SCHEMA_VERSION {
        return Err(ApplyError::Schema(selection.schema));
    }

    let home = fs::canonicalize(host.home()).map_err(|error| ApplyError::Home {
        path: host.home().display().to_string(),
        message: error.to_string(),
    })?;

    let places = Places::for_host(host);
    let canonical_places = Places {
        config: canonical(&places.config, host.home(), &home),
        state: canonical(&places.state, host.home(), &home),
        denied: places
            .denied
            .iter()
            .map(|path| canonical(path, host.home(), &home))
            .collect(),
    };

    Ok(Plan {
        selection,
        catalog,
        offers: detect::scan(
            catalog,
            host,
            &Validator::with_defaults(host.home(), &places),
        ),
        host,
        canonical: Validator::with_defaults(&home, &canonical_places),
        log_path: canonical_places.state.join("operations.log"),
    })
}

/// `path` with its links resolved; one not created yet is moved onto the
/// canonical home when it lies under the home.
fn canonical(path: &Path, home: &Path, canonical_home: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        path.strip_prefix(home)
            .map_or_else(|_| path.to_path_buf(), |rest| canonical_home.join(rest))
    })
}

/// A selected item as the fresh scan offers it.
struct Offer<'scan> {
    item: &'scan CleanupItem,
    elevate: bool,
}

/// A checked selection against a fresh scan.
pub struct Plan<'run> {
    selection: &'run Selection,
    catalog: &'run Catalog,
    offers: ScanReport,
    host: &'run dyn Host,
    /// The same policy anchored at the canonical home, for canonical paths.
    canonical: Validator,
    log_path: PathBuf,
}

impl Plan<'_> {
    /// Whether any selected item the scan offers runs under `sudo`.
    pub fn needs_elevation(&self) -> bool {
        self.selection
            .items
            .iter()
            .any(|selected| self.offer(selected).is_some_and(|offer| offer.elevate))
    }

    /// Whether any selected item the scan offers is of `risk`.
    pub fn offers(&self, risk: Risk) -> bool {
        self.selection.items.iter().any(|selected| {
            self.offer(selected)
                .is_some_and(|offer| offer.item.risk == risk)
        })
    }

    pub fn run(&self, mode: Mode) -> Result<ApplyReport, ApplyError> {
        self.run_with(mode, &mut |_, _| ControlFlow::Continue(()))
    }

    /// [`Plan::run`], calling `before_each` with what finished so far and
    /// the item about to run; a `Break` leaves that item and every later one
    /// [`Outcome::Untouched`].
    pub fn run_with(
        &self,
        mode: Mode,
        before_each: &mut dyn FnMut(&[ItemOutcome], &SelectedItem) -> ControlFlow<()>,
    ) -> Result<ApplyReport, ApplyError> {
        let log = match mode {
            Mode::Apply => Some(open_log(&self.log_path).map_err(|error| ApplyError::Log {
                path: self.log_path.display().to_string(),
                message: error.to_string(),
                report: ApplyReport {
                    outcomes: Vec::new(),
                },
            })?),
            Mode::DryRun => None,
        };

        let mut outcomes: Vec<ItemOutcome> = Vec::new();
        let mut stopped = false;
        for selected in &self.selection.items {
            if outcomes.iter().any(|done| is_same(done, selected)) {
                continue;
            }

            stopped = stopped || before_each(&outcomes, selected).is_break();

            let outcome = if stopped {
                Outcome::Untouched
            } else {
                self.apply_item(selected, mode)
            };

            let outcome = ItemOutcome {
                entity_id: selected.entity_id.clone(),
                target_id: selected.target_id.clone(),
                action: selected.action.clone(),
                outcome,
            };

            if !stopped
                && let Some(file) = &log
                && let Err(error) = write_line(file, self.host.now(), &outcome)
            {
                outcomes.push(outcome);
                return Err(ApplyError::Log {
                    path: self.log_path.display().to_string(),
                    message: error.to_string(),
                    report: ApplyReport { outcomes },
                });
            }

            outcomes.push(outcome);
        }

        Ok(ApplyReport { outcomes })
    }

    /// Why the fresh scan no longer offers `selected`: its target's reason
    /// when the scan held the whole target back.
    fn not_offered(&self, selected: &SelectedItem) -> Refusal {
        self.offers
            .not_cleaned
            .iter()
            .find(|held| {
                held.item.is_none()
                    && held.entity_id == selected.entity_id
                    && held.target_id == selected.target_id
            })
            .map_or(Refusal::NotOffered, |held| Refusal::HeldBack {
                message: held.reason.to_string(),
            })
    }

    fn apply_item(&self, selected: &SelectedItem, mode: Mode) -> Outcome {
        let Some(offer) = self.offer(selected) else {
            return refused(self.not_offered(selected));
        };

        let is_confirmed = self.selection.protected_overrides.contains(&selected.key());
        if offer.item.risk == Risk::Protected && !is_confirmed {
            return refused(Refusal::ProtectedWithoutOverride);
        }

        if mode == Mode::Apply
            && let Some(reason) = self.busy_reason(selected)
        {
            return refused(match reason {
                detect::Reason::Gone => Refusal::NotOffered,
                reason => Refusal::Busy {
                    message: reason.to_string(),
                },
            });
        }

        let size_bytes = offer.item.size_bytes;
        let path = match &offer.item.action {
            Action::RunTool { .. } if mode == Mode::DryRun => return Outcome::Planned,
            Action::RunTool { argv } => return self.run_tool(argv, offer.elevate, size_bytes),
            Action::Delete { path } => path,
        };

        let path = match self.resolve(path, offer.elevate) {
            Ok(path) => path,
            Err(refusal) => return refused(refusal),
        };

        if mode == Mode::DryRun {
            return Outcome::Planned;
        }

        if offer.elevate {
            let Some(path) = path.to_str() else {
                return refused(Refusal::Invalid {
                    message: String::from("the path is not UTF-8"),
                });
            };

            let Some(command) = elevated_rm(path) else {
                return Outcome::Failed {
                    message: NO_ELEVATION.to_owned(),
                };
            };

            return match self.host.run(&command, CLEAN_TIMEOUT) {
                Ok(_) => Outcome::Cleaned { size_bytes },
                Err(error) => Outcome::Failed {
                    message: error.to_string(),
                },
            };
        }

        match delete(&path) {
            Ok(()) => Outcome::Cleaned { size_bytes },
            Err(error) => Outcome::Failed {
                message: error.to_string(),
            },
        }
    }

    /// The scan's checks for a running program, made again just before the
    /// item is cleaned: the `sudo` prompt and the items before it took time.
    fn busy_reason(&self, selected: &SelectedItem) -> Option<detect::Reason> {
        let target = self
            .catalog
            .definitions
            .iter()
            .filter(|loaded| loaded.definition.id == selected.entity_id)
            .flat_map(|loaded| &loaded.definition.targets)
            .find(|target| target.id == selected.target_id)?;

        detect::busy_reason(target, &selected.action, self.host, &self.canonical)
    }

    fn offer(&self, selected: &SelectedItem) -> Option<Offer<'_>> {
        self.offers
            .entities
            .iter()
            .filter(|entity| entity.id == selected.entity_id)
            .flat_map(|entity| &entity.targets)
            .filter(|target| target.id == selected.target_id)
            .find_map(|target| {
                target
                    .items
                    .iter()
                    .find(|item| item.action == selected.action)
                    .map(|item| Offer {
                        item,
                        elevate: target.elevate,
                    })
            })
    }

    /// The path with its parent's symlinks resolved, checked again; the item
    /// itself is never followed.
    fn resolve(&self, path: &Path, elevate: bool) -> Result<PathBuf, Refusal> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(Refusal::Unresolvable {
                message: String::from("the path has no parent"),
            });
        };

        let resolved = fs::canonicalize(parent)
            .map_err(|error| Refusal::Unresolvable {
                message: error.to_string(),
            })?
            .join(name);

        let policy = if elevate {
            &self.canonical.elevated_paths
        } else {
            &self.canonical.paths
        };

        policy.check(&resolved).map_err(|error| Refusal::Invalid {
            message: error.to_string(),
        })?;

        Ok(resolved)
    }

    fn run_tool(&self, argv: &[String], elevate: bool, size_bytes: Option<u64>) -> Outcome {
        let command = if elevate {
            let Some(elevation) = validator::elevation() else {
                return Outcome::Failed {
                    message: NO_ELEVATION.to_owned(),
                };
            };

            elevation.prefix.iter().chain(argv).cloned().collect()
        } else {
            argv.to_vec()
        };

        match self.host.run(&command, CLEAN_TIMEOUT) {
            Ok(_) => Outcome::Cleaned { size_bytes },
            Err(error) => Outcome::Failed {
                message: error.to_string(),
            },
        }
    }
}

fn is_same(done: &ItemOutcome, selected: &SelectedItem) -> bool {
    done.entity_id == selected.entity_id
        && done.target_id == selected.target_id
        && done.action == selected.action
}

fn refused(refusal: Refusal) -> Outcome {
    Outcome::Refused { refusal }
}

/// A link is removed as a link: `symlink_metadata` never reports it as a
/// directory, and `remove_dir_all` does not follow links inside the tree.
/// <https://doc.rust-lang.org/std/fs/fn.remove_dir_all.html>
fn delete(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_dir() {
        return fs::remove_file(path);
    }

    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => delete_read_only(path),
        result => result,
    }
}

/// A read-only folder, such as a `0o555` `dist-info` a package tool
/// unpacked, refuses to give up its files, so each folder gets owner write.
/// The walk opens every folder through its parent's handle and never follows
/// a link, so a folder swapped for a link mid-walk stops it, and a failed
/// delete gives each folder it changed its old mode back. It holds one
/// handle per level, so the open-file limit caps only the depth.
/// Windows needs nothing: its `remove_dir_all` ignores the read-only flag.
/// <https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/sys/fs/windows.rs#L843-L869>
#[cfg(unix)]
fn delete_read_only(path: &Path) -> io::Result<()> {
    let folder = rustix::fs::open(path, FOLDER, rustix::fs::Mode::empty())?;
    let old_mode = empty(&folder)?;

    fs::remove_dir(path).or_else(|error| restore(&folder, old_mode, error))
}

#[cfg(unix)]
const FOLDER: rustix::fs::OFlags = rustix::fs::OFlags::DIRECTORY
    .union(rustix::fs::OFlags::NOFOLLOW)
    .union(rustix::fs::OFlags::RDONLY)
    .union(rustix::fs::OFlags::CLOEXEC);

/// Empties the folder and returns its old mode when it had to add owner
/// write, which it takes back itself when emptying fails.
#[cfg(unix)]
fn empty(folder: &std::os::fd::OwnedFd) -> io::Result<Option<rustix::fs::Mode>> {
    use rustix::fs::Mode;

    let mode = Mode::from_raw_mode(rustix::fs::fstat(folder)?.st_mode);
    let old_mode = (!mode.contains(Mode::WUSR)).then_some(mode);
    if old_mode.is_some() {
        rustix::fs::fchmod(folder, mode | Mode::WUSR)?;
    }

    empty_entries(folder).or_else(|error| restore(folder, old_mode, error))?;

    Ok(old_mode)
}

#[cfg(unix)]
fn empty_entries(folder: &std::os::fd::OwnedFd) -> io::Result<()> {
    use rustix::fs::{AtFlags, FileType, Mode};

    let mut names = Vec::new();
    for entry in rustix::fs::Dir::read_from(folder)? {
        let name = entry?.file_name().to_owned();
        if name.as_bytes() != b"." && name.as_bytes() != b".." {
            names.push(name);
        }
    }

    for name in names {
        let stat = rustix::fs::statat(folder, &name, AtFlags::SYMLINK_NOFOLLOW)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
            rustix::fs::unlinkat(folder, &name, AtFlags::empty())?;
            continue;
        }

        let child = rustix::fs::openat(folder, &name, FOLDER, Mode::empty())?;
        let old_mode = empty(&child)?;

        rustix::fs::unlinkat(folder, &name, AtFlags::REMOVEDIR)
            .map_err(io::Error::from)
            .or_else(|error| restore(&child, old_mode, error))?;
    }

    Ok(())
}

#[cfg(unix)]
fn restore(
    folder: &std::os::fd::OwnedFd,
    old_mode: Option<rustix::fs::Mode>,
    error: io::Error,
) -> io::Result<()> {
    if let Some(mode) = old_mode {
        rustix::fs::fchmod(folder, mode)?;
    }

    Err(error)
}

#[cfg(not(unix))]
fn delete_read_only(path: &Path) -> io::Result<()> {
    fs::remove_dir_all(path)
}

fn open_log(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    OpenOptions::new().create(true).append(true).open(path)
}

/// One TSV line: UTC time, outcome, verb, key, bytes, path or argv, detail.
fn write_line(mut file: &File, now: SystemTime, item: &ItemOutcome) -> io::Result<()> {
    let (outcome, size_bytes, detail) = match &item.outcome {
        Outcome::Cleaned { size_bytes } => ("cleaned", *size_bytes, String::new()),
        Outcome::Planned => ("planned", None, String::new()),
        Outcome::Refused { refusal } => ("refused", None, refusal.to_string()),
        Outcome::Failed { message } => ("failed", None, message.clone()),
        Outcome::Untouched => ("untouched", None, String::new()),
    };

    let fields = [
        timestamp(now),
        outcome.to_owned(),
        item.action.verb().to_owned(),
        format!("{}/{}", item.entity_id, item.target_id),
        size_bytes
            .map(|bytes| bytes.to_string())
            .unwrap_or_default(),
        item.action.subject(),
        detail,
    ];

    let line: Vec<String> = fields.iter().map(|field| escape(field)).collect();

    writeln!(file, "{}", line.join("\t"))
}

fn escape(field: &str) -> String {
    field
        .replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

struct Date {
    year: u64,
    month: u64,
    day: u64,
}

/// UTC in RFC 3339, `2026-11-18T21:04:05Z`.
fn timestamp(now: SystemTime) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();

    let date = civil_from_days(seconds / SECONDS_PER_DAY);
    let of_day = seconds % SECONDS_PER_DAY;

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        date.year,
        date.month,
        date.day,
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

/// Howard Hinnant's `civil_from_days`, for days on or after 1970-01-01.
///  http://howardhinnant.github.io/date_algorithms.html#civil_from_days
fn civil_from_days(days: u64) -> Date {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;

    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;

    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);

    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };

    let year = year_of_era + era * 400 + u64::from(month <= 2);

    Date { year, month, day }
}

fn elevated_rm(path: &str) -> Option<Vec<String>> {
    let elevation = validator::elevation()?;
    let command = elevation
        .prefix
        .iter()
        .chain(&elevation.delete)
        .cloned()
        .chain([path.to_owned()])
        .collect();

    Some(command)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::{elevated_rm, escape, timestamp};

    #[test]
    fn elevated_rm_removes_one_file_without_a_prompt() {
        assert_eq!(
            elevated_rm("/var/lib/systemd/coredump/core.1").unwrap_or_default(),
            [
                "sudo",
                "--non-interactive",
                "--",
                "rm",
                "--",
                "/var/lib/systemd/coredump/core.1"
            ]
        );
    }

    #[test]
    fn formats_the_epoch() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn formats_a_known_instant() {
        let instant = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        assert_eq!(timestamp(instant), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn formats_a_leap_day() {
        let instant = UNIX_EPOCH + Duration::from_secs(951_782_400);
        assert_eq!(timestamp(instant), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn escapes_the_separators() {
        assert_eq!(escape("a\tb\nc\\d"), "a\\tb\\nc\\\\d");
    }
}
