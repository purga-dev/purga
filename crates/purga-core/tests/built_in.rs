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

#[test]
fn npm_holds_back_its_caches_while_npm_or_an_npx_package_runs() -> TestResult {
    let home = home("built-in-npm-running")?;
    let npx_package = home.join(".npm/_npx/0123abcd/node_modules/.bin/server");
    write(&home.join(".npm/_cacache/index"), "x")?;
    write(&npx_package, "x")?;

    let mut host = FakeHost::new(&home).with_program("npm");
    host.operating_system = Os::Linux;

    for running in [
        vec![Process {
            name: String::from("npm install"),
            command_line: String::from("npm install"),
        }],
        vec![Process {
            name: String::from("npm exec server"),
            command_line: String::from("npm exec server"),
        }],
        vec![Process {
            name: String::from("node-MainThread"),
            command_line: format!("node {}", npx_package.display()),
        }],
    ] {
        host.processes = Some(running);
        let report = scan(&host);

        assert_eq!(offered(&report, "npm", "cache"), []);
        assert_eq!(offered(&report, "npm", "npx"), []);
    }

    Ok(())
}

#[test]
fn a_running_pnpm_leaves_the_npm_caches_on_offer() -> TestResult {
    let home = home("built-in-npm-under-pnpm")?;
    write(&home.join(".npm/_cacache/index"), "x")?;
    write(&home.join(".npm/_npx/0123abcd/package.json"), "x")?;

    let mut host = FakeHost::new(&home).with_program("npm");
    host.operating_system = Os::Linux;
    host.processes = Some(vec![Process {
        name: String::from("pnpm"),
        command_line: String::from("pnpm vitest run"),
    }]);

    let report = scan(&host);

    assert_eq!(offered(&report, "npm", "cache").len(), 1);
    assert_eq!(offered(&report, "npm", "npx").len(), 1);

    Ok(())
}

#[test]
fn only_these_owners_hold_a_target_back() {
    let owners: Vec<String> = definitions::built_in_definitions()
        .iter()
        .flat_map(|definition| {
            definition.targets.iter().flat_map(move |target| {
                target
                    .owners
                    .iter()
                    .map(move |owner| format!("{}/{} {owner:?}", definition.id, target.id))
            })
        })
        .collect();

    assert_eq!(
        owners,
        [
            r#"adobe-media-cache/files Command("Adobe Premiere Pro")"#,
            r#"adobe-media-cache/files Command("After Effects")"#,
            r#"adobe-media-cache/files Command("AfterFX")"#,
            r#"adobe-media-cache/files Command("Adobe Media Encoder")"#,
            r#"adobe-media-cache/database Command("Adobe Premiere Pro")"#,
            r#"adobe-media-cache/database Command("After Effects")"#,
            r#"adobe-media-cache/database Command("AfterFX")"#,
            r#"adobe-media-cache/database Command("Adobe Media Encoder")"#,
            r#"cargo/registry-cache Process("cargo")"#,
            r#"cargo/registry-src Process("cargo")"#,
            r#"cargo/git-checkouts Process("cargo")"#,
            r#"cypress/cache Process("Cypress")"#,
            r#"discover/cache Process("plasma-discover")"#,
            r#"epic-games-launcher/web-cache Command("EpicGamesLauncher")"#,
            r#"epic-games-launcher/windows-web-cache Command("EpicGamesLauncher")"#,
            r#"epic-games-launcher/windows-web-cache Command("epicgameslauncher")"#,
            r#"epic-games-launcher/windows-web-cache-4147 Command("EpicGamesLauncher")"#,
            r#"epic-games-launcher/windows-web-cache-4147 Command("epicgameslauncher")"#,
            r#"epic-games-launcher/windows-web-cache-4430 Command("EpicGamesLauncher")"#,
            r#"epic-games-launcher/windows-web-cache-4430 Command("epicgameslauncher")"#,
            r#"helm/cache Process("helm")"#,
            r#"jetbrains/cache Command("JetBrains")"#,
            r#"mise/cache Process("mise")"#,
            r#"nix/eval-cache Process("nix")"#,
            r#"node-gyp/cache Command("node-gyp")"#,
            r#"npm/cache Command("npm ")"#,
            r#"npm/cache Command("/_npx/")"#,
            r#"npm/npx Command("npm ")"#,
            r#"npm/npx Command("/_npx/")"#,
            r#"opencode/cache Process("opencode")"#,
            r#"pip/cache Process("pip")"#,
            r#"pip/cache Process("pip3")"#,
            r#"pip/cache Command("-m pip ")"#,
            r#"playwright-go/cache Command("ms-playwright-go")"#,
            r#"playwright/cache Command("ms-playwright")"#,
            r#"pnpm/cache Command("pnpm")"#,
            r#"pnpm/store Command("pnpm")"#,
            r#"poetry/cache Process("poetry")"#,
            r#"pre-commit/environments Process("pre-commit")"#,
            r#"pyright/cache Command("pyright")"#,
            r#"terraform/plugin-cache Process("terraform")"#,
            r#"terragrunt/global-cache Process("terragrunt")"#,
            r#"uv/cache Process("uv")"#,
            r#"uv/cache Process("uvx")"#,
            r#"yarn/cache Command("yarn")"#,
            r#"zig/cache Process("zig")"#,
        ]
    );
}

