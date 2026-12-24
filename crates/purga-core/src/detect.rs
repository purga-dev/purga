//! The scan: which entities are present, what each target would clean, how
//! big and how old it is, and why anything is held back.
//!
//! A scan never changes anything. Every offered item carries an action the
//! validator already accepted lexically; `apply` checks it again on the
//! canonical path before it acts.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::definitions::{
    self, CACHE_BASE, Catalog, Children, Clean, DATA_BASE, Definition, Detect, Estimate, HOME_BASE,
    Kind, Origin, Os, Owner, PathSpec, Probe, Projects, ROOT_BASE, STATE_BASE, Selector, Target,
    ToolSizes, Unlisted, Versions,
};
use crate::host::{Host, PROGRAM_SEARCH_PATH, Process, SCAN_TIMEOUT};
use crate::model::{Action, CleanupItem, Risk};
use crate::places;
use crate::validator::{CommandRole, Validator};

pub(crate) const SECONDS_PER_DAY: u64 = 86_400;

/// A hidden folder holding this is a project, so `projects` looks inside.
const GIT_FOLDER: &str = ".git";

/// The units [`decimal_size`] reads, each with its size in bytes.
const DECIMAL_UNITS: [(&str, f64); 6] = [
    ("B", 1.0),
    ("kB", 1e3),
    ("MB", 1e6),
    ("GB", 1e9),
    ("TB", 1e12),
    ("PB", 1e15),
];

/// The version of the [`ScanReport`] shape, apart from the files this build
/// reads, so a change to one never refuses the other.
pub const REPORT_SCHEMA: u32 = 1;

/// Everything one scan found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanReport {
    /// Always [`REPORT_SCHEMA`], so a reader can tell a later shape apart.
    pub schema: u32,
    pub entities: Vec<EntityReport>,
    /// Targets and items held back, each with its reason.
    pub not_cleaned: Vec<NotCleaned>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntityReport {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub tags: Vec<String>,
    pub origin: Origin,
    pub targets: Vec<TargetReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetReport {
    pub id: String,
    pub label: String,
    pub description: String,
    pub risk: Risk,
    pub elevate: bool,
    pub items: Vec<CleanupItem>,
}

/// A target or item the scan held back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotCleaned {
    pub entity_id: String,
    pub target_id: String,
    /// The item, when the reason is about one item and not the target.
    pub item: Option<String>,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Reason {
    /// An owner of the target, or the entry a busy tool lists, is running.
    #[error("`{owner}` is running")]
    OwnerRunning { owner: String },
    /// Whether an owner runs cannot be told on this system.
    #[error("whether an owner runs cannot be told on this system")]
    OwnerUnknown,
    /// The recheck right before a clean no longer finds the item; `apply`
    /// refuses it as not offered, and the scan never gives this reason.
    #[error("gone from the fresh listing")]
    Gone,
    /// Something in the item changed more recently than the target allows.
    #[error("changed {changed_days_ago} days ago, the target waits {age_days}")]
    TooYoung {
        age_days: u32,
        changed_days_ago: u64,
    },
    /// The validator refused the item's action.
    #[error("refused: {message}")]
    Denied { message: String },
    /// A listing tool failed, so the target has no items.
    #[error("the listing tool failed: {message}")]
    ToolFailed { message: String },
    /// Part of the item could not be read, so its size and age are unknown.
    #[error("cannot read all of it: {message}")]
    Unreadable { message: String },
    /// The launcher is not found or leads outside the versions, so the
    /// version it runs is unknown.
    #[error("`{launcher}` is missing or outside the versions, so the version in use is unknown")]
    LauncherUnknown { launcher: String },
    /// The folder an environment variable names holds nothing the tool
    /// writes, so the variable may point at somebody else's files.
    #[error("`{env}` names `{}`, which holds none of {markers:?}", folder.display())]
    Unmarked {
        env: String,
        folder: PathBuf,
        markers: Vec<String>,
    },
    /// The program the clean step runs is not on `PATH`.
    #[error("`{tool}` is not installed")]
    ToolMissing { tool: String },
}

/// The definition a scan is about to read, and how far it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgress<'scan> {
    /// How many definitions were read before this one.
    pub index: usize,
    pub total: usize,
    pub name: &'scan str,
}

/// Scan every definition of the catalog against the host.
pub fn scan(catalog: &Catalog, host: &dyn Host, validator: &Validator) -> ScanReport {
    scan_with(catalog, host, validator, &mut |_| {})
}

