//! Apply against a fake host and real fixture trees: only a selected item
//! the fresh scan still offers is touched, and every refusal leaves the
//! tree as it was.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use common::{FakeHost, Sample, TestResult, catalog, delete, home, strings, write};
use purga_core::apply::{self, ApplyError, ApplyReport, Mode, Outcome, Refusal, Removal};
use purga_core::host::ToolError;
use purga_core::model::{Action, SelectedItem, Selection};

const CHILDREN: &str = r#"{ children: { dir: "{cache}/sample" } }"#;

fn selected(action: Action) -> SelectedItem {
    SelectedItem {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action,
    }
}

fn selection(items: Vec<SelectedItem>) -> Selection {
    Selection {
        schema: 1,
        items,
        protected_overrides: Vec::new(),
    }
}

fn run(
    host: &FakeHost,
    yaml: &str,
    selection: &Selection,
    mode: Mode,
) -> Result<ApplyReport, ApplyError> {
    apply::plan(selection, &catalog(yaml), host)?.run(mode, Removal::Delete)
}

fn trash(host: &FakeHost, yaml: &str, selection: &Selection) -> Result<ApplyReport, ApplyError> {
    apply::plan(selection, &catalog(yaml), host)?.run(Mode::Apply, Removal::Trash)
}

fn outcomes(report: &ApplyReport) -> Vec<Outcome> {
    report
        .outcomes
        .iter()
        .map(|item| item.outcome.clone())
        .collect()
}

fn state(home: &Path) -> PathBuf {
    home.join(".local/state/purga")
}

fn log(home: &Path) -> Result<String, std::io::Error> {
    fs::read_to_string(state(home).join("operations.log"))
}

#[test]
fn deletes_a_selected_item_and_logs_it() -> TestResult {
    let home = home("delete")?;
    write(&home.join(".cache/sample/blob"), "0123456789")?;

    let mut host = FakeHost::new(&home);
    host.now = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let item = home.join(".cache").join("sample");

    let report = run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    )?;

    let [
        Outcome::Cleaned {
            size_bytes: Some(size),
        },
    ] = outcomes(&report)[..]
    else {
        return Err(format!("not cleaned: {report:?}").into());
    };

    assert!(size > 0);
    assert!(!item.exists());
    assert_eq!(
        log(&home)?,
        format!(
            "2023-11-14T22:13:20Z\tcleaned\tdelete\tsample/cache\t{size}\t{}\t\n",
            item.display().to_string().replace('\\', "\\\\")
        )
    );

    Ok(())
}

#[test]
fn the_log_follows_the_state_directory() -> TestResult {
    let home = home("state-moved")?;
    write(&home.join(".cache/sample/blob"), "x")?;

    let elsewhere = home.join("elsewhere");
    let mut host = FakeHost::new(&home);
    host.env.insert(
        String::from("PURGA_STATE_DIR"),
        elsewhere.display().to_string(),
    );

    run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![selected(delete(home.join(".cache/sample")))]),
        Mode::Apply,
    )?;

    assert!(elsewhere.join("operations.log").exists());
    assert!(!state(&home).exists());

    Ok(())
}

#[test]
fn a_dry_run_touches_nothing() -> TestResult {
    let home = home("dry-run")?;
    write(&home.join(".cache/sample/blob"), "0123456789")?;

    let host = FakeHost::new(&home);
    let item = home.join(".cache/sample");

    let report = run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::DryRun,
    )?;

    assert_eq!(outcomes(&report), [Outcome::Planned]);
    assert!(item.join("blob").exists());
    assert!(!state(&home).exists());

    Ok(())
}

