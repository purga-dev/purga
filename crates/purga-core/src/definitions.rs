//! Definition files: the schema v1 types, the YAML loader, the built-in and
//! user layers and the load-time checks.
//!
//! A definition describes one entity (a tool, service or system area) and
//! the targets it owns. Loading never touches the filesystem beyond reading
//! the files and never runs anything: every argv a definition names is
//! checked against the same [`CommandPolicy`] the executor applies, so a file
//! the executor would refuse is refused at load and by `purga lint`.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use include_dir::{Dir, include_dir};
use serde::{Deserialize, Serialize};

use crate::model::Risk;
use crate::validator::{CommandPolicy, CommandRole};

/// The only schema version this build reads.
pub const SCHEMA_VERSION: u32 = 1;

/// The placeholder a `run_tool` argv uses for one listed item.
pub const ITEM_PLACEHOLDER: &str = "{item}";

/// The closed set of bases a path template may start with.
pub const PATH_BASES: [&str; 5] = [HOME_BASE, CACHE_BASE, DATA_BASE, STATE_BASE, ROOT_BASE];

pub const HOME_BASE: &str = "{home}";
pub const CACHE_BASE: &str = "{cache}";
pub const DATA_BASE: &str = "{data}";
pub const STATE_BASE: &str = "{state}";
pub const ROOT_BASE: &str = "{root}";

const MAX_PROJECT_DEPTH: u32 = 32;

/// What fills `{item}` when a definition is checked, since the real items
/// exist only at scan time.
const ITEM_STAND_IN: &str = "item";

/// The built-in pack, embedded in the binary.
static BUILT_IN: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/definitions");

/// The user layer's folder inside `purga`'s config directory.
const USER_DEFINITIONS: &str = "definitions";

/// The extension of a definition file in a layer folder.
const DEFINITION_EXTENSION: &str = "yaml";

/// One definition file: an entity and the targets it owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    /// Must equal [`SCHEMA_VERSION`].
    pub schema: u32,
    /// Kebab-case, unique within a layer; a higher layer replaces a lower
    /// layer's definition with the same id.
    pub id: String,
    pub kind: Kind,
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Required: an entity that is not detected is hidden, and one that
    /// applies everywhere says `always`.
    pub detect: Detect,
    pub targets: Vec<Target>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Application,
    Service,
    Toolchain,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Detect {
    Always,
    /// Present when any probe answers.
    Any(Vec<Probe>),
}

/// A detection probe. Probes never run anything: a program is looked up on
/// `PATH`, a path is checked for existence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Probe {
    Program(String),
    Path(PathSpec),
}

/// Where a path comes from: a template, an environment variable, or the
/// answer of an allowed query command, each with a template fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PathSpec {
    Template(String),
    Env(EnvPath),
    Tool(ToolPath),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvPath {
    pub env: String,
    pub default: String,
    /// A relative path appended to the answer.
    #[serde(default)]
    pub join: Option<String>,
    /// Entries the tool writes; a folder the variable names is offered only
    /// when it holds one. A `*` component matches any one name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolPath {
    pub tool: Vec<String>,
    pub default: String,
    /// A relative path appended to the answer.
    #[serde(default)]
    pub join: Option<String>,
}

/// One cleanable thing an entity owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    pub label: String,
    /// Shown by `purga scan`; never empty.
    pub description: String,
    /// Required, with no default: see [`Risk`].
    pub risk: Risk,
    /// The systems this target applies to; never empty.
    pub os: Vec<Os>,
    /// Offer an item only when nothing in it changed for this many days.
    #[serde(default)]
    pub age_days: Option<u32>,
    /// Skip the target while any owner runs as the current user, and when
    /// that cannot be told.
    #[serde(default)]
    pub owners: Vec<Owner>,
    /// Run the clean tool, or `rm` on each item, through `sudo`.
    #[serde(default)]
    pub elevate: bool,
    pub select: Selector,
    pub clean: Clean,
    /// How a target with no items sizes what its tool would free.
    #[serde(default)]
    pub estimate: Option<Estimate>,
}

