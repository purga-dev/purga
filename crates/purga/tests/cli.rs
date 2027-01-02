//! The command line against a fake host and fixture layers: what each
//! subcommand prints, the exit code it returns, and what it leaves on disk.

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{FakeHost, Sample, TestResult, home, strings, write};
use purga::cli::{self, Console, FAILURE, Run, SUCCESS, USAGE};
use purga_core::host::{Process, ToolError};
use purga_core::model::{Action, Selection};

fn tool() -> String {
    Sample {
        elevate: true,
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    }
    .yaml()
}

struct Ran {
    code: u8,
    stdout: String,
    stderr: String,
}

/// The user definitions directory `purga` reads under a fake Linux home.
fn definitions(home: &Path) -> PathBuf {
    home.join(".config/purga/definitions")
}

fn with_definition(home: &Path, yaml: &str) -> TestResult {
    write(&definitions(home).join("sample.yaml"), yaml)
}

fn run(host: &FakeHost, arguments: &[&str]) -> Result<Ran, Box<dyn std::error::Error>> {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut console = Console {
        stdout: &mut stdout,
        stderr: &mut stderr,
    };

    let mut argv = vec![OsString::from("purga")];
    argv.extend(arguments.iter().map(OsString::from));
    let Run::Exit(code) = cli::run(argv, host, &mut console) else {
        return Err("the tree was asked for".into());
    };

    Ok(Ran {
        code,
        stdout: String::from_utf8(stdout)?,
        stderr: String::from_utf8(stderr)?,
    })
}

struct Fixture {
    home: PathBuf,
    item: PathBuf,
}

/// A sample cache of ten bytes and the definition that offers it.
fn sample_cache(test: &str) -> Result<Fixture, Box<dyn std::error::Error>> {
    let home = home(test)?;
    let item = home.join(".cache").join("sample");
    write(&item.join("blob"), "0123456789")?;

    with_definition(&home, &Sample::default().yaml())?;

    Ok(Fixture { home, item })
}