#[test]
fn a_dry_run_runs_no_tool() -> TestResult {
    let home = home("dry-run-tool")?;

    let host = FakeHost::new(&home);
    let prune = Action::RunTool {
        argv: strings(&["uv", "cache", "clean"]),
    };

    let yaml = Sample {
        select: "none",
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    }
    .yaml();

    let report = run(
        &host,
        &yaml,
        &selection(vec![selected(prune)]),
        Mode::DryRun,
    )?;

    assert_eq!(outcomes(&report), [Outcome::Planned]);
    assert_eq!(host.runs.borrow().len(), 0);

    Ok(())
}

#[test]
fn an_item_left_out_of_the_selection_is_untouched() -> TestResult {
    let home = home("unselected")?;
    write(&home.join(".cache/sample/one/blob"), "1")?;
    write(&home.join(".cache/sample/two/blob"), "2")?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: CHILDREN,
        ..Sample::default()
    }
    .yaml();

    let one = delete(home.join(".cache/sample/one"));

    let report = run(&host, &yaml, &selection(vec![selected(one)]), Mode::Apply)?;

    assert_eq!(outcomes(&report).len(), 1);
    assert!(!home.join(".cache/sample/one").exists());
    assert!(home.join(".cache/sample/two/blob").exists());

    Ok(())
}

#[test]
fn refuses_a_path_the_scan_does_not_offer() -> TestResult {
    let home = home("not-offered")?;
    write(&home.join("Documents/thesis.txt"), "years of work")?;
    write(&home.join(".cache/sample/blob"), "0")?;

    let host = FakeHost::new(&home);
    let forged = delete(home.join("Documents"));

    let report = run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![selected(forged)]),
        Mode::Apply,
    )?;

    assert_eq!(
        outcomes(&report),
        [Outcome::Refused {
            refusal: Refusal::NotOffered
        }]
    );

    assert!(home.join("Documents/thesis.txt").exists());

    Ok(())
}

#[test]
fn refuses_an_offered_action_under_another_entity_or_target() -> TestResult {
    let home = home("other-ids")?;
    write(&home.join(".cache/sample/blob"), "0")?;

    let host = FakeHost::new(&home);
    let action = delete(home.join(".cache").join("sample"));
    let other_entity = SelectedItem {
        entity_id: String::from("other"),
        ..selected(action.clone())
    };

    let other_target = SelectedItem {
        target_id: String::from("other"),
        ..selected(action)
    };

    let report = run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![other_entity, other_target]),
        Mode::Apply,
    )?;

    let not_offered = Outcome::Refused {
        refusal: Refusal::NotOffered,
    };

    assert_eq!(outcomes(&report), [not_offered.clone(), not_offered]);
    assert!(home.join(".cache/sample/blob").exists());

    Ok(())
}

#[test]
fn an_elevated_tool_gets_the_engine_prefix() -> TestResult {
    let home = home("elevated")?;

    let host = FakeHost::new(&home).with_tool(
        &["sudo", "--non-interactive", "--", "apt-get", "clean"],
        Ok(""),
    );

    let yaml = Sample {
        elevate: true,
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    }
    .yaml();

    let clean = Action::RunTool {
        argv: strings(&["apt-get", "clean"]),
    };

    let report = run(&host, &yaml, &selection(vec![selected(clean)]), Mode::Apply)?;

    assert_eq!(outcomes(&report), [Outcome::Cleaned { size_bytes: None }]);
    assert_eq!(
        *host.runs.borrow(),
        [strings(&[
            "sudo",
            "--non-interactive",
            "--",
            "apt-get",
            "clean"
        ])]
    );

    Ok(())
}

#[test]
fn a_failed_tool_is_reported() -> TestResult {
    let home = home("tool-failed")?;

    let host = FakeHost::new(&home).with_tool(
        &["uv", "cache", "clean"],
        Err(ToolError::Status(String::from("exit status: 2"))),
    );

    let yaml = Sample {
        select: "none",
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    }
    .yaml();

    let prune = Action::RunTool {
        argv: strings(&["uv", "cache", "clean"]),
    };

    let report = run(&host, &yaml, &selection(vec![selected(prune)]), Mode::Apply)?;

    assert_eq!(
        outcomes(&report),
        [Outcome::Failed {
            message: String::from("exited with exit status: 2")
        }]
    );

    assert!(log(&home)?.contains(
        "\tfailed\trun_tool\tsample/cache\t\tuv cache clean\texited with exit status: 2\n"
    ));

    Ok(())
}