/// A read-only probe of what a `run_tool` clean frees, for a target with no
/// items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Estimate {
    /// The bytes of the files under the path, an unreadable entry skipped.
    Usage(Usage),
    /// The bytes of the files under every path a listing tool prints.
    ListedPaths(Vec<String>),
    /// The sum of a size field over the JSON lines a tool prints, counting a
    /// line only when each `matching` field holds one of its values.
    ToolSizes(ToolSizes),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolSizes {
    pub tool: Vec<String>,
    #[serde(default)]
    pub matching: BTreeMap<String, Vec<String>>,
    /// The string field holding each line's size with a decimal unit, such as `6.3GB`.
    pub size: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    pub path: PathSpec,
    /// What the tool leaves, taken off the usage.
    #[serde(default)]
    pub keep_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

impl Owner {
    /// The process name or command fragment.
    pub fn name(&self) -> &str {
        match self {
            Self::Process(name) | Self::Command(name) => name,
        }
    }
}

impl Os {
    /// The system this build runs on.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            return Self::Macos;
        }

        if cfg!(windows) {
            return Self::Windows;
        }

        Self::Linux
    }
}

/// A program whose run makes a target unsafe to clean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Owner {
    /// An exact process name.
    Process(String),
    /// A substring of a full command line; one starting with a letter or
    /// digit must not follow another there.
    Command(String),
}

/// How a target turns into items. A closed set the engine implements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Selector {
    /// No items: the target is one tool call.
    #[serde(rename = "none")]
    NoItems,
    /// The path itself is one item.
    Path(PathSpec),
    /// Every entry directly inside the directory, or the `join` path inside
    /// each, is an item.
    Children(Children),
    /// Version directories, keeping the newest and the one in use.
    Versions(Versions),
    /// Artifact directories found under project roots; a hidden directory
    /// is entered only when it holds a name `folders.yaml` lists, though a
    /// hidden artifact name always matches.
    Projects(Projects),
    /// Items are the lines an allowed listing command prints.
    ToolList(Vec<String>),
    /// Every folder directly inside the directory whose name the listing
    /// tool does not print.
    Unlisted(Unlisted),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Children {
    pub dir: PathSpec,
    /// A relative path inside each entry that is the item instead, when it
    /// is a folder and not a link.
    #[serde(default)]
    pub join: Option<String>,
    /// A tool printing the names of the entries in use, one per line; an
    /// entry it prints waits.
    #[serde(default)]
    pub busy_if_listed_by: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unlisted {
    pub dir: PathSpec,
    /// A tool printing the names or full paths to keep, one per line, a full
    /// path keeping the folder of its last part and every folder it lies in
    /// once links are resolved, even before it or its link's target exists;
    /// printing none holds the target back.
    pub listed_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Versions {
    pub dir: PathSpec,
    pub keep_newest: u32,
    /// A launcher on `PATH` whose resolved path names the version in use.
    #[serde(default)]
    pub keep_launcher: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projects {
    pub roots: Vec<PathSpec>,
    pub depth: u32,
    /// Directory names that are artifacts wherever they appear.
    pub names: Vec<String>,
    /// Directory names that are artifacts only beside a marker file.
    #[serde(default)]
    pub guarded: Vec<Guard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    pub name: String,
    pub marker: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Clean {
    /// Remove each item for good.
    Delete,
    /// Run an allowed command; `{item}` stands for one listed item.
    RunTool(Vec<String>),
}

/// Why a parsed definition is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    #[error("schema {0} is not supported, only {SCHEMA_VERSION}")]
    Schema(u32),
    #[error("id `{0}` is not kebab-case")]
    Id(String),
    #[error("tag `{0}` is not kebab-case")]
    Tag(String),
    #[error("`{0}` is empty")]
    Empty(&'static str),
    #[error("target id `{0}` appears twice")]
    DuplicateTarget(String),
    #[error("target `{target}`: {reason}")]
    Target {
        target: String,
        reason: TargetInvalid,
    },
    #[error("detect: program `{0}` must be a bare name")]
    Program(String),
    #[error("detect: {0}")]
    Detect(PathInvalid),
    #[error("detect: a path probe never runs a tool")]
    ProbeRunsTool,
}

/// Why one target of a definition is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TargetInvalid {
    #[error("`{0}` is empty")]
    Empty(&'static str),
    #[error("a `tool_list` target cleans with a `run_tool` that names `{ITEM_PLACEHOLDER}`")]
    ListWithoutItem,
    #[error("`{ITEM_PLACEHOLDER}` appears, but only a `tool_list` target has items to fill it")]
    ItemWithoutList,
    #[error("a target with no items cleans with `run_tool`")]
    NoItemsWithoutTool,
    #[error("only a target with no items takes an `estimate`")]
    EstimateWithItems,
    #[error("a `children`, `unlisted`, `versions` or `projects` target cleans with `delete`")]
    ToolWithPathItems,
    #[error("argv `{argv}` is refused: {reason}")]
    Command {
        argv: String,
        reason: crate::validator::ValidationError,
    },
    #[error("argv `{argv}` is `{}` in a built-in definition, so its `risk` can't be lower", floor.name())]
    RiskBelowBuiltIn { argv: String, floor: Risk },
    #[error("name `{0}` must be a single path component")]
    Name(String),
    #[error("projects depth {0} is outside 1 to {MAX_PROJECT_DEPTH}")]
    Depth(u32),
    #[error("{0}")]
    Path(PathInvalid),
}

/// Why a path template is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathInvalid {
    #[error("template `{0}` does not start with one of {PATH_BASES:?}")]
    Base(String),
    #[error("template `{0}` has a `..` component")]
    Traversal(String),
    #[error("template `{0}` has a placeholder after its base")]
    Placeholder(String),
    #[error("join `{0}` must name a folder inside, with no `..` and no placeholder")]
    Join(String),
    #[error("environment variable name `{0}` is not `[A-Z0-9_]+`")]
    Env(String),
    #[error(
        "a `path` from `{0}` with no `join` needs `markers`, entries the tool writes there, as in `path: {{ env: {0}, default: ..., markers: [cache.db] }}`"
    )]
    MarkersMissing(String),
    #[error(
        "marker `{0}` must be a relative path with no `..`, no `.`, no placeholder and no last `*`"
    )]
    Marker(String),
    #[error(
        "`markers` is read only on a target's `path` from an environment variable with no `join`"
    )]
    MarkersUnused,
    #[error("a `dir` from `{0}` needs a `join` naming the folder the tool writes inside it")]
    DirWithoutJoin(String),
}