/// [`scan`], calling `before_each` before each definition is read.
pub fn scan_with(
    catalog: &Catalog,
    host: &dyn Host,
    validator: &Validator,
    before_each: &mut dyn FnMut(ScanProgress<'_>),
) -> ScanReport {
    let mut scanner = Scanner {
        host,
        validator,
        processes: OnceCell::new(),
        not_cleaned: Vec::new(),
    };

    let mut entities = Vec::new();
    for (index, loaded) in catalog.definitions.iter().enumerate() {
        let definition = &loaded.definition;
        before_each(ScanProgress {
            index,
            total: catalog.definitions.len(),
            name: &definition.name,
        });

        if !scanner.is_detected(definition) {
            continue;
        }

        let targets: Vec<TargetReport> = definition
            .targets
            .iter()
            .filter(|target| target.os.contains(&host.operating_system()))
            .map(|target| scanner.scan_target(definition, target))
            .collect();

        if targets.is_empty() {
            continue;
        }

        entities.push(EntityReport {
            id: definition.id.clone(),
            name: definition.name.clone(),
            kind: definition.kind,
            tags: definition.tags.clone(),
            origin: loaded.origin.clone(),
            targets,
        });
    }

    ScanReport {
        schema: REPORT_SCHEMA,
        entities,
        not_cleaned: scanner.not_cleaned,
    }
}

/// The scan's checks for a running program, made again for one item of
/// `target` that the scan offered; `Gone` when the fresh listing lacks it.
pub(crate) fn busy_reason(
    target: &Target,
    action: &Action,
    host: &dyn Host,
    validator: &Validator,
) -> Option<Reason> {
    let scanner = Scanner {
        host,
        validator,
        processes: OnceCell::new(),
        not_cleaned: Vec::new(),
    };

    if let Some(reason) = scanner.owner_reason(&target.owners) {
        return Some(reason);
    }

    let Selector::Children(children) = &target.select else {
        return None;
    };

    children.busy_if_listed_by.as_ref()?;

    let candidates = match scanner.children_candidates(children, &target.clean) {
        Ok(candidates) => candidates,
        Err(reason) => return Some(reason),
    };

    let Some(candidate) = candidates
        .into_iter()
        .find(|candidate| is_same_item(&candidate.action, action, children.join.as_deref()))
    else {
        return Some(Reason::Gone);
    };

    candidate.busy.map(|owner| Reason::OwnerRunning { owner })
}

struct Scanner<'scan> {
    host: &'scan dyn Host,
    validator: &'scan Validator,
    processes: OnceCell<Option<Vec<Process>>>,
    not_cleaned: Vec<NotCleaned>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Visit {
    Artifact,
    Descend,
    Skip,
}

/// One item before its action is validated.
struct Candidate {
    label: String,
    path: Option<PathBuf>,
    action: Action,
    /// The item's name when the target's busy tool printed it.
    busy: Option<String>,
}

impl Scanner<'_> {
    fn is_detected(&self, definition: &Definition) -> bool {
        let Detect::Any(probes) = &definition.detect else {
            return true;
        };

        probes.iter().any(|probe| match probe {
            Probe::Program(program) => self.host.find_program(program).is_some(),
            Probe::Path(spec) => self
                .resolve(spec)
                .is_some_and(|path| path.symlink_metadata().is_ok()),
        })
    }

    fn scan_target(&mut self, definition: &Definition, target: &Target) -> TargetReport {
        let mut report = TargetReport {
            id: target.id.clone(),
            label: target.label.clone(),
            description: target.description.clone(),
            risk: target.risk,
            elevate: target.elevate,
            items: Vec::new(),
        };

        let held_back = |item, reason| NotCleaned {
            entity_id: definition.id.clone(),
            target_id: target.id.clone(),
            item,
            reason,
        };

        if let Some(reason) = self.owner_reason(&target.owners) {
            self.not_cleaned.push(held_back(None, reason));
            return report;
        }

        let candidates = match self.candidates(target) {
            Ok(candidates) => candidates,
            Err(reason) => {
                self.not_cleaned.push(held_back(None, reason));
                return report;
            }
        };

        let mut admitted = Vec::new();
        for candidate in candidates {
            match self.admit(target, &candidate) {
                Ok(size_bytes) => admitted.push(offered(definition, target, candidate, size_bytes)),
                Err(reason) => self
                    .not_cleaned
                    .push(held_back(Some(candidate.label), reason)),
            }
        }

        // `sudo` may look an elevated program up on its `secure_path`, which
        //  replaces the user's `PATH`, so a program missing here can still run.
        //  https://github.com/sudo-project/sudo/blob/3d19f16a6b4e3dbc6c04c1756bd333f45a77b113/docs/sudoers.mdoc.in#L5361-L5365
        //  Without `PATH` the C library searches its own default directories,
        //  so the launch decides.
        //  https://man7.org/linux/man-pages/man3/exec.3.html#DESCRIPTION
        if let Clean::RunTool(argv) = &target.clean
            && !admitted.is_empty()
            && !target.elevate
            && self.host.is_set(PROGRAM_SEARCH_PATH)
            && let Some(tool) = argv.first()
            && self.host.find_program(tool).is_none()
        {
            let reason = Reason::ToolMissing { tool: tool.clone() };
            self.not_cleaned.push(held_back(None, reason));
            return report;
        }

        report.items = admitted;

        report
    }

    /// `None` when no owner runs and that could be told.
    fn owner_reason(&self, owners: &[Owner]) -> Option<Reason> {
        for owner in owners {
            let Some(running) = self.is_running(owner) else {
                return Some(Reason::OwnerUnknown);
            };

            if running {
                let owner = owner.name().to_owned();
                return Some(Reason::OwnerRunning { owner });
            }
        }

        None
    }

    /// `None` when that cannot be told on this system.
    fn is_running(&self, owner: &Owner) -> Option<bool> {
        let processes = self.processes()?;

        // macOS and Windows disks ignore case by default, so
        //  `EPICGAMESLAUNCHER.EXE` starts the same program as
        //  `EpicGamesLauncher.exe`. Lowercasing, then uppercasing folds `ẞ`,
        //  `ß` and `ss`, `ſ` and `s`, `ı` and `i`, and a wider match only holds
        //  more back. Folding each char alone maps every `Σ`, `σ` and `ς` to `Σ`, where
        //  `str::to_lowercase` gives `ς` at a word end and `σ` inside one.
        //  https://doc.rust-lang.org/std/primitive.str.html#method.to_lowercase
        //  https://support.apple.com/guide/disk-utility/file-system-formats-dsku19ed921c/mac
        //  https://learn.microsoft.com/en-us/windows/wsl/case-sensitivity
        let folded = |text: &str| match self.host.operating_system() {
            Os::Macos | Os::Windows => text
                .chars()
                .flat_map(char::to_lowercase)
                .flat_map(char::to_uppercase)
                .collect(),
            Os::Linux => text.to_owned(),
        };

        let running = match owner {
            Owner::Process(name) => processes
                .iter()
                .any(|process| same_process_name(&folded(&process.name), &folded(name))),
            Owner::Command(fragment) => processes
                .iter()
                .any(|process| contains_unglued(&folded(&process.command_line), &folded(fragment))),
        };

        Some(running)
    }

    fn processes(&self) -> Option<&[Process]> {
        self.processes
            .get_or_init(|| self.host.processes())
            .as_deref()
    }

    fn candidates(&self, target: &Target) -> Result<Vec<Candidate>, Reason> {
        match &target.select {
            Selector::NoItems => Ok(tool_candidate(&target.clean).into_iter().collect()),
            Selector::Path(spec) => self.path_candidates(spec, &target.clean),
            Selector::Children(children) => self.children_candidates(children, &target.clean),
            Selector::Versions(versions) => self.version_candidates(versions, &target.clean),
            Selector::Projects(projects) => Ok(self
                .project_paths(projects)
                .into_iter()
                .map(|path| path_candidate(path, &target.clean))
                .collect()),
            Selector::ToolList(argv) => self.listed_candidates(argv, &target.clean),
            Selector::Unlisted(unlisted) => self.unlisted_candidates(unlisted, &target.clean),
        }
    }

    fn children_candidates(
        &self,
        children: &Children,
        clean: &Clean,
    ) -> Result<Vec<Candidate>, Reason> {
        let Some(directory) = self.resolve(&children.dir) else {
            return Ok(Vec::new());
        };

        let busy_output = match &children.busy_if_listed_by {
            Some(argv) => self.tool_output(argv)?,
            None => String::new(),
        };

        let busy = listed_lines(&busy_output);

        Ok(child_paths(&directory, |_| true)?
            .into_iter()
            .filter_map(|entry| {
                let name = entry.file_name()?.to_string_lossy().into_owned();
                let item = match &children.join {
                    Some(join) => entry.join(join),
                    None => entry,
                };

                let is_folder = item.symlink_metadata().ok()?.is_dir();
                if children.join.is_some() && !is_folder {
                    return None;
                }

                Some(Candidate {
                    busy: busy.contains(&name.as_str()).then_some(name),
                    ..path_candidate(item, clean)
                })
            })
            .collect())
    }

    fn version_candidates(
        &self,
        versions: &Versions,
        clean: &Clean,
    ) -> Result<Vec<Candidate>, Reason> {
        let Some(directory) = self.resolve(&versions.dir) else {
            return Ok(Vec::new());
        };

        let mut entries: Vec<(SystemTime, PathBuf)> = child_paths(&directory, |_| true)?
            .into_iter()
            .map(|path| {
                let modified = path
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);

                (modified, path)
            })
            .collect();

        entries.sort_by(|left, right| right.cmp(left));

        let keep = usize::try_from(versions.keep_newest).unwrap_or(usize::MAX);
        if entries.len() <= keep {
            return Ok(Vec::new());
        }

        let in_use = match versions.keep_launcher.as_deref() {
            None => None,
            Some(launcher) => Some(
                self.host
                    .find_program(launcher)
                    .and_then(|path| path.canonicalize().ok())
                    .filter(|path| {
                        directory
                            .canonicalize()
                            .is_ok_and(|versions| path.starts_with(versions))
                    })
                    .ok_or_else(|| Reason::LauncherUnknown {
                        launcher: launcher.to_owned(),
                    })?,
            ),
        };

        Ok(entries
            .into_iter()
            .skip(keep)
            .map(|(_, path)| path)
            .filter(|path| {
                let canonical = path.canonicalize().ok();

                !in_use
                    .as_ref()
                    .zip(canonical.as_ref())
                    .is_some_and(|(launcher, version)| launcher.starts_with(version))
            })
            .map(|path| path_candidate(path, clean))
            .collect())
    }

    fn project_paths(&self, projects: &Projects) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending: Vec<(PathBuf, u32)> = projects
            .roots
            .iter()
            .filter_map(|root| self.resolve(root))
            .map(|root| (root, 1))
            .collect();

        while let Some((directory, depth)) = pending.pop() {
            let Ok(children) = child_paths(&directory, Path::is_dir) else {
                continue;
            };

            let (artifacts, descend): (Vec<_>, Vec<_>) = children
                .into_iter()
                .map(|child| (self.visit(projects, &child, depth), child))
                .filter(|(visit, _)| *visit != Visit::Skip)
                .partition(|(visit, _)| *visit == Visit::Artifact);

            found.extend(artifacts.into_iter().map(|(_, child)| child));
            pending.extend(descend.into_iter().map(|(_, child)| (child, depth + 1)));
        }

        // Overlapping roots walk the same folder once from each.
        found.sort();
        found.dedup();

        found
    }

    fn visit(&self, projects: &Projects, child: &Path, depth: u32) -> Visit {
        if child
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_symlink())
        {
            return Visit::Skip;
        }

        let name = child
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        if child
            .parent()
            .is_some_and(|parent| is_artifact(projects, parent, &name))
        {
            return Visit::Artifact;
        }

        let guarded = projects.guarded.iter().any(|guard| guard.name == name);
        let descend = depth < projects.depth
            && !guarded
            && (!name.starts_with('.') || child.join(GIT_FOLDER).symlink_metadata().is_ok())
            && self.validator.paths.check(child).is_ok();

        if descend {
            return Visit::Descend;
        }

        Visit::Skip
    }

    fn unlisted_candidates(
        &self,
        unlisted: &Unlisted,
        clean: &Clean,
    ) -> Result<Vec<Candidate>, Reason> {
        let Some(directory) = self.resolve(&unlisted.dir) else {
            return Ok(Vec::new());
        };

        let output = self.tool_output(&unlisted.listed_by)?;
        let resolved: Vec<_> = listed_lines(&output)
            .into_iter()
            .map(Path::new)
            .filter(|line| line.is_absolute())
            .flat_map(walk_links)
            .collect();

        let listed: Vec<_> = listed_lines(&output)
            .into_iter()
            .filter_map(|line| Path::new(line).file_name())
            .collect();

        if listed.is_empty() {
            return Err(Reason::ToolFailed {
                message: String::from("it listed nothing to keep"),
            });
        }

        Ok(child_paths(&directory, Path::is_dir)?
            .into_iter()
            .filter(|entry| {
                entry
                    .file_name()
                    .is_some_and(|name| !listed.contains(&name))
            })
            .filter(|entry| {
                !entry
                    .canonicalize()
                    .is_ok_and(|entry| resolved.iter().any(|kept| kept.starts_with(&entry)))
            })
            .map(|entry| path_candidate(entry, clean))
            .collect())
    }

    fn tool_output(&self, argv: &[String]) -> Result<String, Reason> {
        self.validator
            .commands
            .check(CommandRole::Query, argv)
            .map_err(|error| Reason::Denied {
                message: error.to_string(),
            })?;

        self.host
            .run(argv, SCAN_TIMEOUT)
            .map_err(|error| Reason::ToolFailed {
                message: error.to_string(),
            })
    }

    fn listed_candidates(&self, argv: &[String], clean: &Clean) -> Result<Vec<Candidate>, Reason> {
        let output = self.tool_output(argv)?;

        let Clean::RunTool(template) = clean else {
            return Ok(Vec::new());
        };

        Ok(listed_lines(&output)
            .into_iter()
            .map(|item| Candidate {
                label: item.to_owned(),
                path: None,
                action: Action::RunTool {
                    argv: definitions::fill_item(template, item),
                },
                busy: None,
            })
            .collect())
    }

    /// Validate the action and measure the item; the size is `None` for an
    /// item the scan cannot measure, such as a tool's own store.
    fn admit(&self, target: &Target, candidate: &Candidate) -> Result<Option<u64>, Reason> {
        if let Some(name) = &candidate.busy {
            return Err(Reason::OwnerRunning {
                owner: name.clone(),
            });
        }

        let checked = if target.elevate {
            self.validator.check_elevated(&candidate.action)
        } else {
            self.validator.check_action(&candidate.action)
        };

        checked.map_err(|error| Reason::Denied {
            message: error.to_string(),
        })?;

        let Some(path) = &candidate.path else {
            return Ok(self.estimate(target));
        };

        let measure = measure(path).map_err(|error| Reason::Unreadable {
            message: error.to_string(),
        })?;

        if let (Some(age_days), Some(newest)) = (target.age_days, measure.newest) {
            let changed_days_ago = self
                .host
                .now()
                .duration_since(newest)
                .unwrap_or(Duration::ZERO)
                .as_secs()
                / SECONDS_PER_DAY;

            if changed_days_ago < u64::from(age_days) {
                return Err(Reason::TooYoung {
                    age_days,
                    changed_days_ago,
                });
            }
        }

        Ok(Some(measure.bytes))
    }

    /// What the target's tool would free; `None` when it has no estimate or
    /// the probe fails, which leaves the size unknown and the item offered.
    fn estimate(&self, target: &Target) -> Option<u64> {
        match target.estimate.as_ref()? {
            Estimate::Usage(usage) => {
                let path = self.resolve(&usage.path)?;

                Some(file_bytes(vec![path]).saturating_sub(usage.keep_bytes))
            }
            Estimate::ListedPaths(argv) => {
                let output = self.tool_output(argv).ok()?;
                let paths = output
                    .lines()
                    .map(|line| PathBuf::from(line.trim()))
                    .filter(|path| path.is_absolute())
                    .collect();

                Some(file_bytes(paths))
            }
            Estimate::ToolSizes(sizes) => {
                let output = self.tool_output(&sizes.tool).ok()?;

                sum_sizes(&output, sizes)
            }
        }
    }

    fn path_candidates(&self, spec: &PathSpec, clean: &Clean) -> Result<Vec<Candidate>, Reason> {
        let Some(path) = self
            .resolve(spec)
            .filter(|path| path.symlink_metadata().is_ok())
        else {
            return Ok(Vec::new());
        };

        self.check_markers(spec, &path)?;

        Ok(vec![path_candidate(path, clean)])
    }

    /// Hold back a folder an environment variable names when it holds none
    /// of the entries the tool writes.
    fn check_markers(&self, spec: &PathSpec, folder: &Path) -> Result<(), Reason> {
        let PathSpec::Env(env_path) = spec else {
            return Ok(());
        };

        if env_path.markers.is_empty() {
            return Ok(());
        }

        let overridden = self
            .host
            .env(&env_path.env)
            .is_some_and(|value| Path::new(&value).is_absolute());

        if !overridden || env_path.markers.iter().any(|marker| holds(folder, marker)) {
            return Ok(());
        }

        Err(Reason::Unmarked {
            env: env_path.env.clone(),
            folder: folder.to_path_buf(),
            markers: env_path.markers.clone(),
        })
    }

    /// The path a spec names on this host; `None` when a base cannot be
    /// resolved.
    fn resolve(&self, spec: &PathSpec) -> Option<PathBuf> {
        match spec {
            PathSpec::Template(template) => self.expand(template),
            PathSpec::Env(env_path) => {
                let base = self
                    .host
                    .env(&env_path.env)
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .or_else(|| self.expand(&env_path.default))?;

                Some(joined(base, env_path.join.as_deref()))
            }
            PathSpec::Tool(tool_path) => {
                let answer = self
                    .validator
                    .commands
                    .check(CommandRole::Query, &tool_path.tool)
                    .ok()
                    .and_then(|()| self.host.run(&tool_path.tool, SCAN_TIMEOUT).ok())
                    .and_then(|output| output.lines().next().map(|line| PathBuf::from(line.trim())))
                    .filter(|path| path.is_absolute());

                let base = answer.or_else(|| self.expand(&tool_path.default))?;

                Some(joined(base, tool_path.join.as_deref()))
            }
        }
    }

    fn expand(&self, template: &str) -> Option<PathBuf> {
        let (base, rest) = template.split_once('/').unwrap_or((template, ""));
        let base = self.base(base)?;

        Some(joined(base, Some(rest).filter(|rest| !rest.is_empty())))
    }

    /// The per-user base directories of each system; macOS and Windows have
    /// no state directory.
    ///  https://github.com/dirs-dev/dirs-rs/blob/00511bdc252f491a72ac89f6d6a2463406266fb2/README.md?plain=1#L108-L116
    fn base(&self, base: &str) -> Option<PathBuf> {
        let home = self.host.home();
        match base {
            HOME_BASE => return Some(home.to_path_buf()),
            ROOT_BASE => return self.host.root(),
            _ => {}
        }

        match self.host.operating_system() {
            Os::Linux => self.xdg_base(base),
            Os::Macos => match base {
                CACHE_BASE => Some(joined(home.to_path_buf(), Some(places::MACOS_CACHES))),
                DATA_BASE => Some(joined(
                    home.to_path_buf(),
                    Some(places::MACOS_APPLICATION_SUPPORT),
                )),
                _ => None,
            },
            Os::Windows => {
                let variable = match base {
                    CACHE_BASE => places::LOCALAPPDATA,
                    DATA_BASE => places::APPDATA,
                    _ => return None,
                };

                places::absolute_env(self.host, variable)
            }
        }
    }

    /// The XDG base directories, with their spec defaults; a relative value
    /// is ignored, as the spec requires.
    ///  https://specifications.freedesktop.org/basedir-spec/latest/
    fn xdg_base(&self, base: &str) -> Option<PathBuf> {
        let (variable, default) = match base {
            CACHE_BASE => (places::XDG_CACHE_HOME, places::XDG_CACHE_DEFAULT),
            DATA_BASE => (places::XDG_DATA_HOME, places::XDG_DATA_DEFAULT),
            STATE_BASE => (places::XDG_STATE_HOME, places::XDG_STATE_DEFAULT),
            _ => return None,
        };

        Some(
            places::absolute_env(self.host, variable)
                .unwrap_or_else(|| joined(self.host.home().to_path_buf(), Some(default))),
        )
    }
}

