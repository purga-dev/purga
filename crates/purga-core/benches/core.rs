//! The work every `purga` run repeats, measured by CodSpeed on each pull
//! request. CodSpeed's simulation leaves out time spent in system calls, so
//! only work done in `purga` itself is measured here, never a folder walk.
//!  https://codspeed.io/docs/instruments/cpu

use purga_core::definitions::{self, Catalog};
use purga_core::validator::CommandPolicy;

fn main() {
    divan::main();
}

/// Keep measuring the cost of parsing fresh sources even after the embedded
/// definitions used by the command policy have been cached.
#[divan::bench]
fn load_built_in_definitions() -> Catalog {
    definitions::load(definitions::built_in_sources(), &CommandPolicy::built_in())
}