/// Which layer a definition was read from, lowest precedence first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    BuiltIn,
    User,
}

impl fmt::Display for Layer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::BuiltIn => "built-in",
            Self::User => "user",
        };

        formatter.write_str(name)
    }
}

/// Where a definition came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Origin {
    pub layer: Layer,
    pub file: String,
}

impl fmt::Display for Origin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.layer, self.file)
    }
}

/// A file that was reported and skipped; loading carries on without it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadProblem {
    #[error("{origin}: cannot read: {message}")]
    Read { origin: Origin, message: String },
    #[error("{origin}: cannot parse: {message}")]
    Parse { origin: Origin, message: String },
    #[error("{origin}: {reason}")]
    Invalid { origin: Origin, reason: Invalid },
    #[error("{origin}: id `{id}` is already defined by {first} in the same layer")]
    DuplicateId {
        origin: Origin,
        id: String,
        first: Origin,
    },
}

/// A definition that loaded, with the layer and file it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub definition: Definition,
    pub origin: Origin,
}

/// The merged result of every layer.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    /// One definition per id, the highest layer's, sorted by id.
    pub definitions: Vec<Loaded>,
    pub problems: Vec<LoadProblem>,
}

/// The text of one definition file.
#[derive(Debug, Clone)]
pub struct Source {
    pub origin: Origin,
    pub text: String,
}

/// The files of one layer directory, and the ones that could not be read.
#[derive(Debug, Clone, Default)]
pub struct LayerFiles {
    pub sources: Vec<Source>,
    pub problems: Vec<LoadProblem>,
}

/// Parse one definition file without checking it.
fn parse(text: &str) -> Result<Definition, serde_saphyr::Error> {
    let mut options = serde_saphyr::Options::default();
    // YAML 1.1 reads `no` and `on` as booleans, so a target named `no`
    //  would silently become `false`.
    //  https://yaml.org/type/bool.html
    options.strict_booleans = true;

    serde_saphyr::from_str_with_options(text, options)
}