/// The same action, or deletes of one item whose listing folder each path
/// reaches through its own symlinks, as when a directory query falls back to
/// its default; the entry and its `join` are compared as written, never
/// followed.
fn is_same_item(candidate: &Action, action: &Action, join: Option<&str>) -> bool {
    if candidate == action {
        return true;
    }

    let (Action::Delete { path: candidate }, Action::Delete { path: action }) = (candidate, action)
    else {
        return false;
    };

    let joined_depth = join.map_or(0, |join| {
        Path::new(join)
            .components()
            .filter(|part| *part != Component::CurDir)
            .count()
    });

    let depth = joined_depth + 1;
    let folder = |path: &Path| path.ancestors().nth(depth)?.canonicalize().ok();

    candidate
        .components()
        .rev()
        .take(depth)
        .eq(action.components().rev().take(depth))
        && folder(candidate).is_some_and(|left| Some(left) == folder(action))
}

fn joined(base: PathBuf, join: Option<&str>) -> PathBuf {
    let Some(join) = join else {
        return base;
    };

    join.split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .fold(base, |path, segment| path.join(segment))
}

/// Whether `folder` holds `marker`, where a `*` component matches any one
/// name.
fn holds(folder: &Path, marker: &str) -> bool {
    let (component, rest) = marker.split_once(['/', '\\']).unwrap_or((marker, ""));

    let paths: Vec<PathBuf> = if component == "*" {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    } else {
        vec![folder.join(component)]
    };

    paths.iter().any(|path| {
        if rest.is_empty() {
            path.symlink_metadata().is_ok()
        } else {
            holds(path, rest)
        }
    })
}

