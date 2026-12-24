//! The built-in definitions against fixture homes laid out the way each tool
//! lays out its files.

mod common;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use common::{DAY, FakeHost, TestResult, delete, home, write};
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

#[cfg(unix)]
#[test]
fn flatpak_reads_an_application_id_as_a_name_only() -> TestResult {
    let home = flatpak_home("built-in-flatpak-relative")?;
    let gone = home.join(".var/app/org.example.Gone");

    let to_root = "../".repeat(std::env::current_dir()?.components().count());
    let listed = format!("org.example.Kept\n{to_root}{}/missing/..\n", gone.display());

    let host = FakeHost::new(&home)
        .with_program("flatpak")
        .with_tool(&FLATPAK_APPLICATIONS, Ok(&listed));

    assert_eq!(
        offered(&scan(&host), "flatpak", "leftovers"),
        [delete(gone)]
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
            "kdenlive/proxy Unsafe",
            "trash/home-trash Unsafe",
            "winetricks/cache Unsafe",
        ]
    );
}

/// `purga clean cache` takes every definition tagged `cache`, so a tag added
/// by mistake puts a slow or lossy target into the weekly run.
#[test]
fn only_these_definitions_stay_out_of_the_cache_tag() {
    let built_in = definitions::built_in_definitions();
    let mut untagged: Vec<&str> = built_in
        .iter()
        .filter(|definition| !definition.tags.iter().any(|tag| tag == "cache"))
        .map(|definition| definition.id.as_str())
        .collect();

    untagged.sort_unstable();

    assert_eq!(
        untagged,
        [
            "adobe-media-cache",
            "apt",
            "claude-code",
            "coredump",
            "docker",
            "dolphin-emu",
            "flatpak",
            "journald",
            "kdenlive",
            "lutris",
            "mesa",
            "nix",
            "nvidia",
            "prismlauncher",
            "projects",
            "trash",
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
            "Query pnpm store path",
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
fn pnpm_offers_every_store_but_the_one_it_uses_left_alone_for_30_days() -> TestResult {
    let home = home("built-in-pnpm-old-stores")?;

    let stores = home.join(".local/share/pnpm/store");
    write(&stores.join("v11/index.db"), "x")?;
    std::thread::sleep(Duration::from_millis(20));
    write(&stores.join("v10/index.db"), "x")?;

    let store_path = ["pnpm", "store", "path"];
    let current = format!("{}\n", stores.join("v11").display());
    let mut host = FakeHost::new(&home)
        .with_program("pnpm")
        .with_tool(&store_path, Ok(&current));

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(stores.join("v10"))]
    );

    host.now = SystemTime::now() + 29 * DAY;

    assert_eq!(offered(&scan(&host), "pnpm", "old-stores"), []);

    let pnpm_home = home.join("pnpm-home");
    write(&pnpm_home.join("store/v10/index.db"), "x")?;
    write(&pnpm_home.join("store/v11/index.db"), "x")?;

    host.env
        .insert(String::from("PNPM_HOME"), pnpm_home.display().to_string());

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    let custom = pnpm_home.join("store/custom/v11");
    write(&custom.join("index.db"), "x")?;

    host.tools.borrow_mut().insert(
        store_path.map(String::from).to_vec(),
        Ok(format!("{}\n", custom.display())),
    );

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    host.tools.borrow_mut().insert(
        store_path.map(String::from).to_vec(),
        Err(ToolError::Start(String::from("not found"))),
    );

    assert_eq!(offered(&scan(&host), "pnpm", "old-stores"), []);

    Ok(())
}

#[cfg(unix)]
#[test]
fn pnpm_keeps_the_store_it_names_through_a_link() -> TestResult {
    let home = home("built-in-pnpm-linked-store")?;

    let real_home = home.join("pnpm-real");
    write(&real_home.join("store/custom/v10/index.db"), "x")?;
    write(&real_home.join("store/v10/index.db"), "x")?;

    let pnpm_home = home.join("pnpm-home");
    std::os::unix::fs::symlink(&real_home, &pnpm_home)?;
    std::os::unix::fs::symlink(real_home.join("store/custom"), home.join("active-store"))?;

    let current = format!("{}\n", home.join("active-store/v11").display());
    let mut host = FakeHost::new(&home)
        .with_program("pnpm")
        .with_tool(&["pnpm", "store", "path"], Ok(&current));

    host.env
        .insert(String::from("PNPM_HOME"), pnpm_home.display().to_string());

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    std::os::unix::fs::symlink("pnpm-real/store/custom/next", home.join("next-store"))?;

    let current = format!("{}\n", home.join("next-store/v11").display());
    host.tools.borrow_mut().insert(
        ["pnpm", "store", "path"].map(String::from).to_vec(),
        Ok(current),
    );

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    std::os::unix::fs::symlink("second-store", home.join("first-store"))?;
    std::os::unix::fs::symlink("pnpm-real/store/custom/next", home.join("second-store"))?;

    let current = format!("{}\n", home.join("first-store/v11").display());
    host.tools.borrow_mut().insert(
        ["pnpm", "store", "path"].map(String::from).to_vec(),
        Ok(current),
    );

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    std::os::unix::fs::symlink("loop-b", home.join("loop-a"))?;
    std::os::unix::fs::symlink("loop-a", home.join("loop-b"))?;

    let current = format!("{}\n", home.join("loop-a/v11").display());
    host.tools.borrow_mut().insert(
        ["pnpm", "store", "path"].map(String::from).to_vec(),
        Ok(current),
    );

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [
            delete(pnpm_home.join("store/custom")),
            delete(pnpm_home.join("store/v10")),
        ]
    );

    write(&real_home.join("store/shared/index.db"), "x")?;
    std::os::unix::fs::symlink(real_home.join("store/shared"), real_home.join("store/v12"))?;

    let current = format!("{}\n", pnpm_home.join("store/v12").display());
    host.tools.borrow_mut().insert(
        ["pnpm", "store", "path"].map(String::from).to_vec(),
        Ok(current),
    );

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [
            delete(pnpm_home.join("store/custom")),
            delete(pnpm_home.join("store/v10")),
        ]
    );

    Ok(())
}