impl Definition {
    /// The load-time checks: everything the executor would refuse later,
    /// refused now.
    pub fn check(&self, commands: &CommandPolicy) -> Result<(), Invalid> {
        if self.schema != SCHEMA_VERSION {
            return Err(Invalid::Schema(self.schema));
        }

        if !is_kebab(&self.id) {
            return Err(Invalid::Id(self.id.clone()));
        }

        if self.name.trim().is_empty() {
            return Err(Invalid::Empty("name"));
        }

        if let Some(tag) = self.tags.iter().find(|tag| !is_kebab(tag)) {
            return Err(Invalid::Tag(tag.clone()));
        }

        self.check_detect()?;

        if self.targets.is_empty() {
            return Err(Invalid::Empty("targets"));
        }

        let mut seen = HashSet::new();
        for target in &self.targets {
            if !seen.insert(target.id.as_str()) {
                return Err(Invalid::DuplicateTarget(target.id.clone()));
            }

            target.check(commands).map_err(|reason| Invalid::Target {
                target: target.id.clone(),
                reason,
            })?;
        }

        Ok(())
    }

    fn check_detect(&self) -> Result<(), Invalid> {
        let Detect::Any(probes) = &self.detect else {
            return Ok(());
        };

        if probes.is_empty() {
            return Err(Invalid::Empty("detect.any"));
        }

        for probe in probes {
            check_probe(probe)?;
        }

        Ok(())
    }
}

fn check_probe(probe: &Probe) -> Result<(), Invalid> {
    match probe {
        Probe::Program(program) if !is_component(program) => Err(Invalid::Program(program.clone())),
        Probe::Program(_) => Ok(()),
        Probe::Path(PathSpec::Tool(_)) => Err(Invalid::ProbeRunsTool),
        Probe::Path(spec) if has_markers(spec) => Err(Invalid::Detect(PathInvalid::MarkersUnused)),
        Probe::Path(spec) => check_path_spec(spec).map_err(Invalid::Detect),
    }
}

/// A command a target names, with when it may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetCommand<'target> {
    pub role: CommandRole,
    pub argv: &'target [String],
}

impl Target {
    /// Every command the target names.
    pub fn commands(&self) -> Vec<TargetCommand<'_>> {
        let mut queries: Vec<&[String]> = self
            .path_specs()
            .into_iter()
            .filter_map(|spec| match spec {
                PathSpec::Tool(tool_path) => Some(tool_path.tool.as_slice()),
                PathSpec::Template(_) | PathSpec::Env(_) => None,
            })
            .collect();

        match &self.select {
            Selector::ToolList(argv) => queries.push(argv),
            Selector::Unlisted(unlisted) => queries.push(&unlisted.listed_by),
            Selector::Children(children) => queries.extend(children.busy_if_listed_by.as_deref()),
            Selector::NoItems
            | Selector::Path(_)
            | Selector::Versions(_)
            | Selector::Projects(_) => {}
        }

        match &self.estimate {
            Some(Estimate::ListedPaths(argv)) => queries.push(argv),
            Some(Estimate::ToolSizes(sizes)) => queries.push(&sizes.tool),
            Some(Estimate::Usage(_)) | None => {}
        }

        let mut commands: Vec<TargetCommand<'_>> = queries
            .into_iter()
            .map(|argv| TargetCommand {
                role: CommandRole::Query,
                argv,
            })
            .collect();

        if let Clean::RunTool(argv) = &self.clean {
            commands.push(TargetCommand {
                role: CommandRole::Clean,
                argv,
            });
        }

