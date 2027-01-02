//! The command/path validator: `purga`'s hard safety floor.
//!
//! Every destructive operation is checked here immediately before execution,
//! regardless of what a selection file or a definition claims.
//! The policy is default-deny: a path is deletable only under an explicit
//! allow anchor, and a command is runnable only if a built-in definition
//! runs it in the same role.
//!
//! Path checks are lexical, apart from denying where a linked denied folder
//! leads, so `~/.config` linked into a dotfiles folder keeps it safe. The
//! apply layer must re-check the canonicalized (symlink-resolved) path
//! against the same policy before touching the filesystem: a symlink inside
//! an allowed directory can point at a denied one, and only canonicalization
//! catches that.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use serde::Deserialize;

use crate::definitions::{self, ITEM_PLACEHOLDER, Target};
use crate::host::Host;
use crate::model::{Action, Risk};
use crate::places::Places;

/// Why a path or command was rejected. Carries enough context to log and to
/// show the user, without ever needing to re-derive it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("path is empty")]
    EmptyPath,
    #[error("path is not absolute: {0}")]
    NotAbsolute(String),
    #[error("path contains a NUL byte")]
    NulByte,
    #[error("path contains a parent-directory (`..`) component: {0}")]
    ParentTraversal(String),
    #[error("path `{path}` is denied by policy prefix `{matched_prefix}`")]
    DeniedPath {
        path: String,
        matched_prefix: String,
    },
    #[error("path `{0}` is a policy anchor itself and can never be removed")]
    AnchorItself(String),

    #[error("command is empty")]
    EmptyCommand,
    #[error("program `{0}` must be a bare name, not a path")]
    ProgramWithPath(String),
    #[error("argument `{0}` contains a forbidden character")]
    ForbiddenCharacter(String),
    #[error("argument `{0}` contains a parent-directory (`..`) path component")]
    ArgumentTraversal(String),
    #[error("command `{0}` is not one the built-in definitions run")]
    CommandNotAllowed(String),
    #[error("command `{0}` is not one the built-in definitions run with `sudo`")]
    ElevationNotAllowed(String),
}

const SAFETY: &str = include_str!("../safety.yaml");

static FLOOR: LazyLock<Option<Floor>> = LazyLock::new(|| serde_saphyr::from_str(SAFETY).ok());

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Floor {
    denied_in_home: Vec<String>,
    denied_variables: Vec<String>,
    elevated_allowed: Vec<String>,
    elevation: Elevation,
}

/// The commands an elevated clean runs, from the `elevation` section of
/// [`SAFETY`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Elevation {
    pub prefix: Vec<String>,
    pub delete: Vec<String>,
    pub validate: Vec<String>,
}

/// The `denied_variables` of [`SAFETY`]; none when it doesn't parse, when
/// every path is refused anyway.
pub(crate) fn denied_variables() -> &'static [String] {
    FLOOR
        .as_ref()
        .map_or(&[], |floor| floor.denied_variables.as_slice())
}

/// The `elevation` section of [`SAFETY`]; `None` when it doesn't parse, so
/// nothing runs elevated.
pub(crate) fn elevation() -> Option<&'static Elevation> {
    FLOOR.as_ref().map(|floor| &floor.elevation)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Allow,
    Deny,
}

#[derive(Debug, Clone)]
struct PathRule {
    prefix: PathBuf,
    verdict: Verdict,
}

impl PathRule {
    /// Whether `inner` lies in `outer`. macOS and Windows disks ignore case
    /// by default, so there a deny rule matches in any case; an allow rule
    /// always matches exactly, so folding never allows more. Uppercasing
    /// first folds more letters together than lowercasing alone (`ſ` with
    /// `s`, `ı` with `i`), which can only refuse more.
    /// <https://support.apple.com/guide/disk-utility/file-system-formats-dsku19ed921c/mac>
    /// <https://learn.microsoft.com/en-us/windows/wsl/case-sensitivity>
    fn contains(&self, outer: &Path, inner: &Path) -> bool {
        if self.verdict == Verdict::Allow || !cfg!(any(target_os = "macos", windows)) {
            return inner.starts_with(outer);
        }

        let folded = |path: &Path| -> Vec<String> {
            path.components()
                .map(|component| {
                    component
                        .as_os_str()
                        .to_string_lossy()
                        .to_uppercase()
                        .to_lowercase()
                })
                .collect()
        };

        folded(inner).starts_with(&folded(outer))
    }
}

/// Longest-prefix-wins path policy: a more specific rule overrides a less
/// specific one.
#[derive(Debug, Clone)]
pub struct PathPolicy {
    rules: Vec<PathRule>,
}

impl PathPolicy {
    /// The built-in policy. `home` is injected (never read from the
    /// environment here) so tests are deterministic and the policy is
    /// inspectable for any hypothetical home location.
    pub fn with_defaults(home: &Path, places: &Places) -> Self {
        Self::with_floor(home, places, FLOOR.as_ref())
    }