/// `/proc/<pid>/comm` holds at most 15 bytes, so a longer name matches its
/// truncated prefix.
///  https://man7.org/linux/man-pages/man5/proc_pid_comm.5.html
fn same_process_name(running: &str, owner: &str) -> bool {
    const COMM_LENGTH: usize = 15;

    running == owner || (running.len() == COMM_LENGTH && owner.starts_with(running))
}

/// Whether `fragment` occurs in `text` without a letter or digit glued to
/// its front, so that `npm ` matches `npm install` and `/usr/bin/npm install`
/// but not `pnpm install`, while `/_npx/` still matches `.npm/_npx/`.
fn contains_unglued(text: &str, fragment: &str) -> bool {
    let gluable = fragment.starts_with(char::is_alphanumeric);

    text.char_indices().any(|(start, _)| {
        text[start..].starts_with(fragment)
            && !(gluable
                && text[..start]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric))
    })
}

fn is_artifact(projects: &Projects, parent: &Path, name: &str) -> bool {
    if projects.names.iter().any(|listed| listed == name) {
        return true;
    }

    projects
        .guarded
        .iter()
        .any(|guard| guard.name == name && parent.join(&guard.marker).is_file())
}

fn offered(
    definition: &Definition,
    target: &Target,
    candidate: Candidate,
    size_bytes: Option<u64>,
) -> CleanupItem {
    CleanupItem {
        entity_id: definition.id.clone(),
        target_id: target.id.clone(),
        label: candidate.label,
        description: target.description.clone(),
        risk: target.risk,
        size_bytes,
        action: candidate.action,
    }
}