#[test]
fn nvidia_offers_each_shader_cache_found_alone() -> TestResult {
    for (name, os, folder, target) in [
        (
            "nv-dx",
            Os::Windows,
            "AppData/Local/NVIDIA/DXCache",
            "dx-cache",
        ),
        (
            "nv-gl",
            Os::Windows,
            "AppData/Local/NVIDIA/GLCache",
            "gl-cache",
        ),
        (
            "nv-nv",
            Os::Windows,
            "AppData/Local/NVIDIA Corporation/NV_Cache",
            "nv-cache",
        ),
        (
            "nv-new",
            Os::Linux,
            ".cache/nvidia/GLCache",
            "linux-gl-cache",
        ),
        ("nv-old", Os::Linux, ".nv/GLCache", "linux-old-gl-cache"),
        (
            "nv-xdg",
            Os::Linux,
            ".cache/.nv/GLCache",
            "linux-old-xdg-gl-cache",
        ),
    ] {
        let home = home(name)?;
        let file = home.join(folder).join("shader.bin");
        write(&file, "x")?;

        let mut host = FakeHost::new(&home);
        host.operating_system = os;
        host.env.insert(
            String::from("LOCALAPPDATA"),
            home.join("AppData/Local").display().to_string(),
        );

        assert_eq!(offered(&scan(&host), "nvidia", target), [delete(file)]);
    }

    Ok(())
}

#[test]
fn epic_games_launcher_offers_its_web_caches_unless_the_launcher_runs() -> TestResult {
    let home = home("built-in-epic")?;
    let saved = home.join("AppData/Local/EpicGamesLauncher/Saved");
    let macos_cache = home.join("Library/Caches/com.epicgames.EpicGamesLauncher/webcache");

    write(&saved.join("webcache/index"), "x")?;
    write(&saved.join("webcache_4430/index"), "x")?;
    write(&saved.join("webcache_4147/index"), "x")?;

    write(&saved.join("Config/Windows/GameUserSettings.ini"), "x")?;
    write(&macos_cache.join("index"), "x")?;

    let mut windows = FakeHost::new(&home);
    windows.operating_system = Os::Windows;
    windows.env.insert(
        String::from("LOCALAPPDATA"),
        home.join("AppData/Local").display().to_string(),
    );

    let idle = scan(&windows);

    assert_eq!(
        offered(&idle, "epic-games-launcher", "windows-web-cache"),
        [delete(saved.join("webcache"))]
    );

    assert_eq!(
        offered(&idle, "epic-games-launcher", "windows-web-cache-4430"),
        [delete(saved.join("webcache_4430"))]
    );

    assert_eq!(
        offered(&idle, "epic-games-launcher", "windows-web-cache-4147"),
        [delete(saved.join("webcache_4147"))]
    );

    windows.processes = Some(vec![Process {
        name: String::from("EpicGamesLauncher"),
        command_line: String::from(
            r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe",
        ),
    }]);

    assert_eq!(
        offered(&scan(&windows), "epic-games-launcher", "windows-web-cache"),
        []
    );

    windows.processes = Some(vec![Process {
        name: String::from("epicgameslauncher"),
        command_line: String::from(r"C:\Epic\epicgameslauncher.exe"),
    }]);

    assert_eq!(
        offered(
            &scan(&windows),
            "epic-games-launcher",
            "windows-web-cache-4430"
        ),
        []
    );

    let mut macos = FakeHost::new(&home);
    macos.operating_system = Os::Macos;

    assert_eq!(
        offered(&scan(&macos), "epic-games-launcher", "web-cache"),
        [delete(macos_cache)]
    );

    Ok(())
}

#[test]
fn adobe_media_cache_offers_its_files_unless_an_adobe_app_runs() -> TestResult {
    let home = home("built-in-adobe")?;
    let roaming = home.join("AppData/Roaming");

    let mut macos = FakeHost::new(&home);
    macos.operating_system = Os::Macos;

    let mut windows = FakeHost::new(&home);
    windows.operating_system = Os::Windows;
    windows
        .env
        .insert(String::from("APPDATA"), roaming.display().to_string());

    for (mut host, data) in [
        (macos, home.join("Library/Application Support")),
        (windows, roaming),
    ] {
        let common = data.join("Adobe/Common");
        write(&common.join("Media Cache Files/clip.cfa"), "x")?;
        write(&common.join("Media Cache/database.db"), "x")?;

        let idle = scan(&host);

        assert_eq!(
            offered(&idle, "adobe-media-cache", "files"),
            [delete(common.join("Media Cache Files/clip.cfa"))]
        );

        assert_eq!(
            offered(&idle, "adobe-media-cache", "database"),
            [delete(common.join("Media Cache/database.db"))]
        );

        host.processes = Some(vec![Process {
            name: String::from("Adobe Premiere Pro 2025"),
            command_line: String::from(
                "/Applications/Adobe Premiere Pro 2025/Adobe Premiere Pro 2025.app/Contents/MacOS/Adobe Premiere Pro 2025",
            ),
        }]);

        let editing = scan(&host);

        assert_eq!(offered(&editing, "adobe-media-cache", "files"), []);
        assert_eq!(offered(&editing, "adobe-media-cache", "database"), []);
    }

    Ok(())
}
