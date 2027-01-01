//! Apply against a fake host and real fixture trees: only a selected item
//! the fresh scan still offers is touched, and every refusal leaves the
//! tree as it was.

mod common;

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use common::{
    FakeHost, Sample, TestResult, WAITING, catalog, catalog_of, delete, home, strings, write,
    yaml_list,
};
use purga_core::apply::{self, ApplyError, ApplyReport, Mode, Outcome, Refusal};
use purga_core::host::{Process, ToolError};
use purga_core::model::{Action, SelectedItem, Selection};

const CHILDREN: &str = r#"{ children: { dir: "{cache}/sample" } }"#;

const BUSY_LISTING: [&str; 3] = ["flatpak", "ps", "--columns=application"];

/// A target shaped like the Flatpak cache: one `join` folder per app, held
/// while `flatpak ps` lists the app.
fn flatpak_like(join: &str) -> String {
    let join = if join.is_empty() {
        String::new()
    } else {
        format!("\n        join: {join}")
    };

    let select = format!(
        "\n      children:\n        dir: \"{{home}}/.var/app\"{join}\n        busy_if_listed_by: {}",
        yaml_list(&BUSY_LISTING)
    );

    Sample {
        select: &select,
        ..Sample::default()
    }
    .yaml()
}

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
    apply::plan(selection, &catalog(yaml), host)?.run(mode)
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
fn an_owner_started_after_the_scan_holds_the_item_back() -> TestResult {
    let home = home("owner-started")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    write(&home.join(".cache/other/blob"), "x")?;

    let host = FakeHost::new(&home);
    let item = home.join(".cache").join("sample");

    // Two unowned targets come first, one sharing only the target id and one
    //  only the definition id, so the check must match both.
    let unowned = Sample {
        id: "another",
        select: r#"{ path: "{cache}/other" }"#,
        ..Sample::default()
    }
    .yaml();
    let first_target = Sample {
        target_id: "first",
        select: r#"{ path: "{cache}/other" }"#,
        ..Sample::default()
    }
    .yaml();
    let owned_target = Sample {
        extra: "    owners:\n      - process: sample\n",
        ..Sample::default()
    }
    .target();

    let catalog = catalog_of(&[&unowned, &format!("{first_target}{owned_target}")]);
    let selection = selection(vec![selected(delete(item.clone()))]);
    let plan = apply::plan(&selection, &catalog, &host)?;

    host.started.borrow_mut().push(Process {
        name: String::from("sample"),
        command_line: String::new(),
    });

    let dry_run = plan.run(Mode::DryRun)?;
    let report = plan.run(Mode::Apply)?;

    assert_eq!(outcomes(&dry_run), [Outcome::Planned]);
    assert_eq!(
        outcomes(&report),
        [Outcome::Refused {
            refusal: Refusal::Busy {
                message: String::from("`sample` is running"),
            },
        }]
    );

    assert!(item.exists());

    Ok(())
}

#[test]
fn an_entry_the_busy_tool_lists_after_the_scan_is_held_back() -> TestResult {
    let cases = [
        (
            "cache",
            Ok("org.example.Open\n"),
            "`org.example.Open` is running",
        ),
        (
            "./cache",
            Ok("org.example.Open\n"),
            "`org.example.Open` is running",
        ),
        (
            "cache",
            Err(ToolError::Start(String::from("gone"))),
            "the listing tool failed: cannot start: gone",
        ),
    ];

    for (index, (join, later, message)) in cases.into_iter().enumerate() {
        let home = home(&format!("listed-started-{index}"))?;
        write(&home.join(".var/app/org.example.Idle/cache/blob"), "x")?;
        write(&home.join(".var/app/org.example.Open/cache/blob"), "x")?;

        let host = FakeHost::new(&home).with_tool(&BUSY_LISTING, Ok(""));
        let item = home.join(".var/app/org.example.Open").join(join);

        let catalog = catalog(&flatpak_like(join));
        let selection = selection(vec![selected(delete(item.clone()))]);
        let plan = apply::plan(&selection, &catalog, &host)?;

        host.tools
            .borrow_mut()
            .insert(strings(&BUSY_LISTING), later.map(str::to_owned));

        let dry_run = plan.run(Mode::DryRun)?;
        let report = plan.run(Mode::Apply)?;

        assert_eq!(outcomes(&dry_run), [Outcome::Planned], "{join}: {message}");
        assert_eq!(
            outcomes(&report),
            [Outcome::Refused {
                refusal: Refusal::Busy {
                    message: String::from(message),
                },
            }],
            "{join}: {message}"
        );

        assert!(item.exists(), "{join}: {message}");
    }

    Ok(())
}

