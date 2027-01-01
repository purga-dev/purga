//! The built-in definitions against fixture homes laid out the way each tool
//! lays out its files.

mod common;

use std::path::Path;

use common::{FakeHost, TestResult, delete, home, write};
use purga_core::definitions::{self, Os};
use purga_core::detect::{self, ScanReport};
use purga_core::host::Process;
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

/// A definition with a case file in `tests/cases/` pins its own targets there.
fn has_case_file(id: &str) -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cases")
        .join(format!("{id}.yaml"))
        .exists()
}

/// `clean --yes` skips these, so a risk lowered by mistake runs on a timer.
#[test]
fn only_these_targets_are_unsafe_or_protected() {
    let catalog = definitions::load(definitions::built_in_sources(), &CommandPolicy::built_in());
    let mut held: Vec<String> = catalog
        .definitions
        .iter()
        .filter(|loaded| !has_case_file(&loaded.definition.id))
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
            "jetbrains/cache Unsafe",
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
        .filter(|definition| !has_case_file(&definition.id))
        .filter(|definition| !definition.tags.iter().any(|tag| tag == "cache"))
        .map(|definition| definition.id.as_str())
        .collect();

    untagged.sort_unstable();

    assert_eq!(
        untagged,
        [
            "apt",
            "claude-code",
            "coredump",
            "dolphin-emu",
            "journald",
            "lutris",
            "nix",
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
        .filter(|definition| !has_case_file(&definition.id))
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
            "Clean journalctl --vacuum-size=200M",
            "Clean nix-collect-garbage",
            "Query nix-store --gc --print-dead",
        ]
    );
}

const OWNERS: &[&str] = &[
    r#"bottles/temp Process("bottles")"#,
    r#"bottles/temp Process("bottles-cli")"#,
    r#"bottles/flatpak-temp Process("bottles")"#,
    r#"bottles/flatpak-temp Process("bottles-cli")"#,
    r#"brave/cache Process("brave")"#,
    r#"brave/beta-cache Process("brave")"#,
    r#"brave/nightly-cache Process("brave")"#,
    r#"brave/dev-cache Process("brave")"#,
    r#"chromium/cache Process("chromium")"#,
    r#"chromium/cache Process("chromium-browser")"#,
    r#"discover/cache Process("plasma-discover")"#,
    r#"dolphin-emu/shaders Process("dolphin-emu")"#,
    r#"dolphin-emu/shaders Process("dolphin-emu-nogui")"#,
    r#"dolphin-emu/old-shaders Process("dolphin-emu")"#,
    r#"dolphin-emu/old-shaders Process("dolphin-emu-nogui")"#,
    r#"edge/cache Process("msedge")"#,
    r#"edge/beta-cache Process("msedge")"#,
    r#"edge/dev-cache Process("msedge")"#,
    r#"firefox/cache Process("firefox")"#,
    r#"firefox/cache Process("firefox-bin")"#,
    r#"firefox/cache Process("firefox-esr")"#,
    r#"firefox/cache Process(".firefox-wrapped")"#,
    r#"firefox/cache Process(".firefox-devedition-wrapped")"#,
    r#"firefox/cache Process("firefox-devedition")"#,
    r#"google-chrome/cache Process("chrome")"#,
    r#"helm/cache Process("helm")"#,
    r#"jetbrains/cache Command("JetBrains")"#,
    r#"lutris/shaders Process("lutris")"#,
    r#"lutris/shaders Command("bin/lutris")"#,
    r#"lutris/installer Process("lutris")"#,
    r#"lutris/installer Command("bin/lutris")"#,
    r#"mise/cache Process("mise")"#,
    r#"nix/eval-cache Process("nix")"#,
    r#"node-gyp/cache Command("node-gyp")"#,
    r#"opencode/cache Process("opencode")"#,
    r#"pip/cache Process("pip")"#,
    r#"pip/cache Process("pip3")"#,
    r#"pip/cache Command("-m pip ")"#,
    r#"playwright-go/cache Command("ms-playwright-go")"#,
    r#"poetry/cache Process("poetry")"#,
    r#"prismlauncher/cache Process("prismlauncher")"#,
    r#"prismlauncher/flatpak-cache Process("prismlauncher")"#,
    r#"pyright/cache Command("pyright")"#,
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
    r#"vscode-cpptools/cache Process("cpptools")"#,
    r#"wine/add-ons Process("wineserver")"#,
    r#"wine/add-ons Process("wineserver32")"#,
    r#"wine/add-ons Process("wineserver64")"#,
    r#"winetricks/cache Process("winetricks")"#,
    r#"yarn/cache Command("yarn")"#,
    r#"zig/cache Process("zig")"#,
];

#[test]
fn only_these_owners_hold_a_target_back() {
    let owners: Vec<String> = definitions::built_in_definitions()
        .iter()
        .filter(|definition| !has_case_file(&definition.id))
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

    for (id, expected) in [("dolphin-emu", vec!["games"]), ("lutris", vec!["games"])] {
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
