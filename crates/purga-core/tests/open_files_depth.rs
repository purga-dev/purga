//! Apply a nested read-only tree under a low open-file limit, in a test
//! binary of its own, since the limit holds for the whole process.

#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{FakeHost, Sample, TestResult, catalog, delete, home, write};
use purga_core::apply::{self, Mode, Outcome};
use purga_core::model::{SelectedItem, Selection};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

const OPEN_FILES: u64 = 64;

/// Two handles per level would pass the limit, one does not.
const DEPTH: usize = 40;

#[test]
fn deletes_a_read_only_chain_deeper_than_half_the_limit() -> TestResult {
    let home = home("delete-nested-read-only")?;
    let item = home.join(".cache").join("sample");

    read_only_chain(&item, DEPTH)?;

    let limit = getrlimit(Resource::Nofile);
    setrlimit(
        Resource::Nofile,
        Rlimit {
            current: Some(OPEN_FILES),
            maximum: limit.maximum,
        },
    )?;

    assert!(matches!(run(&home, &item)?[..], [Outcome::Cleaned { .. }]));
    assert!(!item.exists());

    Ok(())
}

fn read_only_chain(item: &Path, depth: usize) -> TestResult {
    let mut folders = Vec::new();
    let mut folder = item.to_path_buf();
    for _ in 0..depth {
        folder = folder.join("d");
        folders.push(folder.clone());
    }

    write(&folder.join("RECORD"), "0123456789")?;

    for folder in &folders {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o555))?;
    }

    Ok(())
}

fn run(home: &Path, item: &Path) -> Result<Vec<Outcome>, Box<dyn std::error::Error>> {
    let selection = Selection {
        schema: 1,
        items: vec![SelectedItem {
            entity_id: String::from("sample"),
            target_id: String::from("cache"),
            action: delete(item.to_path_buf()),
        }],
        protected_overrides: Vec::new(),
    };

    let report = apply::plan(
        &selection,
        &catalog(&Sample::default().yaml()),
        &FakeHost::new(home),
    )?
    .run(Mode::Apply)?;

    Ok(report
        .outcomes
        .into_iter()
        .map(|item| item.outcome)
        .collect())
}
