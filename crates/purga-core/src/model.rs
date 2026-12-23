//! Core domain model: risk levels, resolved cleanup actions, and the
//! selection contract consumed by `purga apply`.
//!
//! Definition-file types (entities, targets, detection) live in a separate
//! module; this module only holds the types the safety floor depends on.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Risk level of a cleanup target.
///
/// There is deliberately no `Default` impl and no `#[serde(default)]`
/// anywhere this type is used: a definition that omits `risk`
/// must fail to parse, never silently fall back to a permissive value.
/// The order runs from safe to protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Safe,
    Risky,
    Unsafe,
    Protected,
}

impl Risk {
    /// The name a definition file spells it with.
    pub fn name(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Risky => "risky",
            Self::Unsafe => "unsafe",
            Self::Protected => "protected",
        }
    }
}

/// A fully resolved, concrete action, after per-OS branch selection and
/// `{item}` substitution. This closed set is everything `purga` can execute;
/// definitions cannot express anything outside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Remove for good.
    Delete { path: PathBuf },
    /// Run an allowed native tool (e.g. `docker system prune --all --force`).
    RunTool { argv: Vec<String> },
}

impl Action {
    /// The verb as a definition spells it.
    pub fn verb(&self) -> &'static str {
        match self {
            Self::Delete { .. } => "delete",
            Self::RunTool { .. } => "run_tool",
        }
    }

    /// The path, or the argv joined by spaces.
    pub fn subject(&self) -> String {
        match self {
            Self::RunTool { argv } => argv.join(" "),
            Self::Delete { path } => path.display().to_string(),
        }
    }
}

/// One concrete cleanable item produced by `purga scan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CleanupItem {
    pub entity_id: String,
    pub target_id: String,
    pub label: String,
    pub description: String,
    pub risk: Risk,
    pub size_bytes: Option<u64>,
    pub action: Action,
}

/// The selection document, the ONLY input `purga apply` accepts.
///
/// Items the user did not check are physically absent from this document,
/// so nothing outside it can ever be cleaned. `deny_unknown_fields` keeps a
/// hand-edited or version-skewed selection from smuggling in extra data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub schema: u32,
    pub items: Vec<SelectedItem>,
    /// Keys (`entity_id/target_id`) of `Risk::Protected` items the user
    /// explicitly confirmed. A protected item whose key is missing here is
    /// rejected at apply time even though it is present in `items`.
    #[serde(default)]
    pub protected_overrides: Vec<String>,
}

/// One checked item inside a [`Selection`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedItem {
    pub entity_id: String,
    pub target_id: String,
    pub action: Action,
}

impl SelectedItem {
    /// Stable key used to match against [`Selection::protected_overrides`].
    pub fn key(&self) -> String {
        format!("{}/{}", self.entity_id, self.target_id)
    }
}