        commands
    }

    fn path_specs(&self) -> Vec<&PathSpec> {
        let mut specs = match &self.select {
            Selector::NoItems | Selector::ToolList(_) => Vec::new(),
            Selector::Path(spec) => vec![spec],
            Selector::Children(children) => vec![&children.dir],
            Selector::Unlisted(unlisted) => vec![&unlisted.dir],
            Selector::Versions(versions) => vec![&versions.dir],
            Selector::Projects(projects) => projects.roots.iter().collect(),
        };

        if let Some(Estimate::Usage(usage)) = &self.estimate {
            specs.push(&usage.path);
        }

        specs
    }

    /// A `path` from a variable with no `join` names the folder itself, so it
    /// needs markers; nowhere else are they read.
    fn check_markers(&self) -> Result<(), PathInvalid> {
        if let Selector::Path(PathSpec::Env(env_path)) = &self.select
            && env_path.join.is_none()
        {
            if env_path.markers.is_empty() {
                return Err(PathInvalid::MarkersMissing(env_path.env.clone()));
            }

            for marker in &env_path.markers {
                check_marker(marker)?;
            }

            return Ok(());
        }

        let dir = match &self.select {
            Selector::Children(children) => Some(&children.dir),
            Selector::Unlisted(unlisted) => Some(&unlisted.dir),
            Selector::Versions(versions) => Some(&versions.dir),
            _ => None,
        };

        if let Some(PathSpec::Env(env_path)) = dir
            && env_path.join.is_none()
        {
            return Err(PathInvalid::DirWithoutJoin(env_path.env.clone()));
        }

        if self.path_specs().into_iter().any(has_markers) {
            return Err(PathInvalid::MarkersUnused);
        }

        Ok(())
    }

    fn check(&self, commands: &CommandPolicy) -> Result<(), TargetInvalid> {
        if !is_kebab(&self.id) {
            return Err(TargetInvalid::Name(self.id.clone()));
        }

        for (field, value) in [("label", &self.label), ("description", &self.description)] {
            if value.trim().is_empty() {
                return Err(TargetInvalid::Empty(field));
            }
        }

        if self.os.is_empty() {
            return Err(TargetInvalid::Empty("os"));
        }

        if self.estimate.is_some() && self.select != Selector::NoItems {
            return Err(TargetInvalid::EstimateWithItems);
        }

        self.check_owners()?;
        self.check_clean()?;
        self.check_selector()?;

        for spec in self.path_specs() {
            check_path_spec(spec).map_err(TargetInvalid::Path)?;
        }

        self.check_markers().map_err(TargetInvalid::Path)?;

        for TargetCommand { role, argv } in self.commands() {
            let filled = fill_item(argv, ITEM_STAND_IN);
            let refused = |reason| TargetInvalid::Command {
                argv: argv.join(" "),
                reason,
            };

            commands.check(role, &filled).map_err(refused)?;

            if role != CommandRole::Clean {
                continue;
            }

            if self.elevate {
                commands.check_elevation(&filled).map_err(refused)?;
            }

            if let Some(floor) = commands.risk_floor(&filled)
                && floor > self.risk
            {
                return Err(TargetInvalid::RiskBelowBuiltIn {
                    argv: argv.join(" "),
                    floor,
                });
            }
        }

        Ok(())
    }

    fn check_owners(&self) -> Result<(), TargetInvalid> {
        let empty_owner = self
            .owners
            .iter()
            .any(|owner| owner.name().trim().is_empty());

        if empty_owner {
            return Err(TargetInvalid::Empty("owners"));
        }

        Ok(())
    }

    fn check_clean(&self) -> Result<(), TargetInvalid> {
        let is_list = matches!(self.select, Selector::ToolList(_));
        let Clean::RunTool(argv) = &self.clean else {
            if is_list {
                return Err(TargetInvalid::ListWithoutItem);
            }

            if self.select == Selector::NoItems {
                return Err(TargetInvalid::NoItemsWithoutTool);
            }

            return Ok(());
        };

        let path_items = matches!(
            self.select,
            Selector::Children(_)
                | Selector::Unlisted(_)
                | Selector::Versions(_)
                | Selector::Projects(_)
        );

        if path_items {
            return Err(TargetInvalid::ToolWithPathItems);
        }

        let names_item = argv.iter().any(|argument| argument == ITEM_PLACEHOLDER);
        if is_list && !names_item {
            return Err(TargetInvalid::ListWithoutItem);
        }

        if !is_list && names_item {
            return Err(TargetInvalid::ItemWithoutList);
        }

        Ok(())
    }

    fn check_selector(&self) -> Result<(), TargetInvalid> {
        match &self.select {
            Selector::Children(children) => {
                check_join(children.join.as_deref()).map_err(TargetInvalid::Path)
            }
            Selector::Versions(versions) => check_versions(versions),
            Selector::Projects(projects) => check_projects(projects),
            Selector::NoItems
            | Selector::Path(_)
            | Selector::ToolList(_)
            | Selector::Unlisted(_) => Ok(()),
        }
    }
}

fn check_versions(versions: &Versions) -> Result<(), TargetInvalid> {
    if let Some(launcher) = &versions.keep_launcher
        && !is_component(launcher)
    {
        return Err(TargetInvalid::Name(launcher.clone()));
    }

    Ok(())
}

