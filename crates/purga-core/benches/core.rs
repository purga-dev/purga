//! The work every `purga` run repeats, measured by CodSpeed on each pull
//! request. CodSpeed's simulation leaves out time spent in system calls, so
//! only work done in `purga` itself is measured here, never a folder walk.
//!  https://codspeed.io/docs/instruments/cpu

use purga_core::definitions::{self, Catalog};
use purga_core::validator::CommandPolicy;

fn main() {
    divan::main();
}

/// Parsing and checking every built-in definition, which each run does first.
/// The time grows with each definition added, so a pull request that adds
/// definitions is expected to measure slower.
#[divan::bench]
fn load_built_in_definitions() -> Catalog {
    definitions::load(definitions::built_in_sources(), &CommandPolicy::built_in())
}
