//! `purga-core`: the library behind `purga`. The definitions, the safety
//! validator, scan and apply live here; no interface code does.

pub mod apply;
pub mod definitions;
pub mod detect;
pub mod host;
pub mod model;
pub mod places;
pub mod validator;