    /// The policy over `floor`; with none, every path is refused.
    fn with_floor(home: &Path, places: &Places, floor: Option<&Floor>) -> Self {
        assert!(
            home.is_absolute() && home.parent().is_some(),
            "home anchor must be an absolute folder below the filesystem root"
        );

        let mut policy = Self { rules: Vec::new() };
        let Some(floor) = floor else {
            return policy;
        };

        policy.allow(home);

        for denied in &floor.denied_in_home {
            let path = home.join(denied);
            if let Ok(target) = fs::canonicalize(&path) {
                policy.deny(&target);
            }

            policy.deny(&path);
        }

        for denied in &places.denied {
            policy.deny(denied);
        }

        policy.deny(&places.config);
        policy.deny(&places.state);

        policy
    }

    /// The `elevated_allowed` folders of `safety.yaml` on a unix system,
    /// nothing elsewhere.
    pub fn elevated() -> Self {
        let mut policy = Self { rules: Vec::new() };
        if cfg!(unix)
            && let Some(floor) = FLOOR.as_ref()
        {
            for allowed in &floor.elevated_allowed {
                policy.allow(Path::new(allowed));
            }
        }

        policy
    }

    fn allow(&mut self, prefix: &Path) {
        self.rules.push(PathRule {
            prefix: prefix.to_path_buf(),
            verdict: Verdict::Allow,
        });
    }

    fn deny(&mut self, prefix: &Path) {
        self.rules.push(PathRule {
            prefix: prefix.to_path_buf(),
            verdict: Verdict::Deny,
        });
    }

    /// Lexically validate `path` for destructive use.
    pub fn check(&self, path: &Path) -> Result<(), ValidationError> {
        let display = path.display().to_string();
        if path.as_os_str().is_empty() {
            return Err(ValidationError::EmptyPath);
        }
        if path.as_os_str().as_encoded_bytes().contains(&0) {
            return Err(ValidationError::NulByte);
        }
        if !path.is_absolute() {
            return Err(ValidationError::NotAbsolute(display));
        }

        // `..` is rejected outright instead of being normalized away:
        //  lexical normalization of `a/b/../c` is wrong in the presence of
        //  symlinks (`a/b` may point elsewhere), so `purga` refuses the input
        //  and lets the caller resolve the real path first.
        if path
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return Err(ValidationError::ParentTraversal(display));
        }

        let best_match = self
            .rules
            .iter()
            .filter(|rule| rule.contains(&rule.prefix, path))
            .max_by_key(|rule| rule.prefix.components().count());

        let Some(rule) = best_match else {
            return Err(ValidationError::DeniedPath {
                path: display,
                matched_prefix: String::from("<no matching rule>"),
            });
        };

        if rule.verdict == Verdict::Deny {
            return Err(ValidationError::DeniedPath {
                path: display,
                matched_prefix: rule.prefix.display().to_string(),
            });
        }

        // An allow anchor authorizes contents strictly below it, never the anchor itself.
        if path.components().eq(rule.prefix.components()) {
            return Err(ValidationError::AnchorItself(display));
        }

        // Removing a folder removes every denied path inside it.
        if let Some(denied) = self
            .rules
            .iter()
            .find(|rule| rule.verdict == Verdict::Deny && rule.contains(path, &rule.prefix))
        {
            return Err(ValidationError::DeniedPath {
                path: display,
                matched_prefix: denied.prefix.display().to_string(),
            });
        }

        Ok(())
    }
}

/// When a command may run: a query runs during the scan and changes
/// nothing, a clean runs only in `clean` and `apply`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRole {
    Query,
    Clean,
}

/// Characters that end the argument's life regardless of context. `purga`
/// execs argv directly (never through a shell), so these have no legitimate
/// use in tool arguments; rejecting them is pure defense in depth against a
/// definition or selection file smuggling shell syntax toward a future bug.
const FORBIDDEN_ARGUMENT_CHARACTERS: [char; 10] =
    [';', '|', '&', '`', '$', '<', '>', '\n', '\r', '\0'];

/// The commands `purga` may run: exactly the ones the built-in definitions
/// name, each in its role, so a user definition can run nothing else. An
/// `{item}` in a command stands for one argument that is not a flag.
#[derive(Debug, Clone)]
pub struct CommandPolicy {
    commands: Vec<AllowedCommand>,
}

/// A command a built-in target names, with the rights and risk it runs at.
#[derive(Debug, Clone)]
struct AllowedCommand {
    role: CommandRole,
    argv: Vec<String>,
    elevate: bool,
    risk: Risk,
}

impl CommandPolicy {
    pub fn built_in() -> Self {
        let commands = definitions::built_in_definitions()
            .iter()
            .flat_map(|definition| &definition.targets)
            .flat_map(|target: &Target| {
                target.commands().into_iter().map(|command| AllowedCommand {
                    role: command.role,
                    argv: command.argv.to_vec(),
                    elevate: target.elevate,
                    risk: target.risk,
                })
            })
            .collect();

        Self { commands }
    }