#[test]
fn the_trash_refuses_a_tool_and_runs_nothing() -> TestResult {
    let home = home("trash-tool")?;

    let host = FakeHost::new(&home).with_tool(&["uv", "cache", "clean"], Ok(""));
    let yaml = Sample {
        select: "none",
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    }
    .yaml();

    let clean = Action::RunTool {
        argv: strings(&["uv", "cache", "clean"]),
    };

    let report = trash(&host, &yaml, &selection(vec![selected(clean)]))?;

    assert_eq!(
        outcomes(&report),
        [Outcome::Refused {
            refusal: Refusal::CannotTrash
        }]
    );

    assert_eq!(host.runs.borrow().len(), 0);
    assert!(log(&home)?.contains("\trefused\trun_tool\tsample/cache\t"));

    Ok(())
}

#[test]
fn the_trash_names_a_missing_override_before_the_trash() -> TestResult {
    let home = home("trash-protected")?;

    let host = FakeHost::new(&home).with_tool(&["uv", "cache", "clean"], Ok(""));
    let yaml = Sample {
        risk: "protected",
        select: "none",
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    }
    .yaml();

    let clean = Action::RunTool {
        argv: strings(&["uv", "cache", "clean"]),
    };

    let report = trash(&host, &yaml, &selection(vec![selected(clean)]))?;

    assert_eq!(
        outcomes(&report),
        [Outcome::Refused {
            refusal: Refusal::ProtectedWithoutOverride
        }]
    );

    Ok(())
}

#[test]
fn refuses_a_protected_item_without_its_override() -> TestResult {
    let home = home("protected")?;
    write(&home.join(".cache/sample/blob"), "0")?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        risk: "protected",
        ..Sample::default()
    }
    .yaml();

    let item = home.join(".cache/sample");

    let report = run(
        &host,
        &yaml,
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    )?;

    assert_eq!(
        outcomes(&report),
        [Outcome::Refused {
            refusal: Refusal::ProtectedWithoutOverride
        }]
    );

    assert!(item.join("blob").exists());

    Ok(())
}

