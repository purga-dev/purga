//! Where the base folders and `purga`'s own files are on each system, read
//! from `folders.yaml`.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::Deserialize;

use crate::definitions::{CACHE_BASE, DATA_BASE, Os, STATE_BASE};
use crate::host::Host;
use crate::validator;

const FOLDERS_FILE: &str = include_str!("../folders.yaml");

/// A file that doesn't parse leaves every list empty, so no base is found and
/// `purga`'s own folders become home itself; both binaries refuse to start
/// on it first, through [`folders_problem`].
static FOLDERS: LazyLock<Folders> =
    LazyLock::new(|| serde_saphyr::from_str(FOLDERS_FILE).unwrap_or_default());

const VARIABLE_MARK: char = '$';
const HOME_MARK: &str = "~/";

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Folders {
    bases: Bases,
    app: String,
    config: Own,
    state: Own,
    enter_hidden: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bases {
    cache: PerOs,
    data: PerOs,
    state: PerOs,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Own {
    variable: String,
    #[serde(flatten)]
    places: PerOs,
}

#[derive(Debug, Default, Deserialize)]
struct PerOs {
    #[serde(default)]
    linux: Vec<String>,
    #[serde(default)]
    macos: Vec<String>,
    #[serde(default)]
    windows: Vec<String>,
}

impl PerOs {
    fn resolve(&self, host: &dyn Host) -> Option<PathBuf> {
        let candidates = match host.operating_system() {
            Os::Linux => &self.linux,
            Os::Macos => &self.macos,
            Os::Windows => &self.windows,
        };

        candidates.iter().find_map(|candidate| {
            if let Some(variable) = candidate.strip_prefix(VARIABLE_MARK) {
                return absolute_env(host, variable);
            }

            let relative = candidate.strip_prefix(HOME_MARK)?;

            Some(joined(host.home(), relative))
        })
    }
}

/// A base folder of a definition: `{cache}`, `{data}` or `{state}`.
pub(crate) fn base(host: &dyn Host, name: &str) -> Option<PathBuf> {
    let bases = &FOLDERS.bases;
    let per_os = match name {
        CACHE_BASE => &bases.cache,
        DATA_BASE => &bases.data,
        STATE_BASE => &bases.state,
        _ => return None,
    };

    per_os.resolve(host)
}

/// `purga`'s own directories, and other programs' configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The user definitions and `config.yaml`.
    pub config: PathBuf,
    /// The operations log, and the app's built-in interface.
    pub state: PathBuf,
    /// The folders the `denied_variables` of `safety.yaml` name: other
    /// programs' settings.
    pub denied: Vec<PathBuf>,
}

impl Places {
    /// The folder a `PURGA_*` variable names, else `app` under the first
    /// base `folders.yaml` lists for the system.
    pub fn for_host(host: &dyn Host) -> Self {
        Self {
            config: own(host, &FOLDERS.config),
            state: own(host, &FOLDERS.state),
            denied: validator::denied_variables()
                .iter()
                .filter_map(|variable| absolute_env(host, variable))
                .collect(),
        }
    }
}

fn own(host: &dyn Host, folder: &Own) -> PathBuf {
    absolute_env(host, &folder.variable).unwrap_or_else(|| {
        let base = folder
            .places
            .resolve(host)
            .unwrap_or_else(|| host.home().to_path_buf());

        base.join(&FOLDERS.app)
    })
}

/// The names that make a hidden folder one a `projects` selector enters.
pub(crate) fn enter_hidden() -> &'static [String] {
    &FOLDERS.enter_hidden
}

/// Why the built-in `folders.yaml` doesn't parse, if it doesn't.
pub fn folders_problem() -> Option<String> {
    problem_in(FOLDERS_FILE)
}

fn problem_in(text: &str) -> Option<String> {
    serde_saphyr::from_str::<Folders>(text)
        .err()
        .map(|error| error.to_string())
}

/// A relative value is ignored, as the header of `folders.yaml` says.
pub(crate) fn absolute_env(host: &dyn Host, variable: &str) -> Option<PathBuf> {
    host.env(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// `relative` under `base`, with `/` or `\` between folders on every system.
pub(crate) fn joined(base: &Path, relative: &str) -> PathBuf {
    relative
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .fold(base.to_path_buf(), |path, segment| path.join(segment))
}

#[cfg(test)]
mod tests {
    use super::{FOLDERS_FILE, problem_in};

    #[test]
    fn the_folders_file_parses() {
        assert_eq!(problem_in(FOLDERS_FILE), None);
    }

    #[test]
    fn a_folders_file_that_does_not_parse_is_a_problem() {
        assert!(problem_in("app: [").is_some());
    }
}
