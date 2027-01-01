//! What the built-in definitions without a case file may do.

use std::path::Path;

use purga_core::definitions;
use purga_core::model::Risk;
use purga_core::validator::CommandPolicy;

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
            "journald",
            "nix",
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
    r#"discover/cache Process("plasma-discover")"#,
    r#"helm/cache Process("helm")"#,
    r#"jetbrains/cache Command("JetBrains")"#,
    r#"mise/cache Process("mise")"#,
    r#"nix/eval-cache Process("nix")"#,
    r#"node-gyp/cache Command("node-gyp")"#,
    r#"opencode/cache Process("opencode")"#,
    r#"pip/cache Process("pip")"#,
    r#"pip/cache Process("pip3")"#,
    r#"pip/cache Command("-m pip ")"#,
    r#"playwright-go/cache Command("ms-playwright-go")"#,
    r#"poetry/cache Process("poetry")"#,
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