fn tool_candidate(clean: &Clean) -> Option<Candidate> {
    let Clean::RunTool(argv) = clean else {
        return None;
    };

    Some(Candidate {
        label: argv.join(" "),
        path: None,
        action: Action::RunTool { argv: argv.clone() },
        busy: None,
    })
}

fn path_candidate(path: PathBuf, clean: &Clean) -> Candidate {
    let action = match clean {
        Clean::Delete => Action::Delete { path: path.clone() },
        Clean::RunTool(argv) => Action::RunTool { argv: argv.clone() },
    };

    Candidate {
        label: path.display().to_string(),
        path: Some(path),
        action,
        busy: None,
    }
}

/// The sorted entries directly inside `directory` that pass `keep`; a
/// missing directory has none.
fn child_paths(directory: &Path, keep: impl Fn(&Path) -> bool) -> Result<Vec<PathBuf>, Reason> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(Reason::Unreadable {
                message: format!("{}: {error}", directory.display()),
            });
        }
    };

    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| keep(path))
        .collect();

    paths.sort();

    Ok(paths)
}

/// The allocated bytes of the files under `paths`, a hard link counted
/// once; an entry that cannot be read counts as empty, which an estimate
/// allows and an item's measure does not.
fn file_bytes(mut pending: Vec<PathBuf>) -> u64 {
    let mut seen_inodes = HashSet::new();
    let mut total = 0;

    while let Some(current) = pending.pop() {
        let Ok(metadata) = current.symlink_metadata() else {
            continue;
        };

        if metadata.is_dir() {
            let entries = std::fs::read_dir(&current).into_iter().flatten();
            pending.extend(entries.filter_map(Result::ok).map(|entry| entry.path()));
            continue;
        }

        total += allocated_bytes(&metadata, &mut seen_inodes);
    }

    total
}

