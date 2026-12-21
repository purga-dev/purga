//! The only code that changes anything. It scans again, acts only on a
//! selected item the fresh scan still offers, checks every path once more
//! after resolving its parent's symlinks, and logs each item.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::definitions::{Catalog, SCHEMA_VERSION};
use crate::detect::{self, SECONDS_PER_DAY, ScanReport};
use crate::host::{CLEAN_TIMEOUT, Host, SUDO_PROGRAM};
use crate::model::{Action, CleanupItem, Risk, SelectedItem, Selection};
use crate::places::Places;
use crate::validator::Validator;

/// The engine's own prefix for an elevated tool or `rm`; a definition never
/// names `sudo`.
const ELEVATED_PREFIX: [&str; 3] = [SUDO_PROGRAM, "--non-interactive", "--"];

/// `rm` without `-r`, so `sudo` never removes a directory tree.
const ELEVATED_RM: [&str; 2] = ["rm", "--"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Apply,
    /// Every check runs; nothing is changed and nothing is logged.
    DryRun,
}

/// How a `delete` item leaves its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Gone for good.
    Delete,
    /// Moved to the system trash; an item a tool or `sudo` cleans is refused,
    /// so nothing is gone for good.
    Trash,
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
    /// Moved to the system trash; its space comes back when the trash is
    /// emptied.
    Trashed {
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    #[error("the scan no longer offers this item")]
    NotOffered,
    #[error("the item is protected and the selection does not confirm it")]
    ProtectedWithoutOverride,
    #[error("{message}")]
    Invalid { message: String },
    #[error("the item's parent cannot be resolved: {message}")]
    Unresolvable { message: String },
    #[error("the trash can't take an item a tool or `sudo` cleans")]
    CannotTrash,
}

/// Check the selection and scan again, without acting yet, so a caller can
/// ask for the `sudo` password between the scan and the first action.
pub fn plan<'run>(
    selection: &'run Selection,
    catalog: &Catalog,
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
        xdg_config: places
            .xdg_config
            .as_ref()
            .map(|path| canonical(path, host.home(), &home)),
    };

    Ok(Plan {
        selection,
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

    pub fn run(&self, mode: Mode, removal: Removal) -> Result<ApplyReport, ApplyError> {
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
        for selected in &self.selection.items {
            if outcomes.iter().any(|done| is_same(done, selected)) {
                continue;
            }

            let outcome = ItemOutcome {
                entity_id: selected.entity_id.clone(),
                target_id: selected.target_id.clone(),
                action: selected.action.clone(),
                outcome: self.apply_item(selected, mode, removal),
            };

            if let Some(file) = &log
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

    fn apply_item(&self, selected: &SelectedItem, mode: Mode, removal: Removal) -> Outcome {
        let Some(offer) = self.offer(selected) else {
            return refused(Refusal::NotOffered);
        };

        let is_confirmed = self.selection.protected_overrides.contains(&selected.key());
        if offer.item.risk == Risk::Protected && !is_confirmed {
            return refused(Refusal::ProtectedWithoutOverride);
        }

        let is_file_move = matches!(offer.item.action, Action::Delete { .. }) && !offer.elevate;
        if removal == Removal::Trash && !is_file_move {
            return refused(Refusal::CannotTrash);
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

            return match self.host.run(&elevated_rm(path), CLEAN_TIMEOUT) {
                Ok(_) => Outcome::Cleaned { size_bytes },
                Err(error) => Outcome::Failed {
                    message: error.to_string(),
                },
            };
        }

        let removed = match removal {
            Removal::Delete => delete(&path).map(|()| Outcome::Cleaned { size_bytes }),
            Removal::Trash => move_to_trash(&path).map(|()| Outcome::Trashed { size_bytes }),
        };

        removed.unwrap_or_else(|error| Outcome::Failed {
            message: error.to_string(),
        })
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
        let mut command: Vec<String> = Vec::new();
        if elevate {
            command.extend(ELEVATED_PREFIX.map(str::to_owned));
        }
        command.extend(argv.iter().cloned());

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
    if fs::symlink_metadata(path)?.is_dir() {
        return fs::remove_dir_all(path);
    }

    fs::remove_file(path)
}

#[cfg(not(target_os = "macos"))]
fn move_to_trash(path: &Path) -> io::Result<()> {
    trash::delete(path).map_err(trash_error)
}

/// The crate's default goes through Finder, which first asks the user to let
/// the terminal control Finder, and a timer can't answer.
/// <https://github.com/Byron/trash-rs/blob/4a3301a3a8c65fc887c4ef8eb1cf7b3dcb9bdd19/src/macos/mod.rs#L19-L47>
#[cfg(target_os = "macos")]
fn move_to_trash(path: &Path) -> io::Result<()> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos};

    let mut context = trash::TrashContext::default();
    context.set_delete_method(DeleteMethod::NsFileManager);

    context.delete(path).map_err(trash_error)
}

/// The crate prints its own error in debug form, so an error goes out as the
/// `io::Error` or the description it holds. `FileSystem` exists only in the
/// freedesktop backend.
/// <https://github.com/Byron/trash-rs/blob/4a3301a3a8c65fc887c4ef8eb1cf7b3dcb9bdd19/src/lib.rs#L179-L189>
/// <https://github.com/Byron/trash-rs/blob/4a3301a3a8c65fc887c4ef8eb1cf7b3dcb9bdd19/src/lib.rs#L262-L266>
fn trash_error(error: trash::Error) -> io::Error {
    match error {
        #[cfg(all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        ))]
        trash::Error::FileSystem { source, .. } => source,
        trash::Error::Unknown { description } | trash::Error::Os { description, .. } => {
            io::Error::other(description)
        }
        other => io::Error::other(other),
    }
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
        Outcome::Trashed { size_bytes } => ("trashed", *size_bytes, String::new()),
        Outcome::Planned => ("planned", None, String::new()),
        Outcome::Refused { refusal } => ("refused", None, refusal.to_string()),
        Outcome::Failed { message } => ("failed", None, message.clone()),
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

fn elevated_rm(path: &str) -> Vec<String> {
    ELEVATED_PREFIX
        .iter()
        .chain(&ELEVATED_RM)
        .chain([&path])
        .map(|argument| (*argument).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::{elevated_rm, escape, timestamp, trash_error};

    #[test]
    fn elevated_rm_removes_one_file_without_a_prompt() {
        assert_eq!(
            elevated_rm("/var/lib/systemd/coredump/core.1"),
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
    fn a_trash_error_reads_as_its_description() {
        let error = trash_error(trash::Error::Unknown {
            description: "`trashItemAtURL` failed: denied".to_owned(),
        });

        assert_eq!(error.to_string(), "`trashItemAtURL` failed: denied");
    }

    #[test]
    fn a_trash_os_error_reads_as_its_description() {
        let error = trash_error(trash::Error::Os {
            code: 5,
            description: "Access is denied.".to_owned(),
        });

        assert_eq!(error.to_string(), "Access is denied.");
    }

    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    #[test]
    fn a_trash_file_system_error_reads_as_its_io_error() {
        let error = trash_error(trash::Error::FileSystem {
            path: "/home/user/.local/share/Trash".into(),
            source: std::io::Error::from_raw_os_error(22),
        });

        assert_eq!(
            error.to_string(),
            std::io::Error::from_raw_os_error(22).to_string()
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