#[cfg(unix)]
#[test]
fn pnpm_keeps_the_store_folder_holding_the_link_it_names() -> TestResult {
    let home = home("built-in-pnpm-link-in-store")?;

    let real_home = home.join("pnpm-real");
    write(&real_home.join("store/v10/index.db"), "x")?;
    write(&real_home.join("store/custom/notes"), "x")?;

    let pnpm_home = home.join("pnpm-home");
    std::os::unix::fs::symlink(&real_home, &pnpm_home)?;

    write(&home.join("external/v11/index.db"), "x")?;
    std::os::unix::fs::symlink(home.join("external"), pnpm_home.join("store/custom/active"))?;

    let current = format!("{}\n", pnpm_home.join("store/custom/active/v11").display());
    let mut host = FakeHost::new(&home)
        .with_program("pnpm")
        .with_tool(&["pnpm", "store", "path"], Ok(&current));

    host.env
        .insert(String::from("PNPM_HOME"), pnpm_home.display().to_string());

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    let alias = home.join("alias");
    std::os::unix::fs::symlink(pnpm_home.join("store/custom/active"), &alias)?;

    host.tools.borrow_mut().insert(
        ["pnpm", "store", "path"].map(String::from).to_vec(),
        Ok(format!("{}\n", alias.join("v11").display())),
    );

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    write(&real_home.join("store/shared/v11/index.db"), "x")?;
    let through_parent = home.join("through-parent");
    std::os::unix::fs::symlink(pnpm_home.join("store/custom/../shared"), &through_parent)?;

    host.tools.borrow_mut().insert(
        ["pnpm", "store", "path"].map(String::from).to_vec(),
        Ok(format!("{}\n", through_parent.join("v11").display())),
    );

    assert_eq!(
        offered(&scan(&host), "pnpm", "old-stores"),
        [delete(pnpm_home.join("store/v10"))]
    );

    Ok(())
}

#[test]
fn pnpm_offers_the_pinned_versions_unused_for_30_days() -> TestResult {
    let home = home("built-in-pnpm-versions")?;
    let pinned = "package-manager-store/v11/links/@pnpm/exe/10.20.0/pnpm";
    let default_home = home.join(".local/share/pnpm");
    write(&default_home.join(pinned), "x")?;

    let mut host = FakeHost::new(&home).with_program("pnpm");
    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "versions"),
        [delete(default_home.join("package-manager-store"))]
    );

    let pnpm_home = home.join("pnpm-home");
    write(&pnpm_home.join(pinned), "x")?;

    host.env
        .insert(String::from("PNPM_HOME"), pnpm_home.display().to_string());

    host.now = SystemTime::now() + 29 * DAY;

    assert_eq!(offered(&scan(&host), "pnpm", "versions"), []);

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(
        offered(&scan(&host), "pnpm", "versions"),
        [delete(pnpm_home.join("package-manager-store"))]
    );

    host.processes = Some(vec![Process {
        name: String::from("pnpm"),
        command_line: String::from("pnpm install"),
    }]);

    assert_eq!(offered(&scan(&host), "pnpm", "versions"), []);

    Ok(())
}

#[test]
fn a_running_pnpm_alias_holds_the_old_stores_and_the_pinned_versions() -> TestResult {
    let home = home("built-in-pnpm-aliases")?;

    let pnpm_home = home.join(".local/share/pnpm");
    write(&pnpm_home.join("store/v10/index.db"), "x")?;
    write(&pnpm_home.join("store/v11/index.db"), "x")?;
    write(&pnpm_home.join("package-manager-store/v11/index.db"), "x")?;

    let current = format!("{}\n", pnpm_home.join("store/v11").display());
    let mut host = FakeHost::new(&home)
        .with_program("pnpm")
        .with_tool(&["pnpm", "store", "path"], Ok(&current));

    host.now = SystemTime::now() + 30 * DAY;

    assert_eq!(offered(&scan(&host), "pnpm", "old-stores").len(), 1);
    assert_eq!(offered(&scan(&host), "pnpm", "versions").len(), 1);

    for (name, command_line) in [
        ("pn", "pn"),
        ("pn", "pn exec sleep 2"),
        ("node", "node /usr/local/bin/pn exec sleep 2"),
        ("node", "node /usr/local/bin/pn"),
        ("pnpx", "pnpx"),
        ("node", "node /usr/local/bin/pnpx cowsay"),
        ("pnx", "/usr/local/bin/pnx"),
        ("pnx", "pnx cowsay"),
    ] {
        host.processes = Some(vec![Process {
            name: String::from(name),
            command_line: String::from(command_line),
        }]);

        let report = scan(&host);

        assert_eq!(offered(&report, "pnpm", "old-stores"), [], "{command_line}");
        assert_eq!(offered(&report, "pnpm", "versions"), [], "{command_line}");
    }

    Ok(())
}