/// Where each link on the path lies, each folder a `..` leaves and the last
/// folder of it that exists, resolved part by part as the system does; a loop
/// stops after `LINK_LIMIT` links.
fn walk_links(path: &Path) -> Vec<PathBuf> {
    let mut walked = Vec::new();
    let mut links_left = LINK_LIMIT;
    let mut folder = PathBuf::new();
    let mut rest = path.to_path_buf();

    loop {
        let mut parts = rest.components();
        let Some(part) = parts.next() else {
            break;
        };

        let after = parts.as_path().to_path_buf();
        let next = folder.join(part);

        if part == Component::ParentDir {
            walked.extend(folder.canonicalize());
        }

        if let Ok(target) = next.read_link() {
            let Some(left) = links_left.checked_sub(1) else {
                break;
            };

            links_left = left;
            walked.extend(folder.canonicalize().map(|real| real.join(part)));
            rest = target.join(after);
            continue;
        }

        if next.symlink_metadata().is_err() {
            break;
        }

        folder = next;
        rest = after;
    }

    walked.extend(folder.canonicalize());

    walked
}

const LINK_LIMIT: u8 = 40;

/// The trimmed, non-empty lines of a tool's output, sorted and unique.
fn listed_lines(output: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    lines.sort_unstable();
    lines.dedup();

    lines
}

