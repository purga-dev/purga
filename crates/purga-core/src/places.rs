//! Where `purga` keeps its own files on each system.

use std::path::PathBuf;

use crate::definitions::Os;
use crate::host::Host;

/// The folder under each base.
const APP_FOLDER: &str = "purga";

const PURGA_CONFIG_DIR: &str = "PURGA_CONFIG_DIR";
const PURGA_STATE_DIR: &str = "PURGA_STATE_DIR";

pub(crate) const XDG_CONFIG_HOME: &str = "XDG_CONFIG_HOME";
pub(crate) const XDG_CACHE_HOME: &str = "XDG_CACHE_HOME";
pub(crate) const XDG_DATA_HOME: &str = "XDG_DATA_HOME";
pub(crate) const XDG_STATE_HOME: &str = "XDG_STATE_HOME";
pub(crate) const APPDATA: &str = "APPDATA";
pub(crate) const LOCALAPPDATA: &str = "LOCALAPPDATA";

/// The default bases under home when no variable names one.
pub(crate) const XDG_CONFIG_DEFAULT: &str = ".config";
pub(crate) const XDG_CACHE_DEFAULT: &str = ".cache";
pub(crate) const XDG_DATA_DEFAULT: &str = ".local/share";
pub(crate) const XDG_STATE_DEFAULT: &str = ".local/state";
pub(crate) const MACOS_CACHES: &str = "Library/Caches";
pub(crate) const MACOS_APPLICATION_SUPPORT: &str = "Library/Application Support";
const WINDOWS_ROAMING: &str = "AppData/Roaming";
const WINDOWS_LOCAL: &str = "AppData/Local";

/// `purga`'s own directories, and other programs' configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The user definitions and `config.yaml`.
    pub config: PathBuf,
    /// The operations log, and the app's built-in interface.
    pub state: PathBuf,
    /// `XDG_CONFIG_HOME` when set: other programs' configuration.
    pub xdg_config: Option<PathBuf>,
}

impl Places {
    /// A `PURGA_*` variable first, then the XDG one on every system, then
    /// the system's own place; a relative value is ignored, as the XDG spec
    /// says for its variables.
    ///  https://specifications.freedesktop.org/basedir-spec/0.8/#variables
    pub fn for_host(host: &dyn Host) -> Self {
        let config = absolute_env(host, PURGA_CONFIG_DIR)
            .unwrap_or_else(|| config_base(host).join(APP_FOLDER));

        let state = absolute_env(host, PURGA_STATE_DIR)
            .unwrap_or_else(|| state_base(host).join(APP_FOLDER));

        Self {
            config,
            state,
            xdg_config: absolute_env(host, XDG_CONFIG_HOME),
        }
    }
}

fn config_base(host: &dyn Host) -> PathBuf {
    if let Some(base) = absolute_env(host, XDG_CONFIG_HOME) {
        return base;
    }

    let home = host.home();

    match host.operating_system() {
        Os::Linux | Os::Macos => home.join(XDG_CONFIG_DEFAULT),
        Os::Windows => absolute_env(host, APPDATA).unwrap_or_else(|| home.join(WINDOWS_ROAMING)),
    }
}

fn state_base(host: &dyn Host) -> PathBuf {
    if let Some(base) = absolute_env(host, XDG_STATE_HOME) {
        return base;
    }

    let home = host.home();

    match host.operating_system() {
        Os::Linux => home.join(XDG_STATE_DEFAULT),
        Os::Macos => home.join(MACOS_APPLICATION_SUPPORT),
        Os::Windows => absolute_env(host, LOCALAPPDATA).unwrap_or_else(|| home.join(WINDOWS_LOCAL)),
    }
}

pub(crate) fn absolute_env(host: &dyn Host, variable: &str) -> Option<PathBuf> {
    host.env(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}