#[test]
fn applies_a_protected_item_with_its_override() -> TestResult {
    let home = home("protected-override")?;
    write(&home.join(".cache/sample/blob"), "0")?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        risk: "protected",
        ..Sample::default()
    }
    .yaml();

    let item = home.join(".cache/sample");

    let mut confirmed = selection(vec![selected(delete(item.clone()))]);
    confirmed.protected_overrides = vec![String::from("sample/cache")];

    let report = run(&host, &yaml, &confirmed, Mode::Apply)?;

    assert!(matches!(
        outcomes(&report).as_slice(),
        [Outcome::Cleaned { .. }]
    ));

    assert!(!item.exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_a_parent_linked_into_a_linked_protected_directory() -> TestResult {
    for variable in ["PURGA_STATE_DIR", "PURGA_CONFIG_DIR", "XDG_CONFIG_HOME"] {
        let home = home(&format!("linked-{variable}"))?;
        write(&home.join("protected/sample/file"), "x")?;
        std::os::unix::fs::symlink(home.join("protected"), home.join("link"))?;
        std::os::unix::fs::symlink(home.join("protected"), home.join(".cache"))?;

        let mut host = FakeHost::new(&home);
        host.env.insert(
            String::from(variable),
            home.join("link").display().to_string(),
        );

        let report = run(
            &host,
            &Sample::default().yaml(),
            &selection(vec![selected(delete(home.join(".cache/sample")))]),
            Mode::Apply,
        )?;

        assert!(
            matches!(
                outcomes(&report).as_slice(),
                [Outcome::Refused {
                    refusal: Refusal::Invalid { .. }
                }]
            ),
            "{variable}: {report:?}"
        );

        assert!(home.join("protected/sample/file").exists());
    }

    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_a_parent_swapped_for_a_link_to_a_denied_directory() -> TestResult {
    let home = home("swapped-link")?;
    write(&home.join(".ssh/sample/id_ed25519"), "key")?;
    std::os::unix::fs::symlink(home.join(".ssh"), home.join(".cache"))?;

    let host = FakeHost::new(&home);
    let item = home.join(".cache/sample");

    let report = run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item))]),
        Mode::Apply,
    )?;

    let found = outcomes(&report);
    let [
        Outcome::Refused {
            refusal: Refusal::Invalid { message },
        },
    ] = found.as_slice()
    else {
        return Err(format!("not refused: {report:?}").into());
    };

    assert!(message.contains(".ssh"), "{message}");
    assert!(home.join(".ssh/sample/id_ed25519").exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn deletes_a_linked_item_as_a_link() -> TestResult {
    let home = home("linked-item")?;
    write(&home.join("keep/blob"), "0")?;

    write(&home.join(".cache/sample/placeholder"), "0")?;
    fs::remove_dir_all(home.join(".cache/sample"))?;
    std::os::unix::fs::symlink(home.join("keep"), home.join(".cache/sample"))?;

    let host = FakeHost::new(&home);
    let item = home.join(".cache/sample");

    let report = run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    )?;

    assert!(matches!(
        outcomes(&report).as_slice(),
        [Outcome::Cleaned { .. }]
    ));

    assert!(fs::symlink_metadata(&item).is_err());
    assert!(home.join("keep/blob").exists());

    Ok(())
}

#[test]
fn a_duplicate_selection_entry_is_applied_once() -> TestResult {
    let home = home("duplicate")?;
    write(&home.join(".cache/sample/one/blob"), "1")?;
    write(&home.join(".cache/sample/two/blob"), "2")?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: CHILDREN,
        ..Sample::default()
    }
    .yaml();

    let one = selected(delete(home.join(".cache/sample/one")));
    let two = selected(delete(home.join(".cache/sample/two")));

    let report = run(
        &host,
        &yaml,
        &selection(vec![one.clone(), one, two]),
        Mode::Apply,
    )?;

    assert_eq!(outcomes(&report).len(), 2);
    assert!(!home.join(".cache/sample/two").exists());

    Ok(())
}

#[test]
fn refuses_an_unknown_selection_schema() -> TestResult {
    let home = home("schema")?;

    let host = FakeHost::new(&home);
    let mut future = selection(Vec::new());
    future.schema = 2;

    assert_eq!(
        run(&host, &Sample::default().yaml(), &future, Mode::Apply),
        Err(ApplyError::Schema(2))
    );

    Ok(())
}

#[test]
fn refuses_to_start_without_a_writable_log() -> TestResult {
    let home = home("no-log")?;
    write(&home.join(".cache/sample/blob"), "0")?;
    write(&state(&home), "a file where the state directory belongs")?;

    let host = FakeHost::new(&home);
    let item = home.join(".cache/sample");

    let result = run(
        &host,
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    );

    assert!(matches!(result, Err(ApplyError::Log { .. })), "{result:?}");
    assert!(item.join("blob").exists());

    Ok(())
}