/// [`Estimate::ToolSizes`] over `output`; `None` when a line does not parse.
fn sum_sizes(output: &str, sizes: &ToolSizes) -> Option<u64> {
    let mut total = 0;

    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields: serde_json::Map<String, serde_json::Value> = serde_json::from_str(line).ok()?;
        let field = |name: &str| fields.get(name).and_then(serde_json::Value::as_str);

        let matches = sizes.matching.iter().all(|(name, values)| {
            field(name).is_some_and(|value| values.iter().any(|allowed| allowed == value))
        });

        if matches {
            total += decimal_size(field(&sizes.size)?)?;
        }
    }

    Some(total)
}

/// A size such as `6.358GB (31%)` in bytes, in the decimal units of
/// `units.HumanSize`, which `docker system df` prints.
///  https://github.com/docker/cli/blob/01a20278d3603af41da9a1b62c0d942d67066672/cli/command/formatter/disk_usage.go#L302-L306
///  https://github.com/docker/go-units/blob/2bd057e7d15e38a5d66bd084ffe3619027c7b8b6/size.go#L36
fn decimal_size(text: &str) -> Option<u64> {
    let size = text.split_whitespace().next()?;
    let unit_start = size.find(|character: char| character.is_ascii_alphabetic())?;
    let (number, unit) = size.split_at(unit_start);

    let value: f64 = number.parse().ok()?;
    let (_, scale) = DECIMAL_UNITS.iter().find(|(name, _)| *name == unit)?;

    Some((value * scale).round() as u64)
}

