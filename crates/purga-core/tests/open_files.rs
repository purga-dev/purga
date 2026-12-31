//! Apply under a low open-file limit, in a test binary of its own, since
//! the limit holds for the whole process.

#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use common::{FakeHost, Sample, TestResult, catalog, delete, home, write};
use purga_core::apply::{self, Mode, Outcome};
use purga_core::model::{SelectedItem, Selection};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

const OPEN_FILES: u64 = 64;

const READ_ONLY_FOLDERS: u64 = 200;

#[test]
fn deletes_more_read_only_folders_than_files_may_be_open() -> TestResult {
    let home = home("delete-many-read-only")?;
    let item = home.join(".cache").join("sample");

    for index in 0..READ_ONLY_FOLDERS {
        let locked = item.join(format!("pkg-{index}.dist-info"));
        write(&locked.join("RECORD"), "0123456789")?;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))?;
    }

    let selection = Selection {
        schema: 1,
        items: vec![SelectedItem {
            entity_id: String::from("sample"),
            target_id: String::from("cache"),
            action: delete(item.clone()),
        }],
        protected_overrides: Vec::new(),
    };

    let limit = getrlimit(Resource::Nofile);
    setrlimit(
        Resource::Nofile,
        Rlimit {
            current: Some(OPEN_FILES),
            maximum: limit.maximum,
        },
    )?;

    let report = apply::plan(
        &selection,
        &catalog(&Sample::default().yaml()),
        &FakeHost::new(&home),
    )?
    .run(Mode::Apply)?;

    let outcomes: Vec<&Outcome> = report.outcomes.iter().map(|item| &item.outcome).collect();

    assert!(
        matches!(outcomes[..], [Outcome::Cleaned { .. }]),
        "{report:?}"
    );

    assert!(!item.exists());

    Ok(())
}