#[test]
fn an_entry_gone_from_the_fresh_listing_is_refused() -> TestResult {
    let home = home("listed-gone")?;
    let item = home.join(".var/app/org.example.Open/cache");
    write(&item.join("blob"), "x")?;

    let host = FakeHost::new(&home).with_tool(&BUSY_LISTING, Ok(""));
    let catalog = catalog(&flatpak_like("cache"));
    let selection = selection(vec![selected(delete(item.clone()))]);
    let plan = apply::plan(&selection, &catalog, &host)?;

    // A file is no folder, so the fresh listing has no `cache` there.
    fs::remove_dir_all(&item)?;
    write(&item, "not the scanned folder")?;

    assert_eq!(
        outcomes(&plan.run(Mode::Apply)?),
        [Outcome::Refused {
            refusal: Refusal::NotOffered,
        }]
    );

    assert!(item.exists());

    Ok(())
}

#[test]
fn an_idle_entry_of_a_busy_listing_is_cleaned() -> TestResult {
    let home = home("listed-idle")?;
    let idle = home.join(".var/app/org.example.Idle/cache");
    write(&idle.join("blob"), "x")?;
    write(&home.join(".var/app/org.example.Open/cache/blob"), "x")?;

    let host = FakeHost::new(&home).with_tool(&BUSY_LISTING, Ok("org.example.Open\n"));
    let catalog = catalog(&flatpak_like("cache"));
    let selection = selection(vec![selected(delete(idle.clone()))]);
    let report = apply::plan(&selection, &catalog, &host)?.run(Mode::Apply)?;

    assert!(
        matches!(outcomes(&report)[..], [Outcome::Cleaned { .. }]),
        "{report:?}"
    );

    assert!(!idle.exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn an_idle_entry_the_recheck_reaches_through_another_path_is_cleaned() -> TestResult {
    for (index, join) in ["cache", "./cache"].into_iter().enumerate() {
        let home = home(&format!("listed-alias-{index}"))?;
        let idle = home.join(".var/app/org.example.Idle").join(join);
        write(&idle.join("blob"), "x")?;
        std::os::unix::fs::symlink(home.join(".var/app"), home.join("apps"))?;

        let query = ["go", "env", "GOMODCACHE"];
        let answer = home.join(".var/app");
        let host = FakeHost::new(&home)
            .with_tool(&BUSY_LISTING, Ok(""))
            .with_tool(&query, Ok(answer.to_str().ok_or("the path is not UTF-8")?));

        let select = format!(
            "\n      children:\n        dir: {{ tool: {}, default: \"{{home}}/apps\" }}\n        join: {join}\n        busy_if_listed_by: {}",
            yaml_list(&query),
            yaml_list(&BUSY_LISTING)
        );

        let catalog = catalog(
            &Sample {
                select: &select,
                ..Sample::default()
            }
            .yaml(),
        );

        let selection = selection(vec![selected(delete(idle.clone()))]);
        let plan = apply::plan(&selection, &catalog, &host)?;

        host.tools
            .borrow_mut()
            .insert(strings(&query), Err(ToolError::Start(String::from("gone"))));

        let report = plan.run(Mode::Apply)?;

        assert!(
            matches!(outcomes(&report)[..], [Outcome::Cleaned { .. }]),
            "join {join:?}: {report:?}"
        );

        assert!(!idle.exists(), "join {join:?}");
    }

    Ok(())
}

#[cfg(unix)]
#[test]
fn a_busy_entry_is_not_matched_through_a_link_to_it_listed_before_it() -> TestResult {
    for (index, join) in ["cache", "./cache", ""].into_iter().enumerate() {
        let home = home(&format!("listed-entry-link-{index}"))?;
        let open = home.join(".var/app/org.example.Open");
        write(&open.join("cache/blob"), "x")?;
        std::os::unix::fs::symlink(&open, home.join(".var/app/a.alias"))?;

        let host = FakeHost::new(&home).with_tool(&BUSY_LISTING, Ok(""));
        let item = open.join(join);

        let catalog = catalog(&flatpak_like(join));
        let selection = selection(vec![selected(delete(item.clone()))]);
        let plan = apply::plan(&selection, &catalog, &host)?;

        host.tools.borrow_mut().insert(
            strings(&BUSY_LISTING),
            Ok(String::from("org.example.Open\n")),
        );

        let report = plan.run(Mode::Apply)?;

        assert_eq!(
            outcomes(&report),
            [Outcome::Refused {
                refusal: Refusal::Busy {
                    message: String::from("`org.example.Open` is running"),
                },
            }],
            "join {join:?}"
        );

        assert!(item.exists(), "join {join:?}");
    }

    Ok(())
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

#[cfg(unix)]
#[test]
fn deletes_an_item_holding_read_only_folders() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let home = home("delete-read-only")?;
    let locked = home.join(".cache/sample/pip.dist-info");
    write(&locked.join("RECORD"), "0123456789")?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))?;

    let item = home.join(".cache").join("sample");
    let report = run(
        &FakeHost::new(&home),
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    )?;

    if locked.exists() {
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
    }

    assert!(
        matches!(outcomes(&report)[..], [Outcome::Cleaned { .. }]),
        "{report:?}"
    );

    assert!(!item.exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn deleting_read_only_folders_leaves_a_linked_folder_outside_the_item() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let home = home("delete-read-only-link")?;
    let item = home.join(".cache").join("sample");
    let locked = item.join("pip.dist-info");
    let outside = home.join("outside");

    write(&locked.join("RECORD"), "0123456789")?;
    write(&outside.join("keep"), "0123456789")?;
    std::os::unix::fs::symlink(&outside, locked.join("link"))?;

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))?;
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o555))?;

    let report = run(
        &FakeHost::new(&home),
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    )?;

    let mode = fs::metadata(&outside)?.permissions().mode() & 0o777;
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o755))?;

    assert!(
        matches!(outcomes(&report)[..], [Outcome::Cleaned { .. }]),
        "{report:?}"
    );

    assert!(!item.exists());
    assert!(outside.join("keep").exists());
    assert_eq!(mode, 0o555);

    Ok(())
}

