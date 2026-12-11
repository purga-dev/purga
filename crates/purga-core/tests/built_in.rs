//! The built-in definitions against fixture homes laid out the way each tool
//! lays out its files.

mod common;

use std::path::PathBuf;

use common::{FakeHost, TestResult, delete, home, write};
use purga_core::definitions::{self, Os};
use purga_core::detect::{self, Reason, ScanReport};
use purga_core::host::{Process, ToolError};
use purga_core::model::{Action, Risk};
use purga_core::validator::{CommandPolicy, Validator};

fn scan(host: &FakeHost) -> ScanReport {
    let catalog = definitions::load(definitions::built_in_sources(), &CommandPolicy::built_in());
    detect::scan(&catalog, host, &Validator::for_host(host))
}

fn offered(report: &ScanReport, entity: &str, target: &str) -> Vec<Action> {
    report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .flat_map(|target| &target.items)
        .filter(|item| item.entity_id == entity && item.target_id == target)
        .map(|item| item.action.clone())
        .collect()
}

const FLATPAK_APPLICATIONS: [&str; 4] = ["flatpak", "list", "--app", "--columns=application"];
const FLATPAK_RUNNING: [&str; 3] = ["flatpak", "ps", "--columns=application"];

fn flatpak_home(test: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let home = home(test)?;
    write(&home.join(".var/app/org.example.Gone/config/settings"), "x")?;
    write(&home.join(".var/app/org.example.Kept/config/settings"), "x")?;
    Ok(home)
}

#[test]
fn flatpak_offers_the_data_of_removed_applications_only() -> TestResult {
    let home = flatpak_home("built-in-flatpak-leftovers")?;
    let host = FakeHost::new(&home)
        .with_program("flatpak")
        .with_tool(&FLATPAK_APPLICATIONS, Ok("org.example.Kept\n"));

    let report = scan(&host);

    assert_eq!(
        offered(&report, "flatpak", "leftovers"),
        [delete(home.join(".var/app/org.example.Gone"))]
    );
    Ok(())
}

#[test]
fn flatpak_holds_back_the_cache_of_a_running_application() -> TestResult {
    let home = home("built-in-flatpak-running")?;
    write(&home.join(".var/app/org.example.Idle/cache/page"), "x")?;
    write(&home.join(".var/app/org.example.Busy/cache/page"), "x")?;
    let host = FakeHost::new(&home)
        .with_program("flatpak")
        .with_tool(&FLATPAK_RUNNING, Ok("org.example.Busy\n"));

    let report = scan(&host);

    assert_eq!(
        offered(&report, "flatpak", "app-caches"),
        [delete(home.join(".var/app/org.example.Idle/cache"))]
    );
    let held: Vec<&Reason> = report
        .not_cleaned
        .iter()
        .filter(|held| held.target_id == "app-caches")
        .map(|held| &held.reason)
        .collect();
    assert_eq!(
        held,
        [&Reason::OwnerRunning {
            owner: String::from("org.example.Busy")
        }]
    );
    Ok(())
}

/// Steam links its `cache` to `.cache`; removing the link breaks the application.
#[cfg(unix)]
#[test]
fn flatpak_offers_real_folders_only() -> TestResult {
    let home = home("built-in-flatpak-folders")?;
    let applications = home.join(".var/app");

    write(&applications.join("org.example.Linked/.cache/page"), "x")?;
    std::os::unix::fs::symlink(".cache", applications.join("org.example.Linked/cache"))?;
    write(&applications.join("org.example.File/cache"), "x")?;
    write(&applications.join(".directory"), "x")?;

    let host = FakeHost::new(&home)
        .with_program("flatpak")
        .with_tool(&FLATPAK_RUNNING, Ok(""))
        .with_tool(
            &FLATPAK_APPLICATIONS,
            Ok("org.example.Linked\norg.example.File\n"),
        );

    let report = scan(&host);

    assert_eq!(offered(&report, "flatpak", "app-caches"), []);
    assert_eq!(offered(&report, "flatpak", "leftovers"), []);
    Ok(())
}

/// `clean --yes` skips these, so a risk lowered by mistake runs on a timer.
#[test]
fn only_these_targets_are_unsafe_or_protected() {
    let catalog = definitions::load(definitions::built_in_sources(), &CommandPolicy::built_in());
    let mut held: Vec<String> = catalog
        .definitions
        .iter()
        .flat_map(|loaded| {
            loaded
                .definition
                .targets
                .iter()
                .filter(|target| matches!(target.risk, Risk::Unsafe | Risk::Protected))
                .map(|target| format!("{}/{} {:?}", loaded.definition.id, target.id, target.risk))
        })
        .collect();
    held.sort();

    assert_eq!(
        held,
        [
            "apt/autoremove Unsafe",
            "docker/dangling-volumes Unsafe",
            "docker/unused Unsafe",
            "flatpak/leftovers Protected",
            "jetbrains/cache Unsafe",
            "trash/home-trash Unsafe",
        ]
    );
}