    /// The built-in clean commands `argv` fills.
    fn cleans(&self, argv: &[String]) -> impl Iterator<Item = &AllowedCommand> {
        self.commands
            .iter()
            .filter(move |allowed| allowed.role == CommandRole::Clean && fills(&allowed.argv, argv))
    }

    /// Refuse `sudo` for a clean command no built-in target runs with it.
    pub(crate) fn check_elevation(&self, argv: &[String]) -> Result<(), ValidationError> {
        if !self.cleans(argv).any(|allowed| allowed.elevate) {
            return Err(ValidationError::ElevationNotAllowed(argv.join(" ")));
        }

        Ok(())
    }

    /// The highest risk a built-in target cleans with `argv` at, the least
    /// a definition of your own may give it.
    pub(crate) fn risk_floor(&self, argv: &[String]) -> Option<Risk> {
        self.cleans(argv).map(|allowed| allowed.risk).max()
    }

    /// Validate a full argv (`argv[0]` is the program) for `role`.
    pub fn check(&self, role: CommandRole, argv: &[String]) -> Result<(), ValidationError> {
        let Some((program, arguments)) = argv.split_first() else {
            return Err(ValidationError::EmptyCommand);
        };

        if program.contains('/') || program.contains('\\') {
            // A caller-supplied absolute program path would bypass PATH
            //  resolution and could point anywhere (e.g. a definition shipping
            //  `/tmp/evil` named "myapp"). Bare names only.
            return Err(ValidationError::ProgramWithPath(program.clone()));
        }

        for argument in arguments {
            if argument.contains(FORBIDDEN_ARGUMENT_CHARACTERS) {
                return Err(ValidationError::ForbiddenCharacter(argument.clone()));
            }
            if argument.split(['/', '\\']).any(|segment| segment == "..") {
                return Err(ValidationError::ArgumentTraversal(argument.clone()));
            }
        }

        let allowed = self
            .commands
            .iter()
            .any(|allowed| allowed.role == role && fills(&allowed.argv, argv));

        if !allowed {
            return Err(ValidationError::CommandNotAllowed(argv.join(" ")));
        }

        Ok(())
    }
}

/// Whether `argv` is `command` with each `{item}` filled as
/// [`CommandPolicy`] says.
fn fills(command: &[String], argv: &[String]) -> bool {
    command.len() == argv.len()
        && command.iter().zip(argv).all(|(expected, actual)| {
            if expected == ITEM_PLACEHOLDER {
                return !actual.is_empty() && !actual.starts_with('-');
            }

            actual == expected
        })
}

/// The combined validator every action passes through right before execution.
#[derive(Debug, Clone)]
pub struct Validator {
    pub paths: PathPolicy,
    /// Where a `delete` of a target with `elevate: true` may remove, run
    /// through `sudo`: only the `elevated_allowed` folders of `safety.yaml`, never home.
    pub elevated_paths: PathPolicy,
    pub commands: CommandPolicy,
}

impl Validator {
    /// The policy for the host's home and `purga`'s own places on it.
    pub fn for_host(host: &dyn Host) -> Self {
        Self::with_defaults(host.home(), &Places::for_host(host))
    }

    pub fn with_defaults(home: &Path, places: &Places) -> Self {
        Self {
            paths: PathPolicy::with_defaults(home, places),
            elevated_paths: PathPolicy::elevated(),
            commands: CommandPolicy::built_in(),
        }
    }

    pub fn check_action(&self, action: &Action) -> Result<(), ValidationError> {
        match action {
            Action::RunTool { argv } => self.commands.check(CommandRole::Clean, argv),
            Action::Delete { path } => self.paths.check(path),
        }
    }

    /// The check for an action of an elevated target: a tool a built-in
    /// target runs with `sudo`, or a `delete` under [`Self::elevated_paths`] alone.
    pub fn check_elevated(&self, action: &Action) -> Result<(), ValidationError> {
        match action {
            Action::RunTool { argv } => self
                .commands
                .check(CommandRole::Clean, argv)
                .and_then(|()| self.commands.check_elevation(argv)),
            Action::Delete { path } => self.elevated_paths.check(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{PathPolicy, ValidationError};
    use crate::places::Places;

    #[test]
    fn a_safety_file_that_does_not_parse_refuses_every_path() {
        let home = if cfg!(windows) {
            r"C:\Users\user"
        } else {
            "/home/user"
        };

        let places = Places {
            config: Path::new(home).join("config"),
            state: Path::new(home).join("state"),
            denied: Vec::new(),
        };

        let policy = PathPolicy::with_floor(Path::new(home), &places, None);
        let cache = PathBuf::from(home).join(".cache").join("sample");

        assert!(matches!(
            policy.check(&cache),
            Err(ValidationError::DeniedPath { .. })
        ));
    }
}
