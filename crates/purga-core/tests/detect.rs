//! The scan against a fake host and real fixture trees: what is offered,
//! what is held back and why.

use std::fs;
use std::time::{Duration, SystemTime};

mod common;

use common::{DAY, FakeHost, Sample, TestResult, catalog, delete, home, strings, write, yaml_list};
use purga_core::definitions::{self, Layer, Origin, Os, PathSpec, Selector, Source, ToolPath};
use purga_core::detect::{self, NotCleaned, Reason, ScanReport};
use purga_core::host::{Process, ToolError};
use purga_core::model::Action;
use purga_core::validator::{CommandPolicy, Validator};
use serde_json::json;

const PRUNE: &str = "{ run_tool: [docker, system, prune, --all, --force] }";

fn scan(host: &FakeHost, yaml: &str) -> ScanReport {
    detect::scan(&catalog(yaml), host, &Validator::for_host(host))
}

fn path_target(select: &str) -> String {
    Sample {
        select: &format!("\n{select}"),
        ..Sample::default()
    }
    .yaml()
}

fn items(report: &ScanReport) -> Vec<Action> {
    report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .flat_map(|target| &target.items)
        .map(|item| item.action.clone())
        .collect()
}

fn reasons(report: &ScanReport) -> Vec<Reason> {
    report
        .not_cleaned
        .iter()
        .map(|held| held.reason.clone())
        .collect()
}

#[test]
fn each_definition_is_announced_before_it_is_read() -> TestResult {
    let home = home("announced")?;
    let host = FakeHost::new(&home);
    let source = |id: &str, name: &str, detect: &str| Source {
        origin: Origin {
            layer: Layer::User,
            file: format!("{id}.yaml"),
        },
        text: Sample {
            id,
            name,
            detect,
            ..Sample::default()
        }
        .yaml(),
    };

    // "Second" is not installed, and is still announced before its check.
    let catalog = definitions::load(
        vec![
            source("first", "First", "always"),
            source("second", "Second", "{ any: [{ program: sample }] }"),
        ],
        &CommandPolicy::built_in(),
    );

    assert_eq!(catalog.problems, Vec::new());

    let mut announced = Vec::new();
    detect::scan_with(
        &catalog,
        &host,
        &Validator::for_host(&host),
        &mut |progress| {
            announced.push((progress.index, progress.total, progress.name.to_owned()));
        },
    );

    assert_eq!(
        announced,
        [
            (0, 2, String::from("First")),
            (1, 2, String::from("Second"))
        ]
    );

    Ok(())
}

#[test]
fn whole_report_serializes_for_scan_json() -> TestResult {
    let home = home("report-json")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let host = FakeHost::new(&home);

    let report = scan(&host, &path_target("      path: \"{cache}/sample\""));
    let size = detect::measure(&home.join(".cache/sample"))?.bytes;
    let path = home.join(".cache").join("sample").display().to_string();

    assert!(size > 0);
    assert_eq!(
        serde_json::to_value(&report)?,
        json!({
            "schema": 1,
            "entities": [{
                "id": "sample",
                "name": "Sample",
                "kind": "toolchain",
                "tags": [],
                "origin": { "layer": "user", "file": "sample.yaml" },
                "targets": [{
                    "id": "cache",
                    "label": "Sample cache",
                    "description": "Files the sample tool downloads again.",
                    "risk": "safe",
                    "elevate": false,
                    "items": [{
                        "entity_id": "sample",
                        "target_id": "cache",
                        "label": path,
                        "description": "Files the sample tool downloads again.",
                        "risk": "safe",
                        "size_bytes": size,
                        "action": { "verb": "delete", "path": path },
                    }],
                }],
            }],
            "not_cleaned": [],
        })
    );

    Ok(())
}

#[test]
fn missing_path_offers_nothing_and_reports_nothing() -> TestResult {
    let home = home("missing-path")?;
    let host = FakeHost::new(&home);

    for select in [
        "path: \"{cache}/sample\"",
        "children: { dir: \"{cache}/sample\" }",
    ] {
        let report = scan(&host, &path_target(&format!("      {select}")));

        assert_eq!(items(&report), []);
        assert_eq!(report.not_cleaned, []);
    }

    Ok(())
}

#[test]
fn undetected_entity_is_hidden() -> TestResult {
    let home = home("undetected")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let host = FakeHost::new(&home);
    let yaml = Sample {
        detect: "{ any: [{ program: sample }] }",
        ..Sample::default()
    }
    .yaml();

    assert!(scan(&host, &yaml).entities.is_empty());
    assert_eq!(scan(&host.with_program("sample"), &yaml).entities.len(), 1);

    Ok(())
}

#[test]
fn path_probe_detects_by_existence() -> TestResult {
    let home = home("path-probe")?;
    let host = FakeHost::new(&home);
    let yaml = Sample {
        detect: r#"{ any: [{ path: "{data}/sample" }] }"#,
        ..Sample::default()
    }
    .yaml();

    assert!(scan(&host, &yaml).entities.is_empty());
    fs::create_dir_all(home.join(".local/share/sample"))?;
    assert_eq!(scan(&host, &yaml).entities.len(), 1);

    Ok(())
}

#[test]
fn target_for_another_system_is_hidden() -> TestResult {
    let home = home("other-os")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Macos;

    let report = scan(&host, &path_target("      path: \"{cache}/sample\""));

    assert!(report.entities.is_empty());

    Ok(())
}

fn everywhere(select: &str) -> String {
    Sample {
        os: "[linux, macos, windows]",
        select: &format!("\n{select}"),
        ..Sample::default()
    }
    .yaml()
}

