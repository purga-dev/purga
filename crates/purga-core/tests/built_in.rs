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
    r#"discover/cache Process("plasma-discover")"#,
    r#"dolphin-emu/shaders Process("dolphin-emu")"#,
    r#"dolphin-emu/shaders Process("dolphin-emu-nogui")"#,
    r#"dolphin-emu/old-shaders Process("dolphin-emu")"#,
    r#"dolphin-emu/old-shaders Process("dolphin-emu-nogui")"#,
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
    r#"terraform/plugin-cache Process("terraform")"#,
    r#"terragrunt/global-cache Process("terragrunt")"#,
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