#[cfg(unix)]
#[test]
fn a_failed_delete_gives_each_read_only_folder_its_mode_back() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let home = home("delete-read-only-fails")?;
    let locked = home.join(".cache/sample/pip.dist-info");
    let sealed = locked.join("sealed");

    write(&sealed.join("RECORD"), "0123456789")?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))?;

    let item = home.join(".cache").join("sample");
    let chosen = selection(vec![selected(delete(item))]);
    let host = FakeHost::new(&home);

    // Sealed after the scan, as another program could.
    let mut is_sealed = false;
    let report = apply::plan(&chosen, &catalog(&Sample::default().yaml()), &host)?.run_with(
        Mode::Apply,
        &mut |_, _| {
            is_sealed = fs::set_permissions(&sealed, fs::Permissions::from_mode(0o000)).is_ok();

            ControlFlow::Continue(())
        },
    )?;

    assert!(is_sealed);

    let mode = fs::symlink_metadata(&locked)?.permissions().mode() & 0o777;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o755))?;

    assert!(
        matches!(outcomes(&report)[..], [Outcome::Failed { .. }]),
        "{report:?}"
    );

    assert_eq!(mode, 0o555);

    Ok(())
}

#[cfg(unix)]
#[test]
fn a_read_only_item_its_parent_keeps_gets_its_mode_back() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let home = home("delete-read-only-item-kept")?;
    let cache = home.join(".cache");
    let item = cache.join("sample");

    write(&item.join("RECORD"), "0123456789")?;
    fs::set_permissions(&item, fs::Permissions::from_mode(0o555))?;
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o555))?;

    let report = run(
        &FakeHost::new(&home),
        &Sample::default().yaml(),
        &selection(vec![selected(delete(item.clone()))]),
        Mode::Apply,
    )?;

    fs::set_permissions(&cache, fs::Permissions::from_mode(0o755))?;
    let mode = fs::symlink_metadata(&item)?.permissions().mode() & 0o777;

    assert!(
        matches!(outcomes(&report)[..], [Outcome::Failed { .. }]),
        "{report:?}"
    );

    assert_eq!(mode, 0o555);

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

    let host = FakeHost::new(&home).with_program("uv");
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
fn a_tool_that_is_not_installed_is_refused_with_its_reason() -> TestResult {
    let home = home("tool-missing")?;

    let yaml = Sample {
        select: "none",
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    }
    .yaml();

    let prune = Action::RunTool {
        argv: strings(&["uv", "cache", "clean"]),
    };

    let elsewhere = |entity_id: &str, target_id: &str| SelectedItem {
        entity_id: entity_id.to_owned(),
        target_id: target_id.to_owned(),
        action: prune.clone(),
    };

    let items = vec![
        selected(prune.clone()),
        elsewhere("sample", "gone"),
        elsewhere("other", "cache"),
    ];

    let host = FakeHost::new(&home);
    let report = run(&host, &yaml, &selection(items), Mode::Apply)?;

    let not_offered = Outcome::Refused {
        refusal: Refusal::NotOffered,
    };

    assert_eq!(
        outcomes(&report),
        [
            Outcome::Refused {
                refusal: Refusal::HeldBack {
                    message: String::from("`uv` is not installed")
                }
            },
            not_offered.clone(),
            not_offered
        ]
    );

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

    let tool = ["uv", "cache", "clean"];
    let host = FakeHost::new(&home).with_program("uv").with_tool(
        &tool,
        Err(ToolError::Status(String::from("exit status: 2"))),
    );

    let clean = format!("{{ run_tool: {} }}", yaml_list(&tool));
    let yaml = Sample {
        select: "none",
        clean: &clean,
        ..Sample::default()
    }
    .yaml();

    let prune = Action::RunTool {
        argv: strings(&tool),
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
fn each_item_is_announced_before_it_runs_with_what_finished() -> TestResult {
    let home = home("announced")?;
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
    let chosen = selection(vec![one.clone(), one.clone(), two.clone()]);

    let mut announced = Vec::new();
    let report = apply::plan(&chosen, &catalog(&yaml), &host)?.run_with(
        Mode::Apply,
        &mut |finished, next| {
            let exists = matches!(&next.action, Action::Delete { path } if path.exists());
            announced.push((finished.to_vec(), next.clone(), exists));

            ControlFlow::Continue(())
        },
    )?;

    let first = report.outcomes.first().cloned().ok_or("no outcome")?;

    assert_eq!(
        announced,
        [(Vec::new(), one, true), (vec![first], two, true)]
    );

    Ok(())
}

#[test]
fn a_stop_leaves_the_announced_item_and_every_later_one_untouched() -> TestResult {
    let home = home("stopped")?;
    for name in ["one", "two", "three"] {
        write(&home.join(".cache/sample").join(name).join("blob"), name)?;
    }

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: CHILDREN,
        ..Sample::default()
    }
    .yaml();

    let item = |name: &str| selected(delete(home.join(".cache/sample").join(name)));
    let two = item("two");
    let chosen = selection(vec![item("one"), two.clone(), item("three"), two.clone()]);

    let mut announced = 0;
    let report =
        apply::plan(&chosen, &catalog(&yaml), &host)?.run_with(Mode::Apply, &mut |_, next| {
            announced += 1;

            if *next == two {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })?;

    // Nothing is announced after the stop, and the duplicate of `two` is
    //  left out as on a full run.
    assert_eq!(announced, 2);
    assert!(
        matches!(
            outcomes(&report)[..],
            [
                Outcome::Cleaned { .. },
                Outcome::Untouched,
                Outcome::Untouched
            ]
        ),
        "{report:?}"
    );

    assert!(!home.join(".cache/sample/one").exists());
    assert!(home.join(".cache/sample/two/blob").exists());
    assert!(home.join(".cache/sample/three/blob").exists());
    assert_eq!(log(&home)?.lines().count(), 1);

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

/// Reads the real dump directory, the one `sudo rm` may reach, so it
/// checks nothing on a machine that holds no dump.
#[cfg(target_os = "linux")]
#[test]
fn an_elevated_delete_runs_rm_through_sudo() -> TestResult {
    let Some(dump) = fs::read_dir("/var/lib/systemd/coredump")
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .find(|path| path.is_file())
        })
    else {
        eprintln!("no file in /var/lib/systemd/coredump, nothing to check");
        return Ok(());
    };

    let home = home("elevated-delete-dump")?;
    let dump_text = dump.to_str().ok_or("the dump path is not UTF-8")?;

    let command = ["sudo", "--non-interactive", "--", "rm", "--", dump_text];
    let mut host = FakeHost::new(&home).with_tool(&command, Ok(""));
    host.root = Some(PathBuf::from("/"));

    let select = format!("{{ path: \"{{root}}{dump_text}\" }}");

    let report = run(
        &host,
        &Sample {
            elevate: true,
            select: &select,
            ..Sample::default()
        }
        .yaml(),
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

/// Two runs of one test binary share the target folder, so the second run
/// of a test must wait for the first instead of removing its fixture.
#[test]
fn a_second_run_of_a_test_leaves_the_running_fixture_alone() -> TestResult {
    const CHILD: &str = "PURGA_TEST_FIXTURE_CHILD";

    if std::env::var_os(CHILD).is_some() {
        home("held-by-a-running-test")?;

        return Ok(());
    }

    let home = home("held-by-a-running-test")?;
    write(&home.join("marker"), "")?;

    let waiting = Path::new(env!("CARGO_TARGET_TMPDIR")).join("apply-child-waiting");
    if waiting.exists() {
        fs::remove_file(&waiting)?;
    }

    let mut child = std::process::Command::new(std::env::current_exe()?)
        .args([
            "a_second_run_of_a_test_leaves_the_running_fixture_alone",
            "--exact",
        ])
        .env(CHILD, "")
        .env(WAITING, &waiting)
        .stdout(std::process::Stdio::null())
        .spawn()?;

    let deadline = Instant::now() + Duration::from_secs(60);
    while !waiting.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }

    let waited = waiting.exists();
    child.kill()?;
    child.wait()?;

    assert!(waited, "the second run never waited for the first");

    assert!(home.join("marker").exists());

    Ok(())
}