#[test]
fn macos_bases_live_under_library() -> TestResult {
    let home = home("macos-bases")?;
    write(&home.join("Library/Caches/sample/blob"), "x")?;
    write(&home.join("Library/Application Support/sample/blob"), "x")?;
    write(&home.join(".local/state/sample/blob"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Macos;

    let cache = scan(&host, &everywhere("      path: \"{cache}/sample\""));
    let data = scan(&host, &everywhere("      path: \"{data}/sample\""));
    let state = scan(&host, &everywhere("      path: \"{state}/sample\""));

    assert_eq!(items(&cache), [delete(home.join("Library/Caches/sample"))]);
    assert_eq!(
        items(&data),
        [delete(home.join("Library/Application Support/sample"))]
    );

    assert_eq!(items(&state), []);

    host.operating_system = Os::Linux;
    let linux = scan(&host, &everywhere("      path: \"{state}/sample\""));
    assert_eq!(items(&linux), [delete(home.join(".local/state/sample"))]);

    Ok(())
}

#[test]
fn windows_bases_come_from_the_app_data_variables() -> TestResult {
    let home = home("windows-bases")?;
    write(&home.join("AppData/Local/sample/blob"), "x")?;
    write(&home.join("AppData/Roaming/sample/blob"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Windows;
    let cache = everywhere("      path: \"{cache}/sample\"");
    let state = everywhere("      path: \"{state}/sample\"");

    assert_eq!(items(&scan(&host, &cache)), []);
    assert_eq!(
        items(&scan(&host, &everywhere("      path: \"{data}/sample\""))),
        []
    );

    host.env.insert(
        String::from("LOCALAPPDATA"),
        home.join("AppData/Local").display().to_string(),
    );

    host.env.insert(
        String::from("APPDATA"),
        home.join("AppData/Roaming").display().to_string(),
    );

    let data = scan(&host, &everywhere("      path: \"{data}/sample\""));

    assert_eq!(
        items(&scan(&host, &cache)),
        [delete(home.join("AppData/Local/sample"))]
    );

    assert_eq!(items(&data), [delete(home.join("AppData/Roaming/sample"))]);
    assert_eq!(items(&scan(&host, &state)), []);

    // Cargo runs integration tests from the package root, where `tests` exists.
    host.env
        .insert(String::from("LOCALAPPDATA"), String::from("tests"));

    let relative = scan(&host, &everywhere("      path: \"{cache}\""));

    assert_eq!(items(&relative), []);
    assert_eq!(relative.not_cleaned, []);

    Ok(())
}

fn owned_target(owner: &str) -> String {
    Sample {
        extra: &format!("    owners:\n      - {owner}\n"),
        ..Sample::default()
    }
    .yaml()
}

fn process(name: &str, command_line: &str) -> Process {
    Process {
        name: name.to_owned(),
        command_line: command_line.to_owned(),
    }
}

fn held_back(reason: Reason) -> NotCleaned {
    NotCleaned {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        item: None,
        reason,
    }
}

#[test]
fn running_owner_holds_the_target_back() -> TestResult {
    let home = home("owner-running")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.processes = Some(vec![process("sample", "sample serve")]);

    let report = scan(&host, &owned_target("process: sample"));

    assert_eq!(items(&report), []);
    assert_eq!(
        report.not_cleaned,
        [held_back(Reason::OwnerRunning {
            owner: String::from("sample")
        })]
    );

    Ok(())
}

#[test]
fn owner_that_is_not_running_lets_the_target_through() -> TestResult {
    let home = home("owner-idle")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.processes = Some(vec![
        process("other", "other --sample"),
        process("systemd-journal", ""),
        process("sample-indexer", ""),
    ]);

    let report = scan(&host, &owned_target("process: sample-indexer-daemon"));

    assert_eq!(items(&report), [delete(home.join(".cache/sample"))]);

    Ok(())
}

#[test]
fn unreadable_process_list_holds_the_target_back() -> TestResult {
    let home = home("owner-unknown")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.processes = None;

    let report = scan(&host, &owned_target("process: sample"));

    assert_eq!(items(&report), []);
    assert_eq!(report.not_cleaned, [held_back(Reason::OwnerUnknown)]);

    Ok(())
}

#[cfg(unix)]
#[test]
fn a_linked_configuration_folder_stays_denied_where_it_leads() -> TestResult {
    let home = home("linked-config")?;
    write(&home.join("dotfiles/config/sample/blob"), "x")?;
    std::os::unix::fs::symlink(home.join("dotfiles/config"), home.join(".config"))?;

    let report = scan(
        &FakeHost::new(&home),
        &path_target("      path: \"{home}/dotfiles/config/sample\""),
    );

    assert_eq!(items(&report), []);

    Ok(())
}

#[cfg(unix)]
#[test]
fn an_unreadable_part_holds_the_item_back() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let home = home("unreadable-part")?;
    write(&home.join(".cache/sample/blob"), "x")?;

    let locked = home.join(".cache/sample/locked");
    fs::create_dir(&locked)?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;

    let report = scan(
        &FakeHost::new(&home),
        &path_target("      path: \"{cache}/sample\""),
    );

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
    assert_eq!(items(&report), []);
    assert!(
        matches!(reasons(&report).as_slice(), [Reason::Unreadable { .. }]),
        "{:?}",
        report.not_cleaned
    );

    Ok(())
}

#[test]
fn command_owner_matches_a_command_line_fragment() -> TestResult {
    let home = home("owner-command")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.processes = Some(vec![process("node", "node /opt/sample/cli.js serve")]);

    let report = scan(&host, &owned_target("command: sample/cli.js"));

    assert_eq!(
        reasons(&report),
        [Reason::OwnerRunning {
            owner: String::from("sample/cli.js")
        }]
    );

    Ok(())
}

#[test]
fn command_owner_matches_past_a_glued_occurrence_it_overlaps() -> TestResult {
    let home = home("owner-command-overlap")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.processes = Some(vec![process("tool", "xa-a-a")]);

    let report = scan(&host, &owned_target("command: a-a"));

    assert_eq!(
        reasons(&report),
        [Reason::OwnerRunning {
            owner: String::from("a-a")
        }]
    );

    Ok(())
}

#[test]
fn owner_matches_in_any_case_on_macos_and_windows_only() -> TestResult {
    let home = home("owner-case")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    write(&home.join("Library/Caches/sample/blob"), "x")?;
    write(&home.join("AppData/Local/sample/blob"), "x")?;

    let target = |owner: &str| {
        Sample {
            os: "[linux, macos, windows]",
            extra: &format!("    owners:\n      - {owner}\n"),
            ..Sample::default()
        }
        .yaml()
    };

    let mut host = FakeHost::new(&home);
    host.processes = Some(vec![
        process("SAMPLE", r"C:\Sample\SAMPLE.EXE --serve"),
        process("IAMPLE", ""),
        process("tool", "/Apps/ΟΣ.app/tool"),
        process("STRAẞE", ""),
        process("\u{212A}", ""),
        process("\u{2126}", ""),
    ]);

    host.env.insert(
        String::from("LOCALAPPDATA"),
        home.join("AppData/Local").display().to_string(),
    );

    for owner in ["process: sample", "command: Sample.exe"] {
        assert_eq!(items(&scan(&host, &target(owner))).len(), 1);
    }

    for operating_system in [Os::Macos, Os::Windows] {
        host.operating_system = operating_system;

        for (owner, name) in [
            ("process: sample", "sample"),
            ("process: ſample", "ſample"),
            ("process: ıample", "ıample"),
            ("process: Sample", "Sample"),
            ("command: Sample.exe", "Sample.exe"),
            ("command: ſample.exe", "ſample.exe"),
            ("command: ΟΣ", "ΟΣ"),
            ("process: straße", "straße"),
            ("process: k", "k"),
            ("process: ω", "ω"),
        ] {
            assert_eq!(
                reasons(&scan(&host, &target(owner))),
                [Reason::OwnerRunning {
                    owner: String::from(name)
                }],
                "{operating_system:?}"
            );
        }
    }

    Ok(())
}

#[test]
fn long_process_name_matches_its_truncated_kernel_name() -> TestResult {
    let home = home("owner-truncated")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.processes = Some(vec![process("sample-indexer-", "")]);

    let report = scan(&host, &owned_target("process: sample-indexer-daemon"));

    assert_eq!(
        reasons(&report),
        [Reason::OwnerRunning {
            owner: String::from("sample-indexer-daemon")
        }]
    );

    Ok(())
}

const RUNNING: [&str; 3] = ["flatpak", "ps", "--columns=application"];

fn busy_caches() -> String {
    format!(
        "      children:\n        dir: \"{{home}}/.var/app\"\n        join: cache\n        busy_if_listed_by: {}",
        yaml_list(&RUNNING)
    )
}

#[test]
fn children_hold_back_an_entry_the_busy_tool_lists() -> TestResult {
    let home = home("children-busy")?;
    write(&home.join(".var/app/org.example.Idle/cache/blob"), "x")?;
    write(&home.join(".var/app/org.example.Open/cache/blob"), "x")?;
    write(&home.join(".var/app/org.example.Bare/config/settings"), "x")?;

    let host = FakeHost::new(&home).with_tool(&RUNNING, Ok("org.example.Open\n"));

    let report = scan(&host, &path_target(&busy_caches()));

    assert_eq!(
        items(&report),
        [delete(home.join(".var/app/org.example.Idle/cache"))]
    );

    assert_eq!(
        report.not_cleaned,
        [NotCleaned {
            item: Some(
                home.join(".var")
                    .join("app")
                    .join("org.example.Open")
                    .join("cache")
                    .display()
                    .to_string()
            ),
            ..held_back(Reason::OwnerRunning {
                owner: String::from("org.example.Open")
            })
        }]
    );

    Ok(())
}

#[test]
fn children_offer_nothing_when_the_busy_tool_fails() -> TestResult {
    let home = home("children-busy-fails")?;
    write(&home.join(".var/app/org.example.Idle/cache/blob"), "x")?;
    let host = FakeHost::new(&home).with_tool(
        &RUNNING,
        Err(ToolError::Status(String::from("exit status: 1"))),
    );

    let report = scan(&host, &path_target(&busy_caches()));

    assert_eq!(items(&report), []);
    assert_eq!(
        reasons(&report),
        [Reason::ToolFailed {
            message: String::from("exited with exit status: 1")
        }]
    );

    Ok(())
}

#[test]
fn age_gate_holds_back_a_recent_item() -> TestResult {
    let home = home("too-young")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    let yaml = Sample {
        extra: "    age_days: 7\n",
        ..Sample::default()
    }
    .yaml();

    let mut newest = SystemTime::UNIX_EPOCH;
    for path in [home.join(".cache/sample"), home.join(".cache/sample/blob")] {
        newest = newest.max(path.metadata()?.modified()?);
    }

    host.now = newest + 7 * DAY - Duration::from_secs(1);
    assert_eq!(items(&scan(&host, &yaml)), []);

    host.now = newest + 7 * DAY;
    assert_eq!(
        items(&scan(&host, &yaml)),
        [delete(home.join(".cache/sample"))]
    );

    host.now = SystemTime::now() + 2 * DAY;
    let report = scan(&host, &yaml);
    assert_eq!(items(&report), []);
    assert_eq!(
        report.not_cleaned,
        [NotCleaned {
            item: Some(home.join(".cache").join("sample").display().to_string()),
            ..held_back(Reason::TooYoung {
                age_days: 7,
                changed_days_ago: 2
            })
        }]
    );

    Ok(())
}

#[test]
fn children_offer_each_entry() -> TestResult {
    let home = home("children")?;
    write(&home.join(".cache/thumbnails/large/a.png"), "x")?;
    write(&home.join(".cache/thumbnails/normal/b.png"), "x")?;
    let host = FakeHost::new(&home);

    let report = scan(
        &host,
        &path_target("      children: { dir: \"{cache}/thumbnails\" }"),
    );

    assert_eq!(
        items(&report),
        [
            delete(home.join(".cache/thumbnails/large")),
            delete(home.join(".cache/thumbnails/normal")),
        ]
    );

    Ok(())
}

#[test]
fn environment_path_wins_when_absolute() -> TestResult {
    let home = home("env-path")?;
    write(&home.join("custom/_cacache/blob"), "x")?;
    write(&home.join(".npm/_cacache/blob"), "x")?;
    let yaml = path_target(
        "      path: { env: NPM_CONFIG_CACHE, default: \"{home}/.npm\", join: _cacache }",
    );

    let mut host = FakeHost::new(&home);
    host.env.insert(
        String::from("NPM_CONFIG_CACHE"),
        home.join("custom").display().to_string(),
    );

    assert_eq!(
        items(&scan(&host, &yaml)),
        [delete(home.join("custom/_cacache"))]
    );

    host.env.insert(
        String::from("NPM_CONFIG_CACHE"),
        String::from("relative/dir"),
    );

    assert_eq!(
        items(&scan(&host, &yaml)),
        [delete(home.join(".npm/_cacache"))]
    );

    Ok(())
}

#[test]
fn environment_folder_without_a_marker_is_held_back() -> TestResult {
    let home = home("env-unmarked")?;
    write(&home.join("work/notes.txt"), "keep")?;
    write(&home.join("tool/1.2.3/Sample/bin"), "x")?;
    write(&home.join(".cache/sample/blob"), "x")?;

    let yaml = path_target(
        "      path: { env: SAMPLE_CACHE, default: \"{cache}/sample\", markers: [state.db, \"*/Sample\"] }",
    );

    let mut host = FakeHost::new(&home);
    host.env.insert(
        String::from("SAMPLE_CACHE"),
        home.join("work").display().to_string(),
    );

    let report = scan(&host, &yaml);

    assert_eq!(items(&report), []);
    assert_eq!(
        serde_json::to_value(reasons(&report))?,
        json!([{
            "reason": "unmarked",
            "env": "SAMPLE_CACHE",
            "folder": home.join("work"),
            "markers": ["state.db", "*/Sample"],
        }])
    );

    host.env.insert(
        String::from("SAMPLE_CACHE"),
        home.join("tool").display().to_string(),
    );

    assert_eq!(items(&scan(&host, &yaml)), [delete(home.join("tool"))]);

    host.env
        .insert(String::from("SAMPLE_CACHE"), String::from("work"));

    assert_eq!(
        items(&scan(&host, &yaml)),
        [delete(home.join(".cache/sample"))]
    );

    host.env.remove("SAMPLE_CACHE");

    assert_eq!(
        items(&scan(&host, &yaml)),
        [delete(home.join(".cache/sample"))]
    );

    Ok(())
}

#[test]
fn relative_xdg_value_is_ignored() -> TestResult {
    let home = home("xdg-relative")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let mut host = FakeHost::new(&home);
    host.env
        .insert(String::from("XDG_CACHE_HOME"), String::from("elsewhere"));

    let report = scan(&host, &path_target("      path: \"{cache}/sample\""));

    assert_eq!(items(&report), [delete(home.join(".cache/sample"))]);

    Ok(())
}

#[test]
fn every_linux_base_follows_its_xdg_variable() -> TestResult {
    let home = home("xdg-absolute")?;
    let bases = [
        ("{cache}", "XDG_CACHE_HOME"),
        ("{data}", "XDG_DATA_HOME"),
        ("{state}", "XDG_STATE_HOME"),
    ];

    for (base, variable) in bases {
        let moved = home.join("moved").join(variable);
        write(&moved.join("sample/blob"), "x")?;
        let mut host = FakeHost::new(&home);
        host.env
            .insert(String::from(variable), moved.display().to_string());

        let report = scan(
            &host,
            &path_target(&format!("      path: \"{base}/sample\"")),
        );

        assert_eq!(items(&report), [delete(moved.join("sample"))], "{variable}");
    }

    Ok(())
}

const MODULE_CACHE: [&str; 3] = ["go", "env", "GOMODCACHE"];

#[test]
fn relative_tool_answer_is_ignored() -> TestResult {
    let home = home("tool-relative")?;
    write(&home.join(".cache/sample/blob"), "x")?;
    let host = FakeHost::new(&home).with_tool(&MODULE_CACHE, Ok("relative/dir\n"));

    let report = scan(
        &host,
        &path_target(&format!(
            "      path: {{ tool: {}, default: \"{{cache}}/sample\" }}",
            yaml_list(&MODULE_CACHE)
        )),
    );

    assert_eq!(items(&report), [delete(home.join(".cache/sample"))]);

    Ok(())
}

/// The sample catalog with `select` swapped in after `definitions::load`
/// checked it.
fn unchecked(select: &Selector) -> definitions::Catalog {
    let mut catalog = catalog(&Sample::default().yaml());
    for loaded in &mut catalog.definitions {
        for target in &mut loaded.definition.targets {
            target.select = select.clone();
        }
    }

    catalog
}

#[test]
fn a_query_the_policy_refuses_never_runs_even_in_a_hand_built_catalog() -> TestResult {
    let home = home("unchecked-query")?;
    write(&home.join(".cache/sample/blob"), "x")?;

    let elsewhere = home.join(".cache/other").display().to_string();
    let query = ["sample", "--print-cache"];
    let host = FakeHost::new(&home).with_tool(&query, Ok(&elsewhere));
    let validator = Validator::for_host(&host);

    let listed = detect::scan(
        &unchecked(&Selector::ToolList(strings(&query))),
        &host,
        &validator,
    );

    let answered = detect::scan(
        &unchecked(&Selector::Path(PathSpec::Tool(ToolPath {
            tool: strings(&query),
            default: String::from("{cache}/sample"),
            join: None,
        }))),
        &host,
        &validator,
    );

    assert!(matches!(
        reasons(&listed).as_slice(),
        [Reason::Denied { .. }]
    ));

    assert_eq!(items(&answered), [delete(home.join(".cache/sample"))]);
    assert_eq!(*host.runs.borrow(), Vec::<Vec<String>>::new());

    Ok(())
}

#[test]
fn environment_pointing_at_a_denied_path_is_refused() -> TestResult {
    let home = home("env-denied")?;
    write(&home.join(".ssh/id_sample"), "secret")?;
    let mut host = FakeHost::new(&home);
    host.env.insert(
        String::from("SAMPLE_CACHE"),
        home.join(".ssh").display().to_string(),
    );

    let report = scan(
        &host,
        &path_target(
            "      path: { env: SAMPLE_CACHE, default: \"{cache}/sample\", markers: [id_sample] }",
        ),
    );

    assert_eq!(items(&report), []);
    assert!(matches!(
        reasons(&report).as_slice(),
        [Reason::Denied { .. }]
    ));

    assert!(home.join(".ssh/id_sample").exists());

    Ok(())
}

fn projects_target(depth: u32) -> String {
    path_target(&format!(
        "      projects:\n        roots: [\"{{home}}\"]\n        depth: {depth}\n        names: [.venv]\n        guarded:\n          - {{ name: target, marker: Cargo.toml }}"
    ))
}

#[test]
fn overlapping_project_roots_offer_each_folder_once() -> TestResult {
    let home = home("projects-overlap")?;
    write(&home.join("code/app/.venv/lib/x.py"), "x")?;

    let host = FakeHost::new(&home);
    let target = path_target(
        "      projects:\n        roots: [\"{home}/code\", \"{home}/code/app\"]\n        depth: 8\n        names: [.venv]",
    );

    let report = scan(&host, &target);

    assert_eq!(items(&report), [delete(home.join("code/app/.venv"))]);

    Ok(())
}

#[test]
fn projects_find_listed_and_guarded_artifacts() -> TestResult {
    let home = home("projects")?;
    write(&home.join("code/app/.venv/lib/x.py"), "x")?;
    write(&home.join("code/crate/Cargo.toml"), "[package]")?;
    write(&home.join("code/crate/target/debug/bin"), "x")?;

    write(
        &home.join("code/notes/target/keep.md"),
        "not a build directory",
    )?;

    write(
        &home.join("code/notes/target/.venv/x"),
        "under a guarded name",
    )?;

    write(&home.join("code/repo/.git/.venv/x"), "inside git")?;

    let host = FakeHost::new(&home);

    let report = scan(&host, &projects_target(8));

    assert_eq!(
        items(&report),
        [
            delete(home.join("code/app/.venv")),
            delete(home.join("code/crate/target")),
        ]
    );

    Ok(())
}

#[test]
fn projects_stop_at_the_depth_limit() -> TestResult {
    let home = home("projects-depth")?;
    write(&home.join("one/.venv/x"), "x")?;
    write(&home.join("one/two/.venv/x"), "x")?;
    let host = FakeHost::new(&home);

    let report = scan(&host, &projects_target(2));

    assert_eq!(items(&report), [delete(home.join("one/.venv"))]);

    Ok(())
}

#[test]
fn projects_never_enter_a_denied_directory() -> TestResult {
    let home = home("projects-denied")?;
    write(&home.join(".config/tool/.venv/x"), "x")?;
    write(&home.join("Library/Keychains/tool/.venv/x"), "x")?;
    let host = FakeHost::new(&home);

    let report = scan(&host, &projects_target(8));

    assert_eq!(items(&report), []);
    assert_eq!(report.not_cleaned, []);

    Ok(())
}

#[test]
fn projects_never_enter_a_hidden_directory() -> TestResult {
    let home = home("projects-hidden")?;
    write(&home.join(".venv/x"), "x")?;
    write(&home.join(".cache/uv/builds/env/.venv/x"), "x")?;
    write(&home.join(".npm/_npx/abc/node_modules/package.json"), "{}")?;

    let host = FakeHost::new(&home);

    let report = scan(&host, &projects_target(8));

    assert_eq!(items(&report), [delete(home.join(".venv"))]);

    Ok(())
}

#[test]
fn projects_enter_a_hidden_git_checkout() -> TestResult {
    let home = home("projects-hidden-checkout")?;
    write(&home.join("code/app/.app-review/.git"), "gitdir: elsewhere")?;
    write(&home.join("code/app/.app-review/api/.venv/x"), "x")?;
    write(&home.join("code/app/.notes/api/.venv/x"), "x")?;

    let host = FakeHost::new(&home);

    let report = scan(&host, &projects_target(8));

    assert_eq!(
        items(&report),
        [delete(home.join("code/app/.app-review/api/.venv"))]
    );

    Ok(())
}

#[cfg(unix)]
#[test]
fn projects_never_follow_a_symlink() -> TestResult {
    let home = home("projects-symlink")?;
    let outside = home.with_file_name("outside");
    write(&outside.join("project/.venv/x"), "x")?;
    std::os::unix::fs::symlink(&outside, home.join("link"))?;

    let host = FakeHost::new(&home);

    let report = scan(&host, &projects_target(8));

    assert_eq!(items(&report), []);

    Ok(())
}

#[test]
fn versions_keep_the_newest_file() -> TestResult {
    let home = home("versions")?;
    for version in ["1.0", "2.0", "3.0"] {
        write(
            &home.join(format!(".local/share/sample/versions/{version}")),
            "x",
        )?;

        std::thread::sleep(Duration::from_millis(20));
    }
    let host = FakeHost::new(&home);

    let report = scan(
        &host,
        &path_target(
            "      versions:\n        dir: \"{data}/sample/versions\"\n        keep_newest: 1",
        ),
    );

    assert_eq!(
        items(&report),
        [
            delete(home.join(".local/share/sample/versions/2.0")),
            delete(home.join(".local/share/sample/versions/1.0")),
        ]
    );

    Ok(())
}

#[test]
fn versions_keep_the_one_the_launcher_runs() -> TestResult {
    let home = home("versions-launcher")?;
    for version in ["1.0", "2.0", "3.0"] {
        write(
            &home.join(format!(".local/share/sample/versions/{version}/bin")),
            "x",
        )?;

        std::thread::sleep(Duration::from_millis(20));
    }
    let keeping = |newest: u32| {
        path_target(&format!(
            "      versions:\n        dir: \"{{data}}/sample/versions\"\n        keep_newest: {newest}\n        keep_launcher: sample"
        ))
    };

    let target = keeping(1);
    write(&home.join("bin/sample"), "x")?;
    let mut host = FakeHost::new(&home);

    let missing = scan(&host, &target);

    host.programs
        .insert(String::from("sample"), home.join("bin/sample"));

    let outside = scan(&host, &target);

    host.programs.insert(
        String::from("sample"),
        home.join(".local/share/sample/versions/1.0/bin"),
    );

    let report = scan(&host, &target);

    let all_kept = scan(&FakeHost::new(&home), &keeping(3));

    for unknown in [missing, outside] {
        assert_eq!(items(&unknown), []);
        assert_eq!(
            reasons(&unknown),
            [Reason::LauncherUnknown {
                launcher: String::from("sample")
            }]
        );
    }
    assert_eq!(
        items(&report),
        [delete(home.join(".local/share/sample/versions/2.0"))]
    );

    assert_eq!(items(&all_kept), []);
    assert_eq!(reasons(&all_kept), []);

    Ok(())
}

fn volumes() -> String {
    let select = format!("{{ tool_list: {} }}", yaml_list(&LIST));

    Sample {
        select: &select,
        clean: r#"{ run_tool: [docker, volume, rm, "{item}"] }"#,
        risk: "unsafe",
        ..Sample::default()
    }
    .yaml()
}

const LIST: [&str; 6] = [
    "docker",
    "volume",
    "ls",
    "--filter",
    "dangling=true",
    "--quiet",
];

fn remove_volume(name: &str) -> Action {
    Action::RunTool {
        argv: ["docker", "volume", "rm", name]
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
    }
}

#[test]
fn tool_list_offers_one_item_per_line() -> TestResult {
    let home = home("tool-list")?;
    let host = FakeHost::new(&home).with_tool(&LIST, Ok("beta\nalpha\n\nalpha\n"));

    let report = scan(&host, &volumes());

    assert_eq!(
        items(&report),
        [remove_volume("alpha"), remove_volume("beta")]
    );

    Ok(())
}

#[test]
fn tool_list_item_with_shell_syntax_is_refused() -> TestResult {
    let home = home("tool-list-hostile")?;
    let host = FakeHost::new(&home).with_tool(&LIST, Ok("good\nbad;rm -rf ~\n"));

    let report = scan(&host, &volumes());

    assert_eq!(items(&report), [remove_volume("good")]);
    assert!(matches!(
        reasons(&report).as_slice(),
        [Reason::Denied { .. }]
    ));

    Ok(())
}

#[test]
fn failing_list_tool_is_reported() -> TestResult {
    let home = home("tool-list-failed")?;
    let host = FakeHost::new(&home).with_tool(
        &LIST,
        Err(ToolError::Status(String::from("exit status: 1"))),
    );

    let report = scan(&host, &volumes());

    assert_eq!(items(&report), []);
    assert_eq!(
        reasons(&report),
        [Reason::ToolFailed {
            message: String::from("exited with exit status: 1")
        }]
    );

    Ok(())
}

#[test]
fn no_items_target_is_one_tool_call() -> TestResult {
    let home = home("no-items")?;
    let host = FakeHost::new(&home).with_program("docker");

    let report = scan(
        &host,
        &Sample {
            select: "none",
            clean: PRUNE,
            risk: "unsafe",
            ..Sample::default()
        }
        .yaml(),
    );

    let sizes: Vec<Option<u64>> = report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .flat_map(|target| &target.items)
        .map(|item| item.size_bytes)
        .collect();

    assert_eq!(sizes, [None]);

    Ok(())
}

fn uv_cache() -> String {
    Sample {
        select: r#"{ path: "{cache}/uv" }"#,
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    }
    .yaml()
}

#[test]
fn path_cleaned_by_a_tool_is_measured() -> TestResult {
    let home = home("tool-path")?;
    write(&home.join(".cache/uv/archive/blob"), "x")?;
    let host = FakeHost::new(&home).with_program("uv");

    let report = scan(&host, &uv_cache());

    let expected = detect::measure(&home.join(".cache/uv"))?.bytes;
    let found: Vec<(Option<u64>, Action)> = report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .flat_map(|target| &target.items)
        .map(|item| (item.size_bytes, item.action.clone()))
        .collect();

    assert_eq!(
        found,
        [(
            Some(expected),
            Action::RunTool {
                argv: vec![
                    String::from("uv"),
                    String::from("cache"),
                    String::from("clean")
                ]
            }
        )]
    );

    Ok(())
}

#[test]
fn a_tool_that_is_not_installed_holds_the_target_back() -> TestResult {
    let home = home("tool-missing")?;
    write(&home.join(".cache/uv/archive/blob"), "x")?;

    let report = scan(&FakeHost::new(&home), &uv_cache());

    let missing = Reason::ToolMissing {
        tool: String::from("uv"),
    };

    assert_eq!(missing.to_string(), "`uv` is not installed");
    assert_eq!(items(&report), []);
    assert_eq!(report.not_cleaned, [held_back(missing)]);

    Ok(())
}

#[test]
fn a_missing_tool_holds_nothing_back_when_there_is_nothing_to_clean() -> TestResult {
    let home = home("tool-missing-empty")?;

    let report = scan(&FakeHost::new(&home), &uv_cache());

    assert_eq!(items(&report), []);
    assert_eq!(report.not_cleaned, []);

    Ok(())
}

#[test]
fn a_missing_tool_holds_nothing_back_when_every_item_is_too_young() -> TestResult {
    let home = home("tool-missing-young")?;
    write(&home.join(".cache/uv/archive/blob"), "x")?;
    let yaml = Sample {
        select: r#"{ path: "{cache}/uv" }"#,
        clean: "{ run_tool: [uv, cache, clean] }",
        extra: "    age_days: 7\n",
        ..Sample::default()
    }
    .yaml();

    let mut host = FakeHost::new(&home);
    host.now = SystemTime::now() + 2 * DAY;

    let report = scan(&host, &yaml);

    assert_eq!(items(&report), []);
    assert_eq!(
        report.not_cleaned,
        [NotCleaned {
            item: Some(home.join(".cache").join("uv").display().to_string()),
            ..held_back(Reason::TooYoung {
                age_days: 7,
                changed_days_ago: 2
            })
        }]
    );

    Ok(())
}

#[test]
fn an_empty_path_holds_back_a_target_whose_tool_is_missing() -> TestResult {
    let home = home("tool-empty-path")?;
    write(&home.join(".cache/uv/archive/blob"), "x")?;

    let mut host = FakeHost::new(&home);
    host.env.insert(String::from("PATH"), String::new());

    let report = scan(&host, &uv_cache());

    assert_eq!(items(&report), []);
    assert_eq!(
        report.not_cleaned,
        [held_back(Reason::ToolMissing {
            tool: String::from("uv"),
        })]
    );

    Ok(())
}

/// Without `PATH` the launcher searches its own default directories, which
/// the scan cannot see, so the launch decides.
#[test]
fn a_tool_stays_offered_when_path_is_not_set() -> TestResult {
    let home = home("tool-no-path")?;
    write(&home.join(".cache/uv/archive/blob"), "x")?;

    let mut host = FakeHost::new(&home);
    host.env.remove("PATH");

    let report = scan(&host, &uv_cache());

    assert_eq!(items(&report).len(), 1);
    assert_eq!(report.not_cleaned, []);

    Ok(())
}

#[test]
fn an_elevated_tool_off_the_users_path_stays_offered() -> TestResult {
    let home = home("tool-elevated")?;
    let elevated = Sample {
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        elevate: true,
        ..Sample::default()
    }
    .yaml();

    let report = scan(&FakeHost::new(&home), &elevated);

    assert_eq!(items(&report).len(), 1);
    assert_eq!(report.not_cleaned, []);

    Ok(())
}

#[cfg(unix)]
#[test]
fn hard_linked_file_is_counted_once() -> TestResult {
    let home = home("hard-link")?;
    let directory = home.join("tree");
    write(&directory.join("one"), &"x".repeat(64 * 1024))?;
    let single = detect::measure(&directory)?.bytes;

    fs::hard_link(directory.join("one"), directory.join("two"))?;

    assert_eq!(detect::measure(&directory)?.bytes, single);

    Ok(())
}

#[test]
fn built_in_pack_scans_on_an_empty_home() -> TestResult {
    let home = home("built-in")?;
    let host = FakeHost::new(&home)
        .with_program("uv")
        .with_program("npm")
        .with_program("docker")
        .with_tool(&LIST, Ok(""));

    let catalog = definitions::load(definitions::built_in_sources(), &CommandPolicy::built_in());

    let report = detect::scan(&catalog, &host, &Validator::for_host(&host));

    let ids: Vec<&str> = report
        .entities
        .iter()
        .map(|entity| entity.id.as_str())
        .collect();

    assert_eq!(ids, ["docker", "npm", "projects", "uv"]);
    assert_eq!(report.not_cleaned, []);

    Ok(())
}

/// The sizes of a `docker system prune` target sized by `estimate`.
fn estimated_sizes(host: &FakeHost, estimate: &str) -> Vec<Option<u64>> {
    let report = scan(
        host,
        &Sample {
            select: "none",
            clean: PRUNE,
            risk: "unsafe",
            extra: &format!("    estimate:\n{estimate}"),
            ..Sample::default()
        }
        .yaml(),
    );

    report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .flat_map(|target| &target.items)
        .map(|item| item.size_bytes)
        .collect()
}

#[cfg(unix)]
#[test]
fn usage_estimate_counts_the_readable_files_less_what_is_kept() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let home = home("estimate-usage")?;
    let journal = home.join(".cache/journal");
    write(&journal.join("system/one.journal"), &"x".repeat(64 * 1024))?;

    let file = detect::measure(&journal.join("system/one.journal"))?.bytes;

    let locked = journal.join("partial");
    fs::create_dir(&locked)?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;

    let sizes = estimated_sizes(
        &FakeHost::new(&home).with_program("docker"),
        "      usage:\n        path: \"{cache}/journal\"\n        keep_bytes: 4096\n",
    );

    let missing = estimated_sizes(
        &FakeHost::new(&home).with_program("docker"),
        "      usage:\n        path: \"{cache}/gone\"\n",
    );

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
    assert_eq!(sizes, [Some(file - 4096)]);
    assert_eq!(missing, [Some(0)]);

    Ok(())
}

#[cfg(unix)]
const DEAD_PATHS: [&str; 3] = ["nix-store", "--gc", "--print-dead"];

#[cfg(unix)]
#[test]
fn listed_paths_estimate_counts_every_absolute_path_once() -> TestResult {
    let home = home("estimate-listed")?;
    let store = home.join("store");

    write(&store.join("aaa-one/lib/blob"), &"x".repeat(64 * 1024))?;
    write(&store.join("bbb-two"), &"y".repeat(16 * 1024))?;
    fs::hard_link(store.join("bbb-two"), store.join("ccc-link"))?;

    let expected = detect::measure(&store.join("aaa-one/lib/blob"))?.bytes
        + detect::measure(&store.join("bbb-two"))?.bytes;

    let listing = format!(
        "{}\n{}\n{}\nCargo.toml\n{}\n",
        store.join("aaa-one").display(),
        store.join("bbb-two").display(),
        store.join("ccc-link").display(),
        store.join("ddd-gone").display(),
    );

    let host = FakeHost::new(&home)
        .with_program("docker")
        .with_tool(&DEAD_PATHS, Ok(&listing));

    let sizes = estimated_sizes(
        &host,
        &format!("      listed_paths: {}\n", yaml_list(&DEAD_PATHS)),
    );

    assert_eq!(sizes, [Some(expected)]);

    Ok(())
}

const DOCKER_USAGE: [&str; 5] = ["docker", "system", "df", "--format", "json"];

/// A `tool_sizes` estimate over `DOCKER_USAGE`, with `matching` lines between.
fn docker_sizes(matching: &str) -> String {
    format!(
        "      tool_sizes:\n        tool: {}\n{matching}        size: Reclaimable\n",
        yaml_list(&DOCKER_USAGE)
    )
}

const IMAGE_TYPES: &str = "        matching:\n          Type: [Images, Containers, Build Cache]\n";

#[test]
fn a_failed_estimate_leaves_the_size_unknown_and_the_item_offered() -> TestResult {
    let home = home("estimate-failed")?;
    let outputs = [
        Ok(r#"{"Reclaimable":"1.5 parsecs","Type":"Images"}"#),
        Ok("Cannot connect to the Docker daemon\n"),
        Err(ToolError::Status(String::from("exit status: 1"))),
    ];

    for output in outputs {
        let host = FakeHost::new(&home).with_tool(&DOCKER_USAGE, output.clone());

        assert_eq!(
            estimated_sizes(&host, &docker_sizes(IMAGE_TYPES)),
            [None],
            "{output:?}"
        );
    }

    Ok(())
}

#[test]
fn tool_sizes_estimate_needs_every_matching_field() -> TestResult {
    let home = home("estimate-tool-sizes-fields")?;
    let output = r#"{"Reclaimable":"1kB","Type":"Images"}
{"Reclaimable":"2MB (5%)","Type":"Containers"}
{"Reclaimable":"20kB"}
"#;

    let host = FakeHost::new(&home).with_tool(&DOCKER_USAGE, Ok(output));

    assert_eq!(
        estimated_sizes(&host, &docker_sizes(IMAGE_TYPES)),
        [Some(2_001_000)]
    );

    assert_eq!(estimated_sizes(&host, &docker_sizes("")), [Some(2_021_000)]);

    Ok(())
}

#[cfg(unix)]
#[test]
fn a_folder_a_stopped_run_left_locked_does_not_break_the_next_run() -> TestResult {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let outside = home("left-locked-outside")?;
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o700))?;

    let locked = home("left-locked")?.join(".cache/locked");
    write(&locked.join("blob"), "x")?;
    symlink(&outside, locked.join("outside"))?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;

    let home = home("left-locked")?;

    assert!(!home.join(".cache").exists());
    assert_eq!(fs::metadata(&outside)?.permissions().mode() & 0o777, 0o700);

    Ok(())
}
