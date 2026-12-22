//! The app's `purga` module against a fake host: what the script gets from a
//! scan, what a selection it sends cleans, and where its interface is loaded
//! from.

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use common::{FakeHost, Sample, TestResult, home, write};
use serde_json::{Value, json};

const CHILDREN: &str = r#"{ children: { dir: "{cache}/sample" } }"#;

fn install(home: &Path, sample: &Sample) -> TestResult {
    write(
        &home.join(".config/purga/definitions/sample.yaml"),
        &sample.yaml(),
    )
}

fn item(home: &Path, name: &str) -> Value {
    json!({
        "entity_id": "sample",
        "target_id": "cache",
        "action": { "verb": "delete", "path": home.join(".cache/sample").join(name) },
    })
}

fn selection(items: Vec<Value>) -> String {
    json!({ "schema": 1, "items": items }).to_string()
}

fn two_children(test: &str, sample: &Sample) -> Result<FakeHost, Box<dyn std::error::Error>> {
    let home = home(test)?;
    install(&home, sample)?;
    write(&home.join(".cache/sample/one/blob"), "one")?;
    write(&home.join(".cache/sample/two/blob"), "two")?;

    Ok(FakeHost::new(&home))
}

#[test]
fn scan_reports_an_installed_definition_with_its_items() -> TestResult {
    let host = two_children(
        "scan_reports",
        &Sample {
            select: CHILDREN,
            ..Sample::default()
        },
    )?;

    let scanned = purga_app::scan(&host)?;

    assert_eq!(scanned.get("warnings"), Some(&json!([])));
    let sample = scanned
        .pointer("/report/entities")
        .and_then(Value::as_array)
        .and_then(|entities| {
            entities
                .iter()
                .find(|entity| entity.get("id") == Some(&json!("sample")))
        })
        .ok_or("no sample entity")?;

    let sizes: Vec<Option<&Value>> = sample
        .pointer("/targets/0/items")
        .and_then(Value::as_array)
        .ok_or("no items")?
        .iter()
        .map(|item| item.get("size_bytes"))
        .collect();
    // The size is what the files take on disk, which differs per filesystem.
    assert_eq!(sizes.len(), 2);
    assert!(sizes.iter().all(|size| size.is_some_and(Value::is_u64)));

    Ok(())
}

// Linux allows any bytes in a name, and JSON holds only UTF-8 text.
#[cfg(target_os = "linux")]
#[test]
fn a_path_that_is_not_utf8_fails_the_scan() -> TestResult {
    use std::os::unix::ffi::OsStrExt;

    let host = two_children(
        "not_utf8",
        &Sample {
            select: CHILDREN,
            ..Sample::default()
        },
    )?;

    let name = std::ffi::OsStr::from_bytes(b"caf\xe9");
    write(
        &host.home.join(".cache/sample").join(name).join("blob"),
        "x",
    )?;

    assert_eq!(
        purga_app::scan(&host).map(|_| ()),
        Err(String::from("path contains invalid UTF-8 characters"))
    );

    Ok(())
}

#[test]
fn apply_cleans_only_the_checked_item() -> TestResult {
    let host = two_children(
        "apply_cleans",
        &Sample {
            select: CHILDREN,
            ..Sample::default()
        },
    )?;

    let report = purga_app::apply(&host, &selection(vec![item(&host.home, "one")]))?;

    assert_eq!(
        report.pointer("/outcomes/0/outcome/outcome"),
        Some(&json!("cleaned"))
    );

    assert_eq!(report.get("error"), Some(&Value::Null));

    assert!(!host.home.join(".cache/sample/one").exists());
    assert!(host.home.join(".cache/sample/two/blob").exists());

    Ok(())
}