fn selection_file(home: &Path, items: &str) -> Result<String, Box<dyn std::error::Error>> {
    let file = home.join("../selection.json");
    fs::write(&file, format!(r#"{{"schema": 1, "items": [{items}]}}"#))?;

    Ok(file.display().to_string())
}

fn delete_item(item: &Path) -> String {
    serde_json::json!({
        "entity_id": "sample",
        "target_id": "cache",
        "action": {"verb": "delete", "path": item},
    })
    .to_string()
}

const TOOL_ITEM: &str = r#"{"entity_id": "sample", "target_id": "cache", "action": {"verb": "run_tool", "argv": ["apt-get", "clean"]}}"#;

const SUDO_TOOL: [&str; 5] = ["sudo", "--non-interactive", "--", "apt-get", "clean"];

#[test]
fn scan_prints_each_target_with_its_size() -> TestResult {
    let Fixture { home, .. } = sample_cache("scan-text")?;

    let ran = run(&FakeHost::new(&home), &["scan"])?;

    let line = ran
        .stdout
        .lines()
        .find(|line| line.starts_with("sample/cache  safe  "))
        .ok_or("no sample line")?;

    assert_eq!(ran.code, SUCCESS);
    assert!(line.ends_with("B  1 item  Sample cache"), "{line}");
    assert!(!line.contains("unknown"), "{line}");

    Ok(())
}

#[test]
fn scan_json_is_the_scan_report() -> TestResult {
    let Fixture { home, item } = sample_cache("scan-json")?;

    let ran = run(&FakeHost::new(&home), &["scan", "--json"])?;
    let report: serde_json::Value = serde_json::from_str(&ran.stdout)?;

    let sample = report
        .get("entities")
        .and_then(serde_json::Value::as_array)
        .and_then(|entities| entities.iter().find(|entity| entity["id"] == "sample"))
        .ok_or("no sample entity")?;

    assert_eq!(ran.code, SUCCESS);
    assert_eq!(
        sample.pointer("/targets/0/items/0/action/path"),
        Some(&serde_json::Value::from(item.display().to_string()))
    );

    Ok(())
}

#[test]
fn a_bad_definition_stops_the_run_before_scanning_or_cleaning() -> TestResult {
    let Fixture { home, item } = sample_cache("bad-definition")?;
    let selection = selection_file(&home, &delete_item(&item))?;
    write(&definitions(&home).join("broken.yaml"), "schema: 1\nid: [")?;
    write(&definitions(&home).join("other.yaml"), "schema: 1\n")?;

    let host = FakeHost::new(&home);
    let lint = run(&host, &["lint"])?;
    assert_eq!(lint.code, FAILURE);
    assert!(lint.stdout.contains("broken.yaml: cannot parse"));
    assert!(lint.stdout.contains("other.yaml: cannot parse"));

    for args in [
        &["clean", "--yes", "sample"][..],
        &["apply", &selection],
        &["scan"],
        &["scan", "--json"],
    ] {
        let ran = run(&host, args)?;
        assert!(item.exists(), "{args:?} deleted the cache");
        assert_eq!(ran.code, FAILURE, "{args:?}");
        assert!(ran.stdout.is_empty(), "{}", ran.stdout);
        for problem in lint
            .stdout
            .lines()
            .filter(|line| line.contains(".yaml: cannot parse"))
        {
            assert!(ran.stderr.contains(problem), "{}", ran.stderr);
        }
    }

    Ok(())
}

#[test]
fn apply_deletes_the_selected_item() -> TestResult {
    let Fixture { home, item } = sample_cache("apply")?;
    let selection = selection_file(&home, &delete_item(&item))?;

    let ran = run(&FakeHost::new(&home), &["apply", &selection])?;

    assert_eq!(ran.code, SUCCESS, "{}", ran.stderr);
    assert!(ran.stdout.starts_with("cleaned  sample/cache  delete "));
    assert!(!item.exists());

    Ok(())
}

#[test]
fn apply_dry_run_changes_nothing() -> TestResult {
    let Fixture { home, item } = sample_cache("apply-dry-run")?;
    let selection = selection_file(&home, &delete_item(&item))?;

    let ran = run(&FakeHost::new(&home), &["apply", &selection, "--dry-run"])?;

    assert_eq!(ran.code, SUCCESS);
    assert_eq!(
        ran.stdout,
        format!("would  sample/cache  delete {}\n", item.display())
    );

    assert!(item.exists());
    assert!(!home.join(".local/state/purga").exists());

    Ok(())
}

#[test]
fn apply_exits_with_failure_when_an_item_is_refused() -> TestResult {
    let Fixture { home, .. } = sample_cache("apply-refused")?;
    let forged = home.join(".cache/other");
    write(&forged.join("blob"), "keep")?;
    let selection = selection_file(&home, &delete_item(&forged))?;

    let ran = run(&FakeHost::new(&home), &["apply", &selection])?;

    assert_eq!(ran.code, FAILURE);
    assert!(ran.stdout.contains("the scan no longer offers this item"));
    assert!(forged.exists());

    Ok(())
}

#[test]
fn apply_refuses_a_selection_that_is_not_json() -> TestResult {
    let Fixture { home, .. } = sample_cache("apply-bad-selection")?;
    let file = home.join("../selection.json");
    fs::write(&file, "not json")?;

    let ran = run(
        &FakeHost::new(&home),
        &["apply", &file.display().to_string()],
    )?;

    assert_eq!(ran.code, FAILURE);
    assert!(ran.stderr.starts_with("purga: cannot read the selection"));

    Ok(())
}

#[test]
fn apply_asks_for_sudo_once_before_an_elevated_tool() -> TestResult {
    let home = home("apply-sudo")?;
    with_definition(&home, &tool())?;
    let selection = selection_file(&home, TOOL_ITEM)?;
    let host = FakeHost::new(&home).with_tool(&SUDO_TOOL, Ok(""));

    let ran = run(&host, &["apply", &selection])?;

    assert_eq!(ran.code, SUCCESS, "{}", ran.stdout);
    assert_eq!(host.sudo_prompts.get(), 1);
    assert_eq!(host.runs.borrow().len(), 1);

    Ok(())
}

#[test]
fn apply_runs_nothing_when_sudo_is_refused() -> TestResult {
    let home = home("apply-sudo-refused")?;
    with_definition(&home, &tool())?;
    let selection = selection_file(&home, TOOL_ITEM)?;

    let mut host = FakeHost::new(&home).with_tool(&SUDO_TOOL, Ok(""));

    host.sudo = Err(ToolError::Status(String::from("exit status: 1")));

    let ran = run(&host, &["apply", &selection])?;

    assert_eq!(ran.code, FAILURE);
    assert!(
        ran.stderr
            .contains("asking for the administrator password failed")
    );

    assert_eq!(*host.runs.borrow(), Vec::<Vec<String>>::new());
    assert!(!home.join(".local/state/purga/operations.log").exists());

    Ok(())
}

#[test]
fn apply_asks_for_no_sudo_without_an_elevated_item() -> TestResult {
    let Fixture { home, item } = sample_cache("apply-no-sudo")?;
    let selection = selection_file(&home, &delete_item(&item))?;
    let host = FakeHost::new(&home);

    run(&host, &["apply", &selection])?;

    assert_eq!(host.sudo_prompts.get(), 0);

    Ok(())
}

#[test]
fn apply_dry_run_asks_for_no_sudo() -> TestResult {
    let home = home("apply-sudo-dry-run")?;
    with_definition(&home, &tool())?;
    let selection = selection_file(&home, TOOL_ITEM)?;
    let host = FakeHost::new(&home);

    let ran = run(&host, &["apply", &selection, "--dry-run"])?;

    assert_eq!(ran.code, SUCCESS);
    assert_eq!(host.sudo_prompts.get(), 0);

    Ok(())
}

#[test]
fn clean_without_yes_prints_the_plan_and_changes_nothing() -> TestResult {
    let Fixture { home, item } = sample_cache("clean-no-yes")?;

    let ran = run(&FakeHost::new(&home), &["clean", "sample"])?;

    assert_eq!(ran.code, USAGE);
    assert_eq!(
        ran.stdout,
        format!("would  sample/cache  delete {}\n", item.display())
    );

    assert!(ran.stderr.contains("pass `--yes` to clean"));
    assert!(item.exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn clean_without_yes_fails_when_it_would_refuse_everything() -> TestResult {
    let home = home("clean-refuses-everything")?;
    write(&home.join(".ssh/sample/id_ed25519"), "key")?;
    std::os::unix::fs::symlink(home.join(".ssh"), home.join(".cache"))?;
    with_definition(&home, &Sample::default().yaml())?;

    let ran = run(&FakeHost::new(&home), &["clean", "sample"])?;

    assert_eq!(ran.code, FAILURE);
    assert!(
        ran.stdout.starts_with("refused  sample/cache  "),
        "{}",
        ran.stdout
    );

    assert_eq!(ran.stderr, "");

    Ok(())
}

#[cfg(unix)]
#[test]
fn clean_without_yes_asks_for_yes_when_it_would_refuse_only_some() -> TestResult {
    let home = home("clean-refuses-some")?;
    write(&home.join(".ssh/sample/id_ed25519"), "key")?;
    write(&home.join(".local/share/other/blob"), "0123456789")?;
    std::os::unix::fs::symlink(home.join(".ssh"), home.join(".cache"))?;

    let sample = Sample {
        tags: "[both]",
        ..Sample::default()
    };

    let other = Sample {
        id: "other",
        select: r#"{ path: "{data}/other" }"#,
        ..sample
    };

    with_definition(&home, &sample.yaml())?;
    write(&definitions(&home).join("other.yaml"), &other.yaml())?;

    let ran = run(&FakeHost::new(&home), &["clean", "both"])?;

    assert_eq!(ran.code, USAGE);
    assert!(
        ran.stdout.contains("would  other/cache  "),
        "{}",
        ran.stdout
    );

    assert!(
        ran.stdout.contains("refused  sample/cache  "),
        "{}",
        ran.stdout
    );

    assert_eq!(
        ran.stderr,
        "purga: nothing changed; pass `--yes` to clean\n"
    );

    Ok(())
}

#[test]
fn clean_yes_cleans_an_entity_named_by_tag() -> TestResult {
    let home = home("clean-tag")?;
    let item = home.join(".cache/sample");
    write(&item.join("blob"), "0123456789")?;

    let yaml = Sample {
        tags: "[cache-tag]",
        ..Sample::default()
    }
    .yaml();

    with_definition(&home, &yaml)?;
    let host = FakeHost::new(&home);

    let ran = run(&host, &["clean", "--yes", "cache-tag"])?;

    assert_eq!(ran.code, SUCCESS, "{}", ran.stderr);
    assert!(!item.exists());
    assert_eq!(host.sudo_prompts.get(), 0);

    Ok(())
}

#[test]
fn clean_yes_asks_for_sudo_once_before_an_elevated_tool() -> TestResult {
    let home = home("clean-sudo")?;
    with_definition(&home, &tool())?;
    let host = FakeHost::new(&home).with_tool(&SUDO_TOOL, Ok(""));

    let ran = run(&host, &["clean", "--yes", "sample"])?;

    assert_eq!(ran.code, SUCCESS, "{}", ran.stderr);
    assert_eq!(host.sudo_prompts.get(), 1);
    assert_eq!(*host.runs.borrow(), [strings(&SUDO_TOOL)]);

    Ok(())
}

/// The named entity holds an unsafe target whose tool is missing and an
/// unsafe target with one refused item; another entity is held back too.
#[test]
fn clean_yes_names_each_held_back_target_of_the_named_entity_once() -> TestResult {
    let home = home("clean-no-tool")?;
    let missing = Sample {
        risk: "unsafe",
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    };

    let volumes = Sample {
        target_id: "volumes",
        risk: "unsafe",
        select: "{ tool_list: [docker, volume, ls, --filter, dangling=true, --quiet] }",
        clean: r#"{ run_tool: [docker, volume, rm, "{item}"] }"#,
        ..Sample::default()
    };

    with_definition(&home, &format!("{}{}", missing.yaml(), volumes.target()))?;

    let other = Sample {
        id: "other",
        clean: "{ run_tool: [uv, cache, clean] }",
        ..missing
    };

    write(&definitions(&home).join("other.yaml"), &other.yaml())?;
    let host = FakeHost::new(&home).with_tool(
        &[
            "docker",
            "volume",
            "ls",
            "--filter",
            "dangling=true",
            "--quiet",
        ],
        Ok("good\nbad;rm -rf ~\n"),
    );

    let ran = run(&host, &["clean", "--yes", "sample"])?;

    assert_eq!(
        ran.stderr
            .lines()
            .filter(|line| line.starts_with("skipped"))
            .collect::<Vec<_>>(),
        [
            "skipped sample/cache: `apt-get` is not installed",
            "skipped sample/volumes: unsafe, check it in `purga`, or use a selection file for `purga apply`"
        ],
        "{}{}",
        ran.stdout,
        ran.stderr
    );

    assert_eq!(ran.code, SUCCESS);

    Ok(())
}

#[test]
fn clean_yes_cleans_the_rest_and_fails_when_a_tool_is_missing() -> TestResult {
    let Fixture { home, item } = sample_cache("clean-rest-no-tool")?;
    let missing = Sample {
        target_id: "tool",
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    };

    with_definition(
        &home,
        &format!("{}{}", Sample::default().yaml(), missing.target()),
    )?;

    let ran = run(&FakeHost::new(&home), &["clean", "--yes", "sample"])?;

    assert!(!item.exists(), "{}{}", ran.stdout, ran.stderr);
    assert_eq!(
        ran.stderr,
        "skipped sample/tool: `apt-get` is not installed\n"
    );

    assert_eq!(ran.code, FAILURE);

    Ok(())
}

#[test]
fn clean_yes_succeeds_when_the_missing_tool_cleans_an_unsafe_target() -> TestResult {
    let Fixture { home, item } = sample_cache("clean-unsafe-no-tool")?;
    let missing = Sample {
        target_id: "tool",
        risk: "unsafe",
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    };

    with_definition(
        &home,
        &format!("{}{}", Sample::default().yaml(), missing.target()),
    )?;

    let ran = run(&FakeHost::new(&home), &["clean", "--yes", "sample"])?;

    assert!(!item.exists(), "{}{}", ran.stdout, ran.stderr);
    assert_eq!(
        ran.stderr,
        "skipped sample/tool: `apt-get` is not installed\n"
    );

    assert_eq!(ran.code, SUCCESS);

    Ok(())
}

#[test]
fn clean_yes_fails_when_its_only_target_waits_on_a_missing_tool() -> TestResult {
    let Fixture { home, item } = sample_cache("clean-only-no-tool")?;
    let missing = Sample {
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    };

    with_definition(&home, &missing.yaml())?;

    let ran = run(&FakeHost::new(&home), &["clean", "--yes", "sample"])?;

    assert!(item.exists());
    assert_eq!(ran.stdout, "nothing to clean\n");
    assert_eq!(ran.stderr, "skipped sample/cache: `uv` is not installed\n");

    assert_eq!(ran.code, FAILURE);

    Ok(())
}

/// A running owner holds a target back only until a later run, so it is no
/// failure, unlike a missing tool.
#[test]
fn clean_yes_succeeds_when_a_running_owner_holds_the_target_back() -> TestResult {
    let home = home("clean-owner-running")?;
    write(&home.join(".cache/sample/blob"), "x")?;

    let owned = Sample {
        extra: "    owners:\n      - process: sample\n",
        ..Sample::default()
    };

    with_definition(&home, &owned.yaml())?;

    let mut host = FakeHost::new(&home);
    host.processes = Some(vec![Process {
        name: String::from("sample"),
        command_line: String::from("sample serve"),
    }]);

    let ran = run(&host, &["clean", "--yes", "sample"])?;

    assert_eq!(ran.stderr, "skipped sample/cache: `sample` is running\n");
    assert_eq!(ran.code, SUCCESS);

    Ok(())
}

#[test]
fn clean_refuses_a_name_no_definition_has() -> TestResult {
    let Fixture { home, item } = sample_cache("clean-unknown")?;

    let ran = run(
        &FakeHost::new(&home),
        &["clean", "--yes", "sample", "samlpe"],
    )?;

    assert_eq!(ran.code, USAGE);
    assert_eq!(
        ran.stderr,
        "purga: no definition has the id or tag `samlpe`\n"
    );

    assert!(item.exists());

    Ok(())
}

#[test]
fn clean_skips_unsafe_and_protected_targets() -> TestResult {
    for risk in ["unsafe", "protected"] {
        let home = home(&format!("clean-{risk}"))?;
        let item = home.join(".cache/sample");
        write(&item.join("blob"), "0123456789")?;

        let yaml = Sample {
            risk,
            ..Sample::default()
        }
        .yaml();

        with_definition(&home, &yaml)?;

        let ran = run(&FakeHost::new(&home), &["clean", "--yes", "sample"])?;

        assert_eq!(ran.code, SUCCESS);
        assert!(ran.stderr.contains(&format!(
            "skipped sample/cache: {risk}, check it in `purga`"
        )));

        assert_eq!(ran.stdout, "nothing to clean\n");
        assert!(item.exists());
    }

    Ok(())
}

#[test]
fn the_documented_selection_example_applies() -> TestResult {
    let page = include_str!("../../../docs/cli/commands.md");
    let example = page
        .split("```json\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .ok_or("`docs/cli/commands.md` shows no JSON block")?;

    let mut selection: Selection = serde_json::from_str(example)?;
    let home = home("documented-example")?;
    write(&home.join(".local/share/Trash/files/old"), "old")?;
    for item in &mut selection.items {
        if let Action::Delete { path } = &mut item.action {
            *path = home.join(path.strip_prefix("/home/me")?);
        }
    }

    let file = home.join("../selection.json");
    fs::write(&file, serde_json::to_string(&selection)?)?;

    let ran = run(
        &FakeHost::new(&home),
        &["apply", &file.display().to_string(), "--dry-run"],
    )?;

    assert!(!selection.items.is_empty());
    assert_eq!(
        (ran.code, ran.stderr),
        (SUCCESS, String::new()),
        "{}",
        ran.stdout
    );

    Ok(())
}

#[test]
fn lint_passes_the_built_in_seeds() -> TestResult {
    let seeds: Vec<String> =
        fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../purga-core/definitions"))?
            .map(|entry| entry.map(|entry| entry.path().display().to_string()))
            .collect::<Result<_, _>>()?;

    let mut arguments = vec!["lint"];
    arguments.extend(seeds.iter().map(String::as_str));

    let ran = run(&FakeHost::new(&home("lint-seeds")?), &arguments)?;

    assert_eq!(ran.code, SUCCESS, "{}", ran.stdout);
    assert_eq!(
        ran.stdout,
        format!("{} definitions, 0 problems\n", seeds.len())
    );

    Ok(())
}

#[test]
fn lint_reports_each_problem_and_fails() -> TestResult {
    let home = home("lint-problems")?;
    let file = home.join("../bad.yaml");
    let bad = Sample {
        id: "Not_Kebab",
        ..Sample::default()
    };

    write(&file, &bad.yaml())?;

    let ran = run(
        &FakeHost::new(&home),
        &["lint", &file.display().to_string()],
    )?;

    assert_eq!(ran.code, FAILURE);
    assert!(ran.stdout.contains("bad.yaml"), "{}", ran.stdout);
    assert!(ran.stdout.ends_with("0 definitions, 1 problem\n"));

    Ok(())
}

#[test]
fn lint_counts_one_definition_in_the_singular() -> TestResult {
    let home = home("lint-one")?;
    let file = home.join("../one.yaml");
    write(&file, &Sample::default().yaml())?;

    let ran = run(
        &FakeHost::new(&home),
        &["lint", &file.display().to_string()],
    )?;

    assert_eq!(ran.code, SUCCESS, "{}", ran.stdout);
    assert_eq!(ran.stdout, "1 definition, 0 problems\n");

    Ok(())
}

#[test]
fn lint_without_files_checks_every_layer() -> TestResult {
    let home = home("lint-layers")?;
    write(&definitions(&home).join("broken.yaml"), "schema: 1\nid: [")?;

    let ran = run(&FakeHost::new(&home), &["lint"])?;

    assert_eq!(ran.code, FAILURE);
    assert!(ran.stdout.contains("user "), "{}", ran.stdout);
    assert!(ran.stdout.contains("broken.yaml: cannot parse"));

    Ok(())
}

#[test]
fn the_binary_needs_no_home_for_help_or_a_named_file() -> TestResult {
    let definition = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../purga-core/definitions/npm.yaml"
    );

    for (arguments, expected) in [
        (vec!["--help"], "Docs: https://purga-dev.github.io/purga/"),
        (vec!["lint", definition], "1 definition"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_purga"))
            .args(&arguments)
            .env_clear()
            .env("HOME", "/")
            .env("USERPROFILE", "/")
            .output()?;

        assert!(output.status.success(), "{arguments:?}");
        assert!(String::from_utf8(output.stdout)?.contains(expected));
    }

    Ok(())
}

#[test]
fn no_command_asks_for_the_tree() -> TestResult {
    let home = home("no-command")?;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();

    let ran = cli::run(
        vec![OsString::from("purga")],
        &FakeHost::new(&home),
        &mut Console {
            stdout: &mut stdout,
            stderr: &mut stderr,
        },
    );

    assert_eq!(ran, Run::Tree);
    assert!(stdout.is_empty() && stderr.is_empty());

    Ok(())
}

#[test]
fn the_binary_needs_a_terminal_for_the_tree() -> TestResult {
    let home = home("binary-no-terminal")?;

    let output = Command::new(env!("CARGO_BIN_EXE_purga"))
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .output()?;

    assert_eq!(output.status.code(), Some(i32::from(USAGE)));
    assert!(String::from_utf8(output.stderr)?.contains("the tree needs a terminal"));

    Ok(())
}

#[test]
fn the_binary_finds_nothing_in_an_empty_home() -> TestResult {
    let home = home("binary-empty-home")?;

    let output = Command::new(env!("CARGO_BIN_EXE_purga"))
        .args(["clean", "npm"])
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .output()?;

    assert_eq!(output.status.code(), Some(i32::from(SUCCESS)));
    assert_eq!(String::from_utf8(output.stdout)?, "nothing to clean\n");

    Ok(())
}

/// The real host tells an empty `PATH` from an unset one, so an empty one
/// still holds back a target whose tool is missing.
#[test]
fn the_binary_holds_back_a_missing_tool_when_path_is_empty() -> TestResult {
    let Fixture { home, item } = sample_cache("binary-empty-path")?;
    let missing = Sample {
        os: "[linux, macos, windows]",
        select: r#"{ path: "{home}/.cache/sample" }"#,
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    };

    with_definition(&home, &missing.yaml())?;

    let output = Command::new(env!("CARGO_BIN_EXE_purga"))
        .args(["clean", "sample"])
        .current_dir(&home)
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("PURGA_CONFIG_DIR", home.join(".config/purga"))
        .env("PURGA_STATE_DIR", home.join(".local/state/purga"))
        .env("PATH", "")
        .output()?;

    assert!(item.exists());
    assert_eq!(
        String::from_utf8(output.stderr)?,
        "skipped sample/cache: `uv` is not installed\n"
    );

    assert_eq!(output.status.code(), Some(i32::from(FAILURE)));

    Ok(())
}

#[cfg(windows)]
#[test]
fn the_binary_finds_a_tool_beside_itself_on_windows() -> TestResult {
    let Fixture { home, item } = sample_cache("binary-tool-beside")?;
    let beside = Sample {
        os: "[linux, macos, windows]",
        select: r#"{ path: "{home}/.cache/sample" }"#,
        clean: "{ run_tool: [uv, cache, clean] }",
        ..Sample::default()
    };

    with_definition(&home, &beside.yaml())?;

    let folder = home.join("app");
    let empty = home.join("empty");
    let path = std::env::join_paths([Path::new(""), &empty])?;

    fs::create_dir_all(&folder)?;
    fs::create_dir_all(&empty)?;

    fs::copy(env!("CARGO_BIN_EXE_purga"), folder.join("purga.exe"))?;

    let run = |tool: &Path| -> Result<std::process::Output, std::io::Error> {
        fs::write(tool, "")?;

        let output = Command::new(folder.join("purga.exe"))
            .args(["clean", "sample"])
            .current_dir(&home)
            .env_clear()
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .envs(std::env::var_os("SystemRoot").map(|root| ("SystemRoot", root)))
            .env("PURGA_CONFIG_DIR", home.join(".config/purga"))
            .env("PURGA_STATE_DIR", home.join(".local/state/purga"))
            .env("PATH", &path)
            .output();

        fs::remove_file(tool)?;

        output
    };

    let found = run(&folder.join("uv.exe"))?;
    assert_eq!(
        String::from_utf8(found.stdout)?,
        "would  sample/cache  run_tool uv cache clean\n"
    );

    assert_eq!(
        String::from_utf8(found.stderr)?,
        "purga: nothing changed; pass `--yes` to clean\n"
    );

    let missing = run(&home.join("uv.exe"))?;
    assert!(item.exists());
    assert_eq!(
        String::from_utf8(missing.stderr)?,
        "skipped sample/cache: `uv` is not installed\n"
    );

    assert_eq!(missing.status.code(), Some(i32::from(FAILURE)));

    Ok(())
}

#[test]
fn the_binary_refuses_a_root_a_relative_or_a_file_home() -> TestResult {
    let working = home("binary-bad-home")?;
    let regular_file = working.join("a-file");
    fs::write(&regular_file, "")?;

    for home in ["/", ".", &regular_file.display().to_string()] {
        let output = Command::new(env!("CARGO_BIN_EXE_purga"))
            .current_dir(&working)
            .arg("lint")
            .env_clear()
            .env("HOME", home)
            .env("USERPROFILE", home)
            .output()?;

        let stderr = String::from_utf8(output.stderr)?;
        assert_eq!(
            output.status.code(),
            Some(i32::from(FAILURE)),
            "{home}: {stderr}"
        );

        assert!(stderr.contains(&format!("`{home}`")), "{stderr}");
        assert_eq!(String::from_utf8(output.stdout)?, "");
    }

    Ok(())
}

#[test]
fn the_binary_refuses_a_root_home_before_it_opens_the_tree() -> TestResult {
    let output = Command::new(env!("CARGO_BIN_EXE_purga"))
        .env_clear()
        .env("HOME", "/")
        .env("USERPROFILE", "/")
        .output()?;

    assert_eq!(output.status.code(), Some(i32::from(FAILURE)));
    assert!(String::from_utf8(output.stderr)?.contains("below the filesystem root"));

    Ok(())
}

#[cfg(unix)]
#[test]
fn the_binary_refuses_a_home_that_links_to_the_root() -> TestResult {
    let link = home("binary-home-links-to-root")?.join("root");
    std::os::unix::fs::symlink("/", &link)?;

    let output = Command::new(env!("CARGO_BIN_EXE_purga"))
        .args(["scan"])
        .env_clear()
        .env("HOME", &link)
        .output()?;

    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(i32::from(FAILURE)), "{stderr}");
    assert!(
        stderr.contains(&format!("`{}`", link.display())),
        "{stderr}"
    );

    assert_eq!(String::from_utf8(output.stdout)?, "");

    Ok(())
}

/// `systemd-analyze` refuses a unit whose `ExecStart` program is missing, so
/// the home holds the built binary where `cargo install` puts it. An unknown
/// key only prints a warning and exits 0, so no line may name our units.
/// Lines about the machine's own units are left alone: the CI runner warns
/// about several of them.
#[cfg(target_os = "linux")]
#[test]
fn the_systemd_units_pass_systemd_analyze() -> TestResult {
    let home = home("systemd-units")?;
    let installed = home.join(".cargo/bin/purga");
    fs::create_dir_all(home.join(".cargo/bin"))?;
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_purga"), &installed)?;

    let units = schedule("linux");
    let output = Command::new("systemd-analyze")
        .arg("verify")
        .arg(units.join("purga-clean.service"))
        .arg(units.join("purga-clean.timer"))
        .env("HOME", &home)
        .output()?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let about_ours: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("purga-clean"))
        .collect();

    assert!(output.status.success() && about_ours.is_empty(), "{stderr}");

    Ok(())
}

fn schedule(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/schedule")
        .join(file)
}

#[cfg(target_os = "macos")]
#[test]
fn the_launchd_agent_passes_plutil() -> TestResult {
    let output = Command::new("plutil")
        .arg("-lint")
        .arg(schedule("macos/purga-clean.plist"))
        .output()?;

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );

    Ok(())
}

/// Registering is the only check Task Scheduler offers, so the task is made
/// and deleted at once, and only in CI, which a developer's machine is not.
#[cfg(windows)]
#[test]
fn task_scheduler_takes_the_windows_task() -> TestResult {
    if std::env::var_os("CI").is_none() {
        eprintln!("skipped: registers a scheduled task only in CI");
        return Ok(());
    }

    let name = format!("purga-clean-test-{}", std::process::id());
    let created = Command::new("schtasks")
        .arg("/Create")
        .arg("/XML")
        .arg(schedule("windows/purga-clean.xml"))
        .args(["/TN", &name])
        .output()?;

    let deleted = Command::new("schtasks")
        .args(["/Delete", "/TN", &name, "/F"])
        .output()?;

    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );

    assert!(
        deleted.status.success(),
        "{}",
        String::from_utf8_lossy(&deleted.stderr)
    );

    Ok(())
}