#[test]
fn virtualenv_offers_its_cache_unless_a_new_environment_is_being_made() -> TestResult {
    let home = home("built-in-virtualenv")?;
    let cache = home.join(".cache/virtualenv");
    write(&cache.join("wheel/3.13/embed/pip.whl"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Linux;

    assert_eq!(
        offered(&scan(&host), "virtualenv", "cache"),
        [delete(cache)]
    );

    for (name, command_line) in [
        (
            "python3",
            "/usr/bin/python3 -mvirtualenv /home/user/.cache/pre-commit/repo/py_env-python3 -p python3",
        ),
        ("python3", "python3 -m virtualenv .venv"),
        ("python3", "python3 /home/user/virtualenv.pyz .venv"),
        ("virtualenv", "/usr/bin/python3 /usr/bin/virtualenv .venv"),
        (
            "python",
            "/home/user/.cache/uv/env/bin/python /home/user/.cache/uv/env/bin/virtualenv env1",
        ),
        ("tox", "/home/user/.local/bin/tox"),
        (
            "python",
            "/home/user/.cache/uv/env/bin/python /home/user/.cache/uv/env/bin/tox",
        ),
        ("python3", "python3 -m tox"),
        ("python3", "python3 -mtox"),
        (
            "python",
            "/home/user/.cache/uv/env/bin/python /home/user/.cache/uv/env/bin/poetry install",
        ),
        (
            "python",
            "/home/user/.cache/uv/env/bin/python /home/user/.cache/uv/env/bin/hatch env create",
        ),
    ] {
        host.processes = Some(vec![Process {
            name: String::from(name),
            command_line: String::from(command_line),
        }]);

        assert_eq!(
            offered(&scan(&host), "virtualenv", "cache"),
            [],
            "{command_line}"
        );
    }

    Ok(())
}

#[test]
fn a_folder_a_variable_names_is_offered_only_with_what_the_tool_writes_there() -> TestResult {
    let home = home("built-in-env-markers")?;

    for (variable, entity, target, folder, loose, written) in [
        (
            "VIRTUALENV_OVERRIDE_APP_DATA",
            "virtualenv",
            "cache",
            "virtualenv-wheels",
            "wheel/notes.txt",
            "wheel/house/pip.whl",
        ),
        (
            "VIRTUALENV_OVERRIDE_APP_DATA",
            "virtualenv",
            "cache",
            "virtualenv-interpreters",
            "py_notes.txt",
            "py_info/5/interpreter.json",
        ),
        (
            "CYPRESS_CACHE_FOLDER",
            "cypress",
            "cache",
            "cypress",
            "cypress-14.0.0/Cypress/notes.txt",
            "14.0.0/Cypress/resources/app/package.json",
        ),
        (
            "UV_CACHE_DIR",
            "uv",
            "cache",
            "uv",
            "CACHEDIR.TAG.bak",
            "CACHEDIR.TAG",
        ),
        (
            "PRE_COMMIT_HOME",
            "pre-commit",
            "environments",
            "pre-commit",
            "db.db-journal",
            "db.db",
        ),
        (
            "PLAYWRIGHT_BROWSERS_PATH",
            "playwright",
            "cache",
            "playwright",
            "links/notes.txt",
            ".links/project",
        ),
    ] {
        let folder = home.join(folder);
        write(&folder.join(loose), "x")?;

        let mut host = FakeHost::new(&home).with_program(entity);
        host.operating_system = Os::Linux;
        host.env
            .insert(String::from(variable), folder.display().to_string());

        assert_eq!(offered(&scan(&host), entity, target), [], "{loose}");

        write(&folder.join(written), "x")?;

        assert_ne!(offered(&scan(&host), entity, target), [], "{written}");
    }

    Ok(())
}

const OWNERS: &[&str] = &[
    r#"adobe-media-cache/files Command("Adobe Premiere Pro")"#,
    r#"adobe-media-cache/files Command("After Effects")"#,
    r#"adobe-media-cache/files Command("AfterFX")"#,
    r#"adobe-media-cache/files Command("Adobe Media Encoder")"#,
    r#"adobe-media-cache/database Command("Adobe Premiere Pro")"#,
    r#"adobe-media-cache/database Command("After Effects")"#,
    r#"adobe-media-cache/database Command("AfterFX")"#,
    r#"adobe-media-cache/database Command("Adobe Media Encoder")"#,
    r#"bottles/temp Process("bottles")"#,
    r#"bottles/temp Process("bottles-cli")"#,
    r#"bottles/flatpak-temp Process("bottles")"#,
    r#"bottles/flatpak-temp Process("bottles-cli")"#,
    r#"brave/cache Process("brave")"#,
    r#"brave/beta-cache Process("brave")"#,
    r#"brave/nightly-cache Process("brave")"#,
    r#"brave/dev-cache Process("brave")"#,
    r#"cargo/registry-cache Process("cargo")"#,
    r#"cargo/registry-src Process("cargo")"#,
    r#"cargo/git-checkouts Process("cargo")"#,
    r#"chromium/cache Process("chromium")"#,
    r#"chromium/cache Process("chromium-browser")"#,
    r#"cocoapods/cache Command("bin/pod ")"#,
    r#"cocoapods/cache Command("ruby -S pod ")"#,
    r#"cypress/cache Process("Cypress")"#,
    r#"discord/cache Process("Discord")"#,
    r#"discord/code-cache Process("Discord")"#,
    r#"discord/gpu-cache Process("Discord")"#,
    r#"discover/cache Process("plasma-discover")"#,
    r#"dolphin-emu/shaders Process("dolphin-emu")"#,
    r#"dolphin-emu/shaders Process("dolphin-emu-nogui")"#,
    r#"dolphin-emu/old-shaders Process("dolphin-emu")"#,
    r#"dolphin-emu/old-shaders Process("dolphin-emu-nogui")"#,
    r#"edge/cache Process("msedge")"#,
    r#"edge/beta-cache Process("msedge")"#,
    r#"edge/dev-cache Process("msedge")"#,
    r#"epic-games-launcher/web-cache Command("EpicGamesLauncher")"#,
    r#"epic-games-launcher/windows-web-cache Command("EpicGamesLauncher")"#,
    r#"epic-games-launcher/windows-web-cache-4147 Command("EpicGamesLauncher")"#,
    r#"epic-games-launcher/windows-web-cache-4430 Command("EpicGamesLauncher")"#,
    r#"firefox/cache Process("firefox")"#,
    r#"firefox/cache Process("firefox-bin")"#,
    r#"firefox/cache Process("firefox-esr")"#,
    r#"firefox/cache Process(".firefox-wrapped")"#,
    r#"firefox/cache Process(".firefox-devedition-wrapped")"#,
    r#"firefox/cache Process("firefox-devedition")"#,
    r#"google-chrome/cache Process("chrome")"#,
    r#"helm/cache Process("helm")"#,
    r#"homebrew/cache Command("Homebrew/brew.sh")"#,
    r#"homebrew/cache Command("Homebrew/brew.rb")"#,
    r#"jetbrains/cache Command("JetBrains")"#,
    r#"kdenlive/proxy Process("kdenlive")"#,
    r#"kdenlive/proxy Process("kdenlive_render")"#,
    r#"kicad/models Process("kicad")"#,
    r#"kicad/models Process("pcbnew")"#,
    r#"kicad/models Process("kicad-cli")"#,
    r#"kicad/models Process("eeschema")"#,
    r#"lutris/shaders Process("lutris")"#,
    r#"lutris/shaders Command("bin/lutris")"#,
    r#"lutris/installer Process("lutris")"#,
    r#"lutris/installer Command("bin/lutris")"#,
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
    r#"pnpm/old-stores Command("pnpm")"#,
    r#"pnpm/old-stores Command("pnpx")"#,
    r#"pnpm/old-stores Command("pnx")"#,
    r#"pnpm/old-stores Command("/pn")"#,
    r#"pnpm/old-stores Process("pn")"#,
    r#"pnpm/versions Command("pnpm")"#,
    r#"pnpm/versions Command("pnpx")"#,
    r#"pnpm/versions Command("pnx")"#,
    r#"pnpm/versions Command("/pn")"#,
    r#"pnpm/versions Process("pn")"#,
    r#"poetry/cache Process("poetry")"#,
    r#"pre-commit/environments Process("pre-commit")"#,
    r#"prismlauncher/cache Process("prismlauncher")"#,
    r#"prismlauncher/flatpak-cache Process("prismlauncher")"#,
    r#"pyright/cache Command("pyright")"#,
    r#"signal/cache Process("Signal")"#,
    r#"signal/code-cache Process("Signal")"#,
    r#"signal/gpu-cache Process("Signal")"#,
    r#"telegram/cache Process("Telegram")"#,
    r#"telegram/cache Process("telegram-desktop")"#,
    r#"telegram/cache Process(".Telegram-wrapped")"#,
    r#"telegram/media-cache Process("Telegram")"#,
    r#"telegram/media-cache Process("telegram-desktop")"#,
    r#"telegram/media-cache Process(".Telegram-wrapped")"#,
    r#"telegram/flatpak-cache Process("Telegram")"#,
    r#"telegram/flatpak-cache Process("telegram-desktop")"#,
    r#"telegram/flatpak-cache Process(".Telegram-wrapped")"#,
    r#"telegram/flatpak-media-cache Process("Telegram")"#,
    r#"telegram/flatpak-media-cache Process("telegram-desktop")"#,
    r#"telegram/flatpak-media-cache Process(".Telegram-wrapped")"#,
    r#"terraform/plugin-cache Process("terraform")"#,
    r#"terragrunt/global-cache Process("terragrunt")"#,
    r#"thunderbird/cache Process("thunderbird")"#,
    r#"thunderbird/cache Process("thunderbird-bin")"#,
    r#"thunderbird/cache Process(".thunderbird-wrapped")"#,
    r#"unity/package-cache Process("Unity")"#,
    r#"unity/linux-package-cache Process("Unity")"#,
    r#"unity/windows-package-cache Process("Unity")"#,
    r#"uv/cache Process("uv")"#,
    r#"uv/cache Process("uvx")"#,
    r#"virtualenv/cache Command("bin/virtualenv")"#,
    r#"virtualenv/cache Command("-mvirtualenv ")"#,
    r#"virtualenv/cache Command("-m virtualenv ")"#,
    r#"virtualenv/cache Command("virtualenv.pyz")"#,
    r#"virtualenv/cache Command("bin/tox")"#,
    r#"virtualenv/cache Command("-m tox")"#,
    r#"virtualenv/cache Command("-mtox")"#,
    r#"virtualenv/cache Command("poetry ")"#,
    r#"virtualenv/cache Command("hatch ")"#,
    r#"vscode-cpptools/cache Process("cpptools")"#,
    r#"vscode/cache Process("Code")"#,
    r#"vscode/code-cache Process("Code")"#,
    r#"vscode/gpu-cache Process("Code")"#,
    r#"vscode/compiled-code Process("Code")"#,
    r#"wine/add-ons Process("wineserver")"#,
    r#"wine/add-ons Process("wineserver32")"#,
    r#"wine/add-ons Process("wineserver64")"#,
    r#"winetricks/cache Process("winetricks")"#,
    r#"xcode/derived-data Process("Xcode")"#,
    r#"xcode/derived-data Process("xcodebuild")"#,
    r#"yarn/cache Command("yarn")"#,
    r#"zig/cache Process("zig")"#,
];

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

    assert_eq!(owners, OWNERS);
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

#[test]
fn xcode_offers_derived_data_a_week_old_unless_it_builds() -> TestResult {
    let home = home("built-in-xcode")?;
    let derived = home.join("Library/Developer/Xcode/DerivedData");
    write(&derived.join("App-abc/Build/app.o"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Macos;

    assert_eq!(
        offered(&scan(&host), "xcode", "derived-data"),
        [delete(derived.join("App-abc"))]
    );

    for (name, command_line) in [
        ("Xcode", "/Applications/Xcode.app/Contents/MacOS/Xcode"),
        ("xcodebuild", "xcodebuild -scheme App build"),
    ] {
        host.processes = Some(vec![Process {
            name: String::from(name),
            command_line: String::from(command_line),
        }]);

        assert_eq!(offered(&scan(&host), "xcode", "derived-data"), []);
    }

    let risks: Vec<Risk> = scan(&host)
        .entities
        .iter()
        .filter(|entity| entity.id == "xcode")
        .flat_map(|entity| &entity.targets)
        .filter(|target| target.id == "derived-data")
        .map(|target| target.risk)
        .collect();

    assert_eq!(risks, [Risk::Risky]);

    let mut newest = SystemTime::UNIX_EPOCH;
    for path in [
        derived.join("App-abc"),
        derived.join("App-abc/Build"),
        derived.join("App-abc/Build/app.o"),
    ] {
        newest = newest.max(path.metadata()?.modified()?);
    }

    host.processes = Some(Vec::new());
    host.now = newest + 7 * DAY - Duration::from_secs(1);

    assert_eq!(offered(&scan(&host), "xcode", "derived-data"), []);

    host.now = newest + 7 * DAY;

    assert_eq!(
        offered(&scan(&host), "xcode", "derived-data"),
        [delete(derived.join("App-abc"))]
    );

    Ok(())
}

#[test]
fn cocoapods_offers_its_cache_unless_pod_runs() -> TestResult {
    let home = home("built-in-cocoapods")?;
    let cache = home.join("Library/Caches/CocoaPods");
    write(&cache.join("Pods/Release/Alamofire/pod.tar"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Macos;

    assert_eq!(
        offered(&scan(&host), "cocoapods", "cache"),
        [delete(cache.join("Pods"))]
    );

    host.processes = Some(vec![Process {
        name: String::from("podman"),
        command_line: String::from("/opt/homebrew/bin/podman machine start"),
    }]);

    assert_eq!(
        offered(&scan(&host), "cocoapods", "cache"),
        [delete(cache.join("Pods"))]
    );

    host.processes = Some(vec![Process {
        name: String::from("ruby"),
        command_line: String::from("ruby /opt/homebrew/bin/pod install"),
    }]);

    assert_eq!(offered(&scan(&host), "cocoapods", "cache"), []);

    host.processes = Some(vec![Process {
        name: String::from("ruby"),
        command_line: String::from("ruby -S pod install"),
    }]);

    assert_eq!(offered(&scan(&host), "cocoapods", "cache"), []);

    Ok(())
}

#[test]
fn homebrew_offers_its_download_cache_unless_brew_runs() -> TestResult {
    let home = home("built-in-homebrew")?;

    let mut linux = FakeHost::new(&home);
    linux.operating_system = Os::Linux;

    let mut macos = FakeHost::new(&home);
    macos.operating_system = Os::Macos;

    for (mut host, cache) in [
        (linux, home.join(".cache/Homebrew")),
        (macos, home.join("Library/Caches/Homebrew")),
    ] {
        write(&cache.join("downloads/abc--wget.bottle.tar.gz"), "x")?;
        write(&cache.join("api/formula.jws.json"), "x")?;
        write(&cache.join("Logs/wget/01.configure"), "x")?;

        assert_eq!(
            offered(&scan(&host), "homebrew", "cache"),
            [
                delete(cache.join("Logs")),
                delete(cache.join("api")),
                delete(cache.join("downloads")),
            ]
        );

        for (name, command_line) in [
            (
                "bash",
                "/bin/bash -p /opt/homebrew/Library/Homebrew/brew.sh update",
            ),
            (
                "ruby",
                "/opt/homebrew/Library/Homebrew/vendor/portable-ruby/current/bin/ruby -W1 -- /opt/homebrew/Library/Homebrew/brew.rb install wget",
            ),
        ] {
            host.processes = Some(vec![Process {
                name: String::from(name),
                command_line: String::from(command_line),
            }]);

            assert_eq!(offered(&scan(&host), "homebrew", "cache"), []);
        }
    }

    let documents = home.join("Documents");
    write(&documents.join("notes/thesis.txt"), "x")?;

    let mut moved = FakeHost::new(&home);
    moved.operating_system = Os::Linux;
    moved.env.insert(
        String::from("HOMEBREW_CACHE"),
        documents.display().to_string(),
    );

    let cache = home.join(".cache/Homebrew");

    assert_eq!(
        offered(&scan(&moved), "homebrew", "cache"),
        [
            delete(cache.join("Logs")),
            delete(cache.join("api")),
            delete(cache.join("downloads")),
        ]
    );

    Ok(())
}

#[test]
fn linux_app_caches_are_offered_where_each_app_keeps_them() -> TestResult {
    let home = home("built-in-linux-apps")?;
    let cache = home.join(".cache");

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Linux;

    for (entity, target, folder) in [
        ("google-chrome", "cache", "google-chrome"),
        ("chromium", "cache", "chromium"),
        ("wine", "add-ons", "wine"),
        ("winetricks", "cache", "winetricks"),
        ("vscode-cpptools", "cache", "vscode-cpptools"),
    ] {
        write(&cache.join(folder).join("blob"), "x")?;

        assert_eq!(
            offered(&scan(&host), entity, target),
            [delete(cache.join(folder))],
            "{entity}"
        );
    }

    Ok(())
}

#[test]
fn chromium_keeps_its_cache_while_it_runs_under_either_name() -> TestResult {
    let home = home("built-in-chromium-running")?;
    let cache = home.join(".cache/chromium");
    write(&cache.join("blob"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Linux;

    assert_eq!(offered(&scan(&host), "chromium", "cache"), [delete(cache)]);

    // The kernel keeps 15 bytes of `chromium-browser`, the name some distributions ship.
    for name in ["chromium", "chromium-browse"] {
        host.processes = Some(vec![Process {
            name: String::from(name),
            command_line: String::new(),
        }]);

        assert_eq!(offered(&scan(&host), "chromium", "cache"), [], "{name}");
    }

    Ok(())
}

#[test]
fn mesa_offers_each_shader_cache_entry_alone() -> TestResult {
    let home = home("built-in-mesa")?;
    let cache = home.join(".cache");

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Linux;

    for (target, folder) in [
        ("cache", "mesa_shader_cache"),
        ("database", "mesa_shader_cache_db"),
        ("single-file", "mesa_shader_cache_sf"),
    ] {
        let entry = cache.join(folder).join("a1");
        write(&entry.join("blob"), "x")?;

        assert_eq!(offered(&scan(&host), "mesa", target), [delete(entry)]);
    }

    Ok(())
}

#[test]
fn kicad_offers_only_the_3d_model_cache_of_each_version() -> TestResult {
    let home = home("built-in-kicad")?;
    let kicad = home.join(".cache/kicad");
    write(&kicad.join("9.0/3d/model.3dc"), "x")?;
    write(&kicad.join("8.0/3d/model.3dc"), "x")?;

    // The rest of a version's folder holds downloaded add-on lists, which stay.
    write(&kicad.join("9.0/pcm/repository.json"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Linux;

    let mut models = offered(&scan(&host), "kicad", "models");
    models.sort_by_key(|action| format!("{action:?}"));
    assert_eq!(
        models,
        [delete(kicad.join("8.0/3d")), delete(kicad.join("9.0/3d"))]
    );

    host.processes = Some(vec![Process {
        name: String::from("pcbnew"),
        command_line: String::from("/usr/bin/pcbnew board.kicad_pcb"),
    }]);

    assert_eq!(offered(&scan(&host), "kicad", "models"), []);

    Ok(())
}

#[test]
fn kdenlive_offers_each_proxy_clip_unless_kdenlive_runs() -> TestResult {
    let home = home("built-in-kdenlive")?;
    let kdenlive = home.join(".cache/kdenlive");
    let clip = kdenlive.join("proxy/clip.mkv");
    write(&clip, "x")?;

    // Titles and LUTs share the folder and stay.
    write(&kdenlive.join("titles/title.kdenlivetitle"), "x")?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Linux;

    assert_eq!(offered(&scan(&host), "kdenlive", "proxy"), [delete(clip)]);

    host.processes = Some(vec![Process {
        name: String::from("kdenlive"),
        command_line: String::from("/usr/bin/kdenlive"),
    }]);

    assert_eq!(offered(&scan(&host), "kdenlive", "proxy"), []);

    Ok(())
}

#[test]
fn game_caches_are_offered_entry_by_entry_where_each_app_keeps_them() -> TestResult {
    // One home per folder, so each `detect` path has to find its app alone.
    for (entity, target, folder) in [
        ("dolphin-emu", "shaders", ".cache/dolphin-emu/Shaders"),
        ("dolphin-emu", "old-shaders", ".dolphin-emu/Cache/Shaders"),
        ("lutris", "shaders", ".cache/lutris/shaders"),
        ("lutris", "installer", ".cache/lutris/installer"),
        ("prismlauncher", "cache", ".local/share/PrismLauncher/cache"),
        (
            "prismlauncher",
            "flatpak-cache",
            ".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/cache",
        ),
        ("bottles", "temp", ".local/share/bottles/temp"),
        (
            "bottles",
            "flatpak-temp",
            ".var/app/com.usebottles.bottles/data/bottles/temp",
        ),
    ] {
        let home = home(&format!("built-in-linux-games-{entity}-{target}"))?;
        let entry = home.join(folder).join("a1");
        write(&entry.join("blob"), "x")?;

        let mut host = FakeHost::new(&home);
        host.operating_system = Os::Linux;

        assert_eq!(
            offered(&scan(&host), entity, target),
            [delete(entry)],
            "{entity}/{target}"
        );
    }

    Ok(())
}

#[test]
fn game_caches_stay_while_a_second_program_of_the_app_runs() -> TestResult {
    // The kernel keeps 15 bytes of `dolphin-emu-nogui`.
    for (entity, target, folder, name) in [
        (
            "bottles",
            "temp",
            ".local/share/bottles/temp",
            "bottles-cli",
        ),
        (
            "dolphin-emu",
            "shaders",
            ".cache/dolphin-emu/Shaders",
            "dolphin-emu-nog",
        ),
    ] {
        let home = home(&format!("built-in-linux-games-running-{entity}"))?;
        write(&home.join(folder).join("a1/blob"), "x")?;

        let mut host = FakeHost::new(&home);
        host.operating_system = Os::Linux;
        host.processes = Some(vec![Process {
            name: String::from(name),
            command_line: String::new(),
        }]);

        assert_eq!(offered(&scan(&host), entity, target), [], "{name}");
    }

    Ok(())
}

#[test]
fn shader_caches_stay_out_of_the_cache_tag() {
    // A weekly `purga clean --yes cache` would make every game stutter again.
    let definitions = definitions::built_in_definitions();

    for (id, expected) in [
        ("dolphin-emu", vec!["games"]),
        ("lutris", vec!["games"]),
        ("nvidia", vec!["nvidia", "gpu", "games"]),
    ] {
        let tags: Vec<&str> = definitions
            .iter()
            .filter(|definition| definition.id == id)
            .flat_map(|definition| definition.tags.iter().map(String::as_str))
            .collect();

        assert_eq!(tags, expected, "{id}");
    }
}

#[test]
fn game_caches_leave_what_sits_beside_them() -> TestResult {
    let home = home("built-in-linux-games-beside")?;
    let lutris = home.join(".cache/lutris");
    let prism = home.join(".local/share/PrismLauncher");

    write(&lutris.join("shaders/wine/blob"), "x")?;
    write(&prism.join("cache/FlamePacks/pack.zip"), "x")?;

    // Runtime lists of Lutris and the instances of Prism Launcher sit beside the caches.
    write(&lutris.join("versions.json"), "x")?;
    write(
        &prism.join("instances/pack/minecraft/saves/world/level.dat"),
        "x",
    )?;

    let mut host = FakeHost::new(&home);
    host.operating_system = Os::Linux;

    let report = scan(&host);

    assert_eq!(
        offered(&report, "lutris", "shaders"),
        [delete(lutris.join("shaders/wine"))]
    );

    assert_eq!(
        offered(&report, "prismlauncher", "cache"),
        [delete(prism.join("cache/FlamePacks"))]
    );

    host.processes = Some(vec![Process {
        name: String::from("prismlauncher"),
        command_line: String::from("/usr/bin/prismlauncher"),
    }]);

    assert_eq!(offered(&scan(&host), "prismlauncher", "cache"), []);

    host.processes = Some(vec![Process {
        name: String::from("python3"),
        command_line: String::from("/usr/bin/python3 /usr/bin/lutris"),
    }]);

    assert_eq!(offered(&scan(&host), "lutris", "shaders"), []);

    Ok(())
}

#[test]
fn mozilla_and_chromium_caches_are_offered_profile_by_profile_unless_the_app_runs() -> TestResult {
    for (entity, target, folder, process) in [
        (
            "brave",
            "cache",
            ".cache/BraveSoftware/Brave-Browser",
            "brave",
        ),
        (
            "brave",
            "beta-cache",
            ".cache/BraveSoftware/Brave-Browser-Beta",
            "brave",
        ),
        (
            "brave",
            "nightly-cache",
            ".cache/BraveSoftware/Brave-Browser-Nightly",
            "brave",
        ),
        (
            "brave",
            "dev-cache",
            ".cache/BraveSoftware/Brave-Browser-Dev",
            "brave",
        ),
        ("edge", "cache", ".cache/microsoft-edge", "msedge"),
        ("edge", "beta-cache", ".cache/microsoft-edge-beta", "msedge"),
        ("edge", "dev-cache", ".cache/microsoft-edge-dev", "msedge"),
        ("firefox", "cache", ".cache/mozilla/firefox", "firefox"),
        ("firefox", "cache", ".cache/mozilla/firefox", "firefox-esr"),
        (
            "firefox",
            "cache",
            ".cache/mozilla/firefox",
            ".firefox-wrappe",
        ),
        (
            "firefox",
            "cache",
            ".cache/mozilla/firefox",
            ".firefox-devedi",
        ),
        (
            "firefox",
            "cache",
            ".cache/mozilla/firefox",
            "firefox-devedit",
        ),
        ("thunderbird", "cache", ".cache/thunderbird", "thunderbird"),
        (
            "thunderbird",
            "cache",
            ".cache/thunderbird",
            ".thunderbird-wr",
        ),
    ] {
        let home = home(&format!("built-in-browser-{entity}-{target}-{process}"))?;
        let profile = home.join(folder).join("profile");
        write(&profile.join("cache2/blob"), "x")?;

        let mut host = FakeHost::new(&home);
        host.operating_system = Os::Linux;

        assert_eq!(
            offered(&scan(&host), entity, target),
            [delete(profile)],
            "{entity}/{target}"
        );

        host.processes = Some(vec![Process {
            name: String::from(process),
            command_line: String::new(),
        }]);

        assert_eq!(
            offered(&scan(&host), entity, target),
            [],
            "{entity}/{target}"
        );
    }

    Ok(())
}

#[test]
fn telegram_caches_are_offered_account_by_account_unless_telegram_runs() -> TestResult {
    for (target, tdata, folder, process) in [
        (
            "cache",
            ".local/share/TelegramDesktop/tdata",
            "cache",
            "Telegram",
        ),
        (
            "cache",
            ".local/share/TelegramDesktop/tdata",
            "cache",
            ".Telegram-wrapp",
        ),
        (
            "media-cache",
            ".local/share/TelegramDesktop/tdata",
            "media_cache",
            "telegram-deskto",
        ),
        (
            "flatpak-cache",
            ".var/app/org.telegram.desktop/data/TelegramDesktop/tdata",
            "cache",
            "Telegram",
        ),
        (
            "flatpak-media-cache",
            ".var/app/org.telegram.desktop/data/TelegramDesktop/tdata",
            "media_cache",
            "telegram-desktop",
        ),
    ] {
        let home = home(&format!("built-in-telegram-{target}"))?;
        let tdata = home.join(tdata);

        write(&tdata.join("user_data").join(folder).join("binlog"), "x")?;
        write(&tdata.join("user_data#2").join(folder).join("binlog"), "x")?;
        write(&tdata.join("D877F783D5D3EF8C/maps"), "x")?;
        write(&tdata.join("webview/cache/blob"), "x")?;

        let mut host = FakeHost::new(&home);
        host.operating_system = Os::Linux;

        let mut expected = vec![
            delete(tdata.join("user_data").join(folder)),
            delete(tdata.join("user_data#2").join(folder)),
        ];

        if folder == "cache" {
            expected.push(delete(tdata.join("webview/cache")));
        }

        assert_eq!(
            offered(&scan(&host), "telegram", target),
            expected,
            "{target}"
        );

        host.processes = Some(vec![Process {
            name: String::from(process),
            command_line: String::new(),
        }]);

        assert_eq!(offered(&scan(&host), "telegram", target), [], "{target}");
    }

    Ok(())
}

#[test]
fn unity_offers_its_package_cache_unless_the_editor_runs() -> TestResult {
    let home = home("built-in-unity")?;
    let local = home.join("AppData/Local");

    let mut linux = FakeHost::new(&home);
    linux.operating_system = Os::Linux;
    linux.env.insert(
        String::from("XDG_CACHE_HOME"),
        home.join("xdg-cache").display().to_string(),
    );

    let mut macos = FakeHost::new(&home);
    macos.operating_system = Os::Macos;

    let mut windows = FakeHost::new(&home);
    windows.operating_system = Os::Windows;
    windows
        .env
        .insert(String::from("LOCALAPPDATA"), local.display().to_string());

    for (mut host, target, upm) in [
        (linux, "linux-package-cache", home.join(".cache/Unity/upm")),
        (
            macos,
            "package-cache",
            home.join("Library/Caches/Unity/upm"),
        ),
        (
            windows,
            "windows-package-cache",
            local.join("Unity/cache/upm"),
        ),
    ] {
        write(&upm.join("db/data.mdb"), "x")?;
        write(&upm.join("git-lfs/object"), "x")?;

        let idle = scan(&host);

        assert_eq!(
            offered(&idle, "unity", target),
            [delete(upm.join("db")), delete(upm.join("git-lfs"))]
        );

        host.processes = Some(vec![Process {
            name: String::from("Unity"),
            command_line: String::from("Unity -projectPath game"),
        }]);

        let editing = scan(&host);

        assert_eq!(offered(&editing, "unity", target), []);
    }

    Ok(())
}

#[test]
fn chat_apps_and_the_editor_offer_their_chromium_caches_on_windows() -> TestResult {
    let home = home("built-in-electron-apps")?;
    let roaming = home.join("AppData/Roaming");

    let mut windows = FakeHost::new(&home);
    windows.operating_system = Os::Windows;
    windows
        .env
        .insert(String::from("APPDATA"), roaming.display().to_string());

    let apps = [
        ("discord", "discord", "Discord"),
        ("signal", "Signal", "Signal"),
        ("vscode", "Code", "Code"),
    ];

    let targets = [
        ("cache", "Cache"),
        ("code-cache", "Code Cache"),
        ("gpu-cache", "GPUCache"),
        ("compiled-code", "CachedData"),
    ];

    for (_, folder, _) in apps {
        for (_, cache) in targets {
            write(&roaming.join(folder).join(cache).join("data_0"), "x")?;
        }

        write(
            &roaming
                .join(folder)
                .join("Local Storage/leveldb/000003.log"),
            "x",
        )?;
    }

    let idle = scan(&windows);

    for (entity, folder, _) in apps {
        for (target, cache) in targets {
            let expected = if target == "compiled-code" && entity != "vscode" {
                Vec::new()
            } else {
                vec![delete(roaming.join(folder).join(cache))]
            };

            assert_eq!(
                offered(&idle, entity, target),
                expected,
                "{entity}/{target}"
            );
        }
    }

    for (entity, _, process) in apps {
        windows.processes = Some(vec![Process {
            name: process.to_lowercase(),
            command_line: format!(r"C:\Apps\{process}.exe"),
        }]);

        let running = scan(&windows);

        for (target, _) in targets {
            assert_eq!(offered(&running, entity, target), [], "{entity}/{target}");
        }
    }

    let mut linux = FakeHost::new(&home);
    linux.operating_system = Os::Linux;
    linux
        .env
        .insert(String::from("XDG_DATA_HOME"), roaming.display().to_string());

    let elsewhere = scan(&linux);

    for (entity, _, _) in apps {
        for (target, _) in targets {
            assert_eq!(offered(&elsewhere, entity, target), [], "{entity}/{target}");
        }
    }

    Ok(())
}