// `/dev/full` opens, then fails every write with `ENOSPC`, so the first item
//  is deleted before its log line fails.
#[cfg(target_os = "linux")]
#[test]
fn a_log_that_cannot_be_written_comes_back_with_the_outcomes() -> TestResult {
    let host = two_children(
        "log_fails",
        &Sample {
            select: CHILDREN,
            ..Sample::default()
        },
    )?;

    let state = host.home.join(".local/state/purga");
    fs::create_dir_all(&state)?;
    std::os::unix::fs::symlink("/dev/full", state.join("operations.log"))?;

    let both = selection(vec![item(&host.home, "one"), item(&host.home, "two")]);
    let report = purga_app::apply(&host, &both)?;

    assert_eq!(
        report.pointer("/outcomes/0/outcome/outcome"),
        Some(&json!("cleaned"))
    );

    assert!(
        report
            .get("error")
            .and_then(Value::as_str)
            .is_some_and(|error| error.starts_with("cannot write the operations log"))
    );

    assert!(!host.home.join(".cache/sample/one").exists());
    assert!(host.home.join(".cache/sample/two/blob").exists());

    Ok(())
}

#[test]
fn a_clean_that_needs_sudo_is_refused() -> TestResult {
    let home = home("needs_sudo")?;
    let sample = Sample {
        elevate: true,
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    };

    install(&home, &sample)?;
    let host = FakeHost::new(&home);
    let clean = json!({
        "entity_id": "sample",
        "target_id": "cache",
        "action": { "verb": "run_tool", "argv": ["apt-get", "clean"] },
    });

    let refused = purga_app::apply(&host, &selection(vec![clean]));

    assert_eq!(
        refused,
        Err(String::from(
            "this clean needs `sudo`; run it with `purga apply` in a terminal"
        ))
    );

    assert_eq!(*host.runs.borrow(), Vec::<Vec<String>>::new());
    assert_eq!(host.sudo_prompts.get(), 0);

    Ok(())
}

#[test]
fn a_clean_with_an_unsafe_or_protected_target_is_refused() -> TestResult {
    for risk in ["unsafe", "protected"] {
        let host = two_children(
            &format!("{risk}_target"),
            &Sample {
                risk,
                select: CHILDREN,
                ..Sample::default()
            },
        )?;

        // Confirmed, so `purga-core` alone would clean the `protected` one.
        let confirmed = json!({
            "schema": 1,
            "items": [item(&host.home, "one")],
            "protected_overrides": ["sample/cache"],
        });

        let refused = purga_app::apply(&host, &confirmed.to_string());

        assert_eq!(
            refused,
            Err(String::from(
                "this clean has an `unsafe` or `protected` target; run it with `purga apply` in a terminal"
            )),
            "{risk}"
        );

        assert!(host.home.join(".cache/sample/one/blob").exists(), "{risk}");
    }

    Ok(())
}

#[test]
fn a_state_folder_that_is_the_config_folder_keeps_the_bundle_apart() -> TestResult {
    let home = home("shared_folder")?;
    let shared = home.join("purga");
    let mut host = FakeHost::new(&home);
    for variable in ["PURGA_CONFIG_DIR", "PURGA_STATE_DIR"] {
        host.env
            .insert(String::from(variable), shared.display().to_string());
    }

    let first = purga_app::interface_root(&host)?;
    let second = purga_app::interface_root(&host)?;

    assert_eq!(first, shared.join("bundled-app"));
    assert_eq!(second, first);
    assert_eq!(fs::read_dir(&first)?.count(), 1);

    Ok(())
}

#[test]
fn the_users_own_interface_wins_over_the_bundled_one() -> TestResult {
    let home = home("own_interface")?;
    let own = home.join(".config/purga/app");
    write(&own.join("main.js"), "export default null;")?;

    assert_eq!(purga_app::interface_root(&FakeHost::new(&home))?, own);

    Ok(())
}

#[test]
fn the_bundled_interface_is_written_under_the_state_folder() -> TestResult {
    let home = home("bundled_interface")?;

    let root = purga_app::interface_root(&FakeHost::new(&home))?;

    assert_eq!(root, home.join(".local/state/purga/bundled-app"));
    assert_eq!(
        fs::read_to_string(root.join("main.js"))?,
        include_str!("../app/main.js")
    );

    Ok(())
}

#[test]
fn the_module_declares_what_it_registers() {
    assert_eq!(
        purga_app::module(|| FakeHost::new(Path::new("/home/user")))
            .validate()
            .map_err(|error| error.message().to_owned()),
        Ok(())
    );
}