/// The allowed commands come from these same definitions, so a widened or
/// added command passes the validator; this list is the check that it doesn't.
#[test]
fn only_these_commands_run() {
    let mut commands: Vec<String> = definitions::built_in_definitions()
        .iter()
        .flat_map(|definition| &definition.targets)
        .flat_map(|target| target.commands())
        .map(|command| format!("{:?} {}", command.role, command.argv.join(" ")))
        .collect();
    commands.sort();
    commands.dedup();

    assert_eq!(
        commands,
        [
            "Clean apt-get autoremove --assumeyes",
            "Clean apt-get clean",
            "Clean docker system prune --all --force",
            "Clean docker volume rm {item}",
            "Clean flatpak uninstall --unused --assumeyes",
            "Clean go clean -cache",
            "Clean journalctl --vacuum-size=200M",
            "Clean nix-collect-garbage",
            "Clean npm cache clean --force",
            "Clean pnpm store prune",
            "Clean uv cache clean",
            "Query docker system df --format json",
            "Query docker volume ls --filter dangling=true --quiet",
            "Query flatpak list --app --columns=application",
            "Query flatpak ps --columns=application",
            "Query go env GOMODCACHE",
            "Query nix-store --gc --print-dead",
        ]
    );
}

#[test]
fn flatpak_offers_no_leftover_when_the_application_list_fails_or_is_empty() -> TestResult {
    let home = flatpak_home("built-in-flatpak-list-fails")?;
    for output in [
        Err(ToolError::Status(String::from("exit status: 1"))),
        Ok(""),
        Ok(" \n"),
    ] {
        let host = FakeHost::new(&home)
            .with_program("flatpak")
            .with_tool(&FLATPAK_APPLICATIONS, output);

        let report = scan(&host);

        assert_eq!(offered(&report, "flatpak", "leftovers"), []);
        let held: Vec<&str> = report
            .not_cleaned
            .iter()
            .map(|held| held.target_id.as_str())
            .collect();
        assert!(held.contains(&"leftovers"), "{held:?}");
    }
    Ok(())
}

#[test]
fn go_offers_its_caches_on_macos_and_windows() -> TestResult {
    let home = home("built-in-go-elsewhere")?;
    let local = home.join("AppData/Local");
    write(&home.join("go/pkg/mod/cache/download/blob"), "x")?;

    let mut macos = FakeHost::new(&home).with_program("go");
    macos.operating_system = Os::Macos;

    let mut windows = FakeHost::new(&home).with_program("go");
    windows.operating_system = Os::Windows;
    windows
        .env
        .insert(String::from("LOCALAPPDATA"), local.display().to_string());

    for (host, cache) in [(macos, home.join("Library/Caches")), (windows, local)] {
        write(&cache.join("go-build/blob"), "x")?;
        let report = scan(&host);

        assert_eq!(
            offered(&report, "go", "build-cache"),
            [Action::RunTool {
                argv: vec![
                    String::from("go"),
                    String::from("clean"),
                    String::from("-cache")
                ],
            }]
        );
        assert_eq!(
            offered(&report, "go", "module-download-cache"),
            [delete(home.join("go/pkg/mod/cache"))]
        );
        std::fs::remove_dir_all(cache.join("go-build"))?;
    }
    Ok(())
}

#[test]
fn go_module_cache_is_where_go_says() -> TestResult {
    let home = home("built-in-go-moved")?;
    let modules = home.join("elsewhere/mod");
    write(&modules.join("cache/download/blob"), "x")?;
    let host = FakeHost::new(&home).with_program("go").with_tool(
        &["go", "env", "GOMODCACHE"],
        Ok(&format!("{}\n", modules.display())),
    );

    let report = scan(&host);

    assert_eq!(
        offered(&report, "go", "module-download-cache"),
        [delete(modules.join("cache"))]
    );
    Ok(())
}

#[test]
fn cargo_offers_its_caches_on_macos_and_windows_unless_cargo_runs() -> TestResult {
    let home = home("built-in-cargo-elsewhere")?;
    for directory in ["registry/cache", "registry/src", "git/checkouts"] {
        write(&home.join(".cargo").join(directory).join("blob"), "x")?;
    }

    for system in [Os::Macos, Os::Windows] {
        let mut host = FakeHost::new(&home).with_program("cargo");
        host.operating_system = system;

        let idle = scan(&host);
        host.processes = Some(vec![Process {
            name: String::from("cargo"),
            command_line: String::from("cargo build"),
        }]);
        let building = scan(&host);

        assert_eq!(
            offered(&idle, "cargo", "registry-cache"),
            [delete(home.join(".cargo/registry/cache"))]
        );
        assert_eq!(
            offered(&idle, "cargo", "registry-src"),
            [delete(home.join(".cargo/registry/src"))]
        );
        assert_eq!(
            offered(&idle, "cargo", "git-checkouts"),
            [delete(home.join(".cargo/git/checkouts"))]
        );
        assert_eq!(offered(&building, "cargo", "registry-cache"), []);
    }
    Ok(())
}

#[test]
fn docker_estimates_what_prune_removes_and_not_the_volumes() -> TestResult {
    let home = home("built-in-docker-estimate")?;
    let output = r#"{"Active":"9","Reclaimable":"1.5GB (31%)","Size":"20.17GB","TotalCount":"27","Type":"Images"}
{"Active":"10","Reclaimable":"0B (0%)","Size":"26.41MB","TotalCount":"10","Type":"Containers"}
{"Active":"8","Reclaimable":"3.753GB (65%)","Size":"5.752GB","TotalCount":"15","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"2.25kB","Size":"12.63GB","TotalCount":"153","Type":"Build Cache"}
"#;
    let host = FakeHost::new(&home)
        .with_program("docker")
        .with_tool(&["docker", "system", "df", "--format", "json"], Ok(output));

    let report = scan(&host);

    let sizes: Vec<Option<u64>> = report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .flat_map(|target| &target.items)
        .filter(|item| item.entity_id == "docker" && item.target_id == "unused")
        .map(|item| item.size_bytes)
        .collect();
    assert_eq!(sizes, [Some(1_500_002_250)]);
    Ok(())
}
