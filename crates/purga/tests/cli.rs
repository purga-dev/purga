//! The command line against a fake host and fixture layers: what each
//! subcommand prints, the exit code it returns, and what it leaves on disk.

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{FakeHost, Sample, TestResult, home, strings, write};
use purga::cli::{self, Console, FAILURE, SUCCESS, USAGE};
use purga_core::host::ToolError;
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
    let code = cli::run(argv, host, &mut console);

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
fn scan_warns_about_a_bad_definition_and_goes_on() -> TestResult {
    let Fixture { home, .. } = sample_cache("scan-warns")?;
    write(&definitions(&home).join("broken.yaml"), "schema: 1\nid: [")?;

    let ran = run(&FakeHost::new(&home), &["scan"])?;

    assert_eq!(ran.code, SUCCESS);
    assert!(
        ran.stderr.contains("broken.yaml: cannot parse"),
        "{}",
        ran.stderr
    );

    assert!(ran.stdout.contains("sample/cache"), "{}", ran.stdout);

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
    assert!(ran.stderr.contains("`sudo --validate` failed"));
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

#[test]
fn clean_trash_without_yes_plans_the_move() -> TestResult {
    let Fixture { home, item } = sample_cache("clean-trash-no-yes")?;

    let ran = run(&FakeHost::new(&home), &["clean", "--trash", "sample"])?;

    assert_eq!(ran.code, USAGE);
    assert_eq!(
        ran.stdout,
        format!("would  sample/cache  delete {}\n", item.display())
    );

    assert!(ran.stderr.contains("pass `--yes` to clean"));
    assert!(item.exists());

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

#[test]
fn apply_trash_refuses_an_elevated_tool_without_asking_for_sudo() -> TestResult {
    let home = home("apply-trash-sudo")?;
    with_definition(&home, &tool())?;
    let selection = selection_file(&home, TOOL_ITEM)?;
    let host = FakeHost::new(&home).with_tool(&SUDO_TOOL, Ok(""));

    let ran = run(&host, &["apply", &selection, "--trash"])?;

    assert_eq!(ran.code, SUCCESS);
    assert!(
        ran.stdout.starts_with(
            "refused  sample/cache  run_tool apt-get clean: the trash can't take an item a tool or `sudo` cleans"
        )
    );

    assert_eq!(host.sudo_prompts.get(), 0);
    assert_eq!(host.runs.borrow().len(), 0);

    Ok(())
}

#[test]
fn apply_dry_run_trash_shows_the_refusal() -> TestResult {
    let home = home("apply-trash-dry-run")?;
    with_definition(&home, &tool())?;
    let selection = selection_file(&home, TOOL_ITEM)?;

    let ran = run(
        &FakeHost::new(&home),
        &["apply", &selection, "--dry-run", "--trash"],
    )?;

    assert_eq!(ran.code, SUCCESS);
    assert!(
        ran.stdout
            .starts_with("refused  sample/cache  run_tool apt-get clean: ")
    );

    Ok(())
}

#[test]
fn clean_trash_refuses_an_elevated_tool_without_asking_for_sudo() -> TestResult {
    let home = home("clean-trash-sudo")?;
    with_definition(&home, &tool())?;
    let host = FakeHost::new(&home).with_tool(&SUDO_TOOL, Ok(""));

    let ran = run(&host, &["clean", "--yes", "--trash", "sample"])?;

    assert_eq!(ran.code, SUCCESS);
    assert_eq!(
        ran.stdout,
        "refused  sample/cache  run_tool apt-get clean: the trash can't take an item a tool or `sudo` cleans\n"
    );

    assert_eq!(host.sudo_prompts.get(), 0);
    assert_eq!(host.runs.borrow().len(), 0);

    Ok(())
}

#[test]
fn clean_trash_that_moves_nothing_succeeds_without_yes() -> TestResult {
    let home = home("clean-trash-plan")?;
    with_definition(&home, &tool())?;
    let host = FakeHost::new(&home);

    let ran = run(&host, &["clean", "--trash", "sample"])?;

    assert_eq!(ran.code, SUCCESS);
    assert!(
        ran.stdout
            .starts_with("refused  sample/cache  run_tool apt-get clean: ")
    );

    assert_eq!(ran.stderr, "");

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
        assert!(
            ran.stderr
                .contains(&format!("skipped sample/cache: {risk}"))
        );

        assert_eq!(ran.stdout, "nothing to clean\n");
        assert!(item.exists());
    }

    Ok(())
}

#[test]
fn the_readme_selection_example_applies() -> TestResult {
    let readme = include_str!("../../../README.md");
    let example = readme
        .split("```json\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .ok_or("the README shows no JSON block")?;

    let mut selection: Selection = serde_json::from_str(example)?;
    let home = home("readme-example")?;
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
        (vec!["--help"], "clean"),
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

/// A real run of the binary into the real system trash. Only the
/// freedesktop trash follows `XDG_DATA_HOME`, so on macOS and Windows the
/// item lands in the runner's own trash, and the guard takes it out again.
#[test]
fn the_binary_moves_an_item_to_the_trash() -> TestResult {
    let home = home("binary-trash")?;
    let name = format!("purga-trash-test-{}", std::process::id());
    let item = home.join(&name);
    write(&item.join("blob"), "0123456789")?;

    let select = format!("{{ path: \"{{home}}/{name}\" }}");
    let yaml = Sample {
        os: "[linux, macos, windows]",
        select: &select,
        ..Sample::default()
    }
    .yaml();

    write(&home.join("config/definitions/sample.yaml"), &yaml)?;

    let _guard = TakeOutOfTheTrash {
        home: &home,
        name: &name,
    };

    let output = Command::new(env!("CARGO_BIN_EXE_purga"))
        .args(["clean", "--yes", "--trash", "sample"])
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("PURGA_CONFIG_DIR", home.join("config"))
        .env("PURGA_STATE_DIR", home.join("state"))
        .output()?;

    let stdout = String::from_utf8(output.stdout)?;
    assert_eq!(output.status.code(), Some(i32::from(SUCCESS)), "{stdout}");
    assert!(
        stdout.starts_with("trashed  sample/cache  delete "),
        "{stdout}"
    );

    assert!(!item.exists());
    assert!(fs::read_to_string(home.join("state/operations.log"))?.contains("\ttrashed\t"));
    assert!(is_in_the_trash(&home, &name)?);

    Ok(())
}

/// Takes the test item out of the system trash when the test ends, a failed
/// assertion included.
struct TakeOutOfTheTrash<'test> {
    home: &'test Path,
    name: &'test str,
}

impl Drop for TakeOutOfTheTrash<'_> {
    fn drop(&mut self) {
        if let Err(error) = take_out_of_the_trash(self.home, self.name) {
            eprintln!("could not take `{}` out of the trash: {error}", self.name);
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn trash_files(home: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    Ok(home.join("data/Trash/files"))
}

/// `NSFileManager` trashes into the account's own `~/.Trash`, whatever
/// `HOME` the binary ran with.
#[cfg(target_os = "macos")]
fn trash_files(_home: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let account_home = std::env::home_dir().ok_or("no home directory")?;

    Ok(account_home.join(".Trash"))
}

#[cfg(unix)]
fn is_in_the_trash(home: &Path, name: &str) -> Result<bool, Box<dyn std::error::Error>> {
    Ok(trash_files(home)?.join(name).join("blob").exists())
}

#[cfg(unix)]
fn take_out_of_the_trash(home: &Path, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    let trashed = trash_files(home)?.join(name);
    if trashed.exists() {
        fs::remove_dir_all(trashed)?;
    }

    Ok(())
}

#[cfg(windows)]
fn trashed_items(name: &str) -> Result<Vec<trash::TrashItem>, trash::Error> {
    Ok(trash::os_limited::list()?
        .into_iter()
        .filter(|item| item.name == name)
        .collect())
}

#[cfg(windows)]
fn is_in_the_trash(_home: &Path, name: &str) -> Result<bool, Box<dyn std::error::Error>> {
    Ok(!trashed_items(name)?.is_empty())
}

#[cfg(windows)]
fn take_out_of_the_trash(_home: &Path, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    trash::os_limited::purge_all(trashed_items(name)?)?;

    Ok(())
}