// `/dev/full` opens, then fails every write with `ENOSPC`.
#[cfg(target_os = "linux")]
#[test]
fn stops_at_the_first_log_line_it_cannot_write() -> TestResult {
    let home = home("log-full")?;
    write(&home.join(".cache/sample/one/blob"), "1")?;
    write(&home.join(".cache/sample/two/blob"), "2")?;

    fs::create_dir_all(state(&home))?;
    std::os::unix::fs::symlink("/dev/full", state(&home).join("operations.log"))?;

    let host = FakeHost::new(&home);
    let selected_file = |name: &str| selected(delete(home.join(".cache/sample").join(name)));

    let result = run(
        &host,
        &Sample {
            select: CHILDREN,
            ..Sample::default()
        }
        .yaml(),
        &selection(vec![selected_file("one"), selected_file("two")]),
        Mode::Apply,
    );

    let Err(ApplyError::Log { report, .. }) = &result else {
        return Err(format!("the run went on: {result:?}").into());
    };

    assert_eq!(report.outcomes.len(), 1);
    assert!(home.join(".cache/sample/two/blob").exists());

    Ok(())
}

#[test]
fn an_elevated_delete_outside_the_dump_directory_is_never_offered() -> TestResult {
    let home = home("elevated-delete-home")?;
    write(&home.join(".cache/sample/blob"), "x")?;

    let host = FakeHost::new(&home);
    let item = home.join(".cache/sample");

    let report = run(
        &host,
        &Sample {
            elevate: true,
            ..Sample::default()
        }
        .yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    )?;

    assert_eq!(
        outcomes(&report),
        [Outcome::Refused {
            refusal: Refusal::NotOffered
        }]
    );

    assert_eq!(host.runs.borrow().len(), 0);
    assert!(item.join("blob").exists());

    Ok(())
}

/// A file in the real dump directory, the one `sudo rm` may reach, so a test
/// using it checks nothing on a machine that holds no dump.
#[cfg(target_os = "linux")]
fn dump_file() -> Option<PathBuf> {
    let dump = fs::read_dir("/var/lib/systemd/coredump")
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .find(|path| path.is_file())
        });

    if dump.is_none() {
        eprintln!("no file in /var/lib/systemd/coredump, nothing to check");
    }

    dump
}

/// The dump as a `sample` target that `sudo rm` cleans.
#[cfg(target_os = "linux")]
fn elevated_dump(dump: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let dump_text = dump.to_str().ok_or("the dump path is not UTF-8")?;
    let select = format!("{{ path: \"{{root}}{dump_text}\" }}");

    Ok(Sample {
        elevate: true,
        select: &select,
        ..Sample::default()
    }
    .yaml())
}

#[cfg(target_os = "linux")]
#[test]
fn an_elevated_delete_runs_rm_through_sudo() -> TestResult {
    let Some(dump) = dump_file() else {
        return Ok(());
    };

    let home = home("elevated-delete-dump")?;
    let dump_text = dump.to_str().ok_or("the dump path is not UTF-8")?;

    let command = ["sudo", "--non-interactive", "--", "rm", "--", dump_text];
    let mut host = FakeHost::new(&home).with_tool(&command, Ok(""));
    host.root = Some(PathBuf::from("/"));

    let report = run(
        &host,
        &elevated_dump(&dump)?,
        &selection(vec![selected(delete(dump.clone()))]),
        Mode::Apply,
    )?;

    assert!(
        matches!(outcomes(&report).as_slice(), [Outcome::Cleaned { .. }]),
        "{report:?}"
    );

    assert_eq!(*host.runs.borrow(), [strings(&command)]);
    assert!(dump.exists());

    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn the_trash_refuses_an_elevated_delete() -> TestResult {
    let Some(dump) = dump_file() else {
        return Ok(());
    };

    let mut host = FakeHost::new(&home("trash-elevated-dump")?);
    host.root = Some(PathBuf::from("/"));

    let report = trash(
        &host,
        &elevated_dump(&dump)?,
        &selection(vec![selected(delete(dump.clone()))]),
    )?;

    assert_eq!(
        outcomes(&report),
        [Outcome::Refused {
            refusal: Refusal::CannotTrash
        }]
    );

    assert_eq!(host.runs.borrow().len(), 0);
    assert!(dump.exists());

    Ok(())
}