/// The size and newest change of a file or tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measure {
    /// Allocated bytes on Unix, counting a hard-linked file once; the file
    /// length elsewhere.
    pub bytes: u64,
    pub newest: Option<SystemTime>,
}

/// Walk a file or tree without following symlinks. Any entry that cannot be
/// read fails the whole measure, since a partial size or age would offer an
/// item the age gate never saw.
pub fn measure(path: &Path) -> std::io::Result<Measure> {
    let mut total = Measure {
        bytes: 0,
        newest: None,
    };

    let mut seen_inodes = HashSet::new();
    let mut pending = vec![path.to_path_buf()];

    while let Some(current) = pending.pop() {
        let metadata = current.symlink_metadata()?;
        let modified = metadata.modified()?;
        total.newest = Some(total.newest.map_or(modified, |newest| newest.max(modified)));

        if metadata.is_dir() {
            for entry in std::fs::read_dir(&current)? {
                pending.push(entry?.path());
            }
        }

        total.bytes += allocated_bytes(&metadata, &mut seen_inodes);
    }

    Ok(total)
}

#[cfg(unix)]
fn allocated_bytes(metadata: &std::fs::Metadata, seen_inodes: &mut HashSet<(u64, u64)>) -> u64 {
    use std::os::unix::fs::MetadataExt;

    // `st_blocks` counts 512-byte units whatever the filesystem block size.
    //  https://man7.org/linux/man-pages/man7/inode.7.html
    const BLOCK_BYTES: u64 = 512;

    if metadata.nlink() > 1
        && !metadata.is_dir()
        && !seen_inodes.insert((metadata.dev(), metadata.ino()))
    {
        return 0;
    }

    metadata.blocks() * BLOCK_BYTES
}

#[cfg(not(unix))]
fn allocated_bytes(metadata: &std::fs::Metadata, _seen_inodes: &mut HashSet<(u64, u64)>) -> u64 {
    metadata.len()
}