fn check_projects(projects: &Projects) -> Result<(), TargetInvalid> {
    if !(1..=MAX_PROJECT_DEPTH).contains(&projects.depth) {
        return Err(TargetInvalid::Depth(projects.depth));
    }

    if projects.roots.is_empty() {
        return Err(TargetInvalid::Empty("projects.roots"));
    }

    if projects.names.is_empty() && projects.guarded.is_empty() {
        return Err(TargetInvalid::Empty("projects.names"));
    }

    let guarded_names = projects
        .guarded
        .iter()
        .flat_map(|guard| [&guard.name, &guard.marker]);

    if let Some(name) = projects
        .names
        .iter()
        .chain(guarded_names)
        .find(|name| !is_component(name))
    {
        return Err(TargetInvalid::Name(name.clone()));
    }

    Ok(())
}

/// The argv with every `{item}` replaced by one listed item.
pub fn fill_item(argv: &[String], item: &str) -> Vec<String> {
    argv.iter()
        .map(|argument| {
            if argument == ITEM_PLACEHOLDER {
                return item.to_owned();
            }

            argument.clone()
        })
        .collect()
}

fn check_path_spec(spec: &PathSpec) -> Result<(), PathInvalid> {
    match spec {
        PathSpec::Template(template) => check_template(template),
        PathSpec::Env(env_path) => {
            let valid_name = !env_path.env.is_empty()
                && env_path.env.chars().all(|character| {
                    character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
                });

            if !valid_name {
                return Err(PathInvalid::Env(env_path.env.clone()));
            }

            check_template(&env_path.default)?;

            check_join(env_path.join.as_deref())
        }
        PathSpec::Tool(tool_path) => {
            check_template(&tool_path.default)?;

            check_join(tool_path.join.as_deref())
        }
    }
}

fn has_markers(spec: &PathSpec) -> bool {
    matches!(spec, PathSpec::Env(env_path) if !env_path.markers.is_empty())
}

/// A marker names an entry below the folder; one that `.` or a last `*`
/// would match in any folder is refused, as it would offer every folder.
fn check_marker(marker: &str) -> Result<(), PathInvalid> {
    let matches_anything = marker.split(['/', '\\']).any(|segment| segment == ".")
        || marker.rsplit(['/', '\\']).next() == Some("*");

    if matches_anything || check_join(Some(marker)).is_err() {
        return Err(PathInvalid::Marker(marker.to_owned()));
    }

    Ok(())
}

fn check_join(join: Option<&str>) -> Result<(), PathInvalid> {
    let Some(join) = join else {
        return Ok(());
    };

    let segments = || join.split(['/', '\\']);
    let valid = !join.contains(['{', '}', ':', '\0'])
        && segments().all(|segment| !segment.is_empty() && segment != "..")
        && !segments().all(|segment| segment == ".");

    if !valid {
        return Err(PathInvalid::Join(join.to_owned()));
    }

    Ok(())
}

fn check_template(template: &str) -> Result<(), PathInvalid> {
    let Some(rest) = PATH_BASES
        .iter()
        .find_map(|base| template.strip_prefix(base))
    else {
        return Err(PathInvalid::Base(template.to_owned()));
    };

    if !rest.is_empty() && !rest.starts_with('/') {
        return Err(PathInvalid::Base(template.to_owned()));
    }

    if rest.split(['/', '\\']).any(|segment| segment == "..") {
        return Err(PathInvalid::Traversal(template.to_owned()));
    }

    if rest.contains(['{', '}']) {
        return Err(PathInvalid::Placeholder(template.to_owned()));
    }

    Ok(())
}

