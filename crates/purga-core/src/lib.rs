//! `purga-core`: the library behind `purga`. The definitions, the safety
//! validator, scan and apply live here; no interface code does.

pub mod apply;
pub mod definitions;
pub mod detect;
pub mod host;
pub mod model;
pub mod places;
pub mod validator;

/// Compare names conservatively when a match can only block cleanup.
/// Lowercase then uppercase joins `ẞ`, `ß` and `ss`. Mapping one character
/// at a time also treats `Σ`, `σ` and `ς` alike regardless of word position.
fn fold_case(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .collect()
}