fn is_kebab(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
        && value.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

/// A single file or directory name: no separator, not `.` or `..`, and no
/// colon on Windows, where `C:name` names a drive.
fn is_component(value: &str) -> bool {
    !value.trim().is_empty()
        && value != "."
        && value != ".."
        && !value.contains(['/', '\\', '\0'])
        && !(cfg!(windows) && value.contains(':'))
}

/// Merge the layers: parse, check, report and skip bad files, then let a
/// higher layer's definition replace a lower one with the same id.
pub fn load(sources: Vec<Source>, commands: &CommandPolicy) -> Catalog {
    merge(sources.into_iter().map(parsed), commands, Vec::new())
}

type Parsed = (Origin, Result<Definition, String>);

fn parsed(source: Source) -> Parsed {
    (
        source.origin,
        parse(&source.text).map_err(|error| error.to_string()),
    )
}

// Only embedded bytes are immutable. Keep parse failures too, so lint and
// installed loads report them in the same order as a fresh parse.
static BUILT_INS: LazyLock<Vec<Parsed>> =
    LazyLock::new(|| built_in_sources().into_iter().map(parsed).collect());

fn merge(
    sources: impl Iterator<Item = Parsed>,
    commands: &CommandPolicy,
    mut problems: Vec<LoadProblem>,
) -> Catalog {
    let mut by_layer: BTreeMap<Layer, BTreeMap<String, Loaded>> = BTreeMap::new();

    for (origin, result) in sources {
        let definition = match result {
            Ok(definition) => definition,
            Err(message) => {
                problems.push(LoadProblem::Parse { origin, message });
                continue;
            }
        };

        if let Err(reason) = definition.check(commands) {
            problems.push(LoadProblem::Invalid { origin, reason });
            continue;
        }

        let layer = by_layer.entry(origin.layer).or_default();
        if let Some(first) = layer.get(&definition.id) {
            problems.push(LoadProblem::DuplicateId {
                id: definition.id,
                first: first.origin.clone(),
                origin,
            });

            continue;
        }

        layer.insert(definition.id.clone(), Loaded { definition, origin });
    }

    let mut merged: BTreeMap<String, Loaded> = BTreeMap::new();
    for layer in by_layer.into_values() {
        for (id, loaded) in layer {
            merged.insert(id, loaded);
        }
    }

    Catalog {
        definitions: merged.into_values().collect(),
        problems,
    }
}

/// The built-in pack as sources, sorted by file name.
pub fn built_in_sources() -> Vec<Source> {
    let mut sources: Vec<Source> = BUILT_IN
        .files()
        .map(|file| Source {
            origin: Origin {
                layer: Layer::BuiltIn,
                file: file.path().display().to_string(),
            },
            text: String::from_utf8_lossy(file.contents()).into_owned(),
        })
        .collect();

    sources.sort_by(|left, right| left.origin.file.cmp(&right.origin.file));

    sources
}

/// The parsed built-in definitions; a file that does not parse is left out
/// here and reported by [`load`].
pub fn built_in_definitions() -> Vec<Definition> {
    embedded().cloned().collect()
}

pub(crate) fn embedded() -> impl Iterator<Item = &'static Definition> {
    BUILT_INS
        .iter()
        .filter_map(|(_, result)| result.as_ref().ok())
}

/// Read every `*.yaml` file directly inside `directory`, sorted by name, so
/// duplicate ids resolve the same way on every run. A missing directory is
/// an empty layer, not a problem.
pub fn read_layer(layer: Layer, directory: &Path) -> LayerFiles {
    let origin = |file: &Path| Origin {
        layer,
        file: file.display().to_string(),
    };

    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return LayerFiles::default();
        }
        Err(error) => {
            let problem = LoadProblem::Read {
                origin: origin(directory),
                message: error.to_string(),
            };

            return LayerFiles {
                sources: Vec::new(),
                problems: vec![problem],
            };
        }
    };

    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == DEFINITION_EXTENSION)
        })
        .collect();

    files.sort();

    let mut sources = Vec::new();
    let mut problems = Vec::new();
    for file in files {
        match std::fs::read_to_string(&file) {
            Ok(text) => sources.push(Source {
                origin: origin(&file),
                text,
            }),
            Err(error) => problems.push(LoadProblem::Read {
                origin: origin(&file),
                message: error.to_string(),
            }),
        }
    }

    LayerFiles { sources, problems }
}

/// The built-in definitions and the user layer in `config`, `purga`'s config
/// directory; a bad file is a problem in the catalog, never a stop.
pub fn load_installed(config: &Path) -> Catalog {
    let user = read_layer(Layer::User, &config.join(USER_DEFINITIONS));
    let sources = BUILT_INS
        .iter()
        .cloned()
        .chain(user.sources.into_iter().map(parsed));
    merge(sources, &CommandPolicy::built_in(), user.problems)
}

/// The loaded catalog, the files that could not be read listed first.
pub fn load_with_problems(sources: Vec<Source>, problems: Vec<LoadProblem>) -> Catalog {
    merge(
        sources.into_iter().map(parsed),
        &CommandPolicy::built_in(),
        problems,
    )
}
