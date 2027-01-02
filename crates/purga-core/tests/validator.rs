//! Adversarial suite for the validator.
//!
//! Every test uses the generic `home/user` anchor under a per-OS root; the
//! validator takes the home directory as an injected parameter precisely so
//! these tests are deterministic and machine-independent.

use std::path::{Path, PathBuf};

use purga_core::definitions;
use purga_core::model::Action;
use purga_core::places::Places;
use purga_core::validator::{CommandPolicy, CommandRole, PathPolicy, ValidationError, Validator};

#[cfg(unix)]
const ROOT: &str = "/";

#[cfg(windows)]
const ROOT: &str = r"C:\";

fn absolute(relative: &str) -> PathBuf {
    Path::new(ROOT).join(relative)
}

fn home(relative: &str) -> PathBuf {
    absolute("home/user").join(relative)
}

/// `purga`'s places as Linux puts them under the home.
fn places() -> Places {
    Places {
        config: home(".config/purga"),
        state: home(".local/state/purga"),
        denied: Vec::new(),
    }
}

fn paths() -> PathPolicy {
    PathPolicy::with_defaults(&home(""), &places())
}

fn commands() -> CommandPolicy {
    CommandPolicy::built_in()
}

fn clean(parts: &[&str]) -> Result<(), ValidationError> {
    commands().check(CommandRole::Clean, &argv(parts))
}

fn query(parts: &[&str]) -> Result<(), ValidationError> {
    commands().check(CommandRole::Query, &argv(parts))
}

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

// --- Path policy: what must be allowed -----------------------------------

#[test]
fn allows_cache_contents() {
    assert!(paths().check(&home(".cache/pip/wheels")).is_ok());
}

// --- Path policy: system paths --------------------------------------------

#[test]
fn denies_root() {
    assert!(matches!(
        paths().check(Path::new(ROOT)),
        Err(ValidationError::DeniedPath { .. })
    ));
}

#[test]
#[should_panic(expected = "below the filesystem root")]
fn refuses_a_home_that_is_the_filesystem_root() {
    PathPolicy::with_defaults(Path::new(ROOT), &places());
}

#[test]
fn denies_other_users_home() {
    assert!(matches!(
        paths().check(&absolute("home/mallory/.cache")),
        Err(ValidationError::DeniedPath { .. })
    ));
}

// --- Path policy: sensitive dotdirs inside home ----------------------------

#[test]
fn denies_credentials_and_configuration_on_every_system() {
    let stores = [
        ".ssh/id_ed25519",
        ".ssh/",
        ".gnupg/private-keys-v1.d",
        ".config/anything",
        ".aws/credentials",
        ".kube/config",
        ".docker/config.json",
        ".cargo/credentials",
        ".cargo/credentials.toml",
        ".npmrc",
        ".pypirc",
        ".terraform.d/credentials.tfrc.json",
        ".vault-token",
        ".cache/huggingface/token",
        ".local/share/kwalletd/kdewallet.kwl",
        ".password-store/mail.gpg",
        ".pki/nssdb",
        ".local/share/keyrings/login.keyring",
        ".netrc",
        ".git-credentials",
        ".mozilla/firefox/default/logins.json",
        "Library/Keychains/login.keychain-db",
        "Library/Preferences/com.apple.finder.plist",
        "Library/Application Support/Firefox/Profiles/default/key4.db",
        "AppData/Roaming/Microsoft/Credentials/store",
        "AppData/Local/Microsoft/Credentials/store",
        "AppData/Roaming/Microsoft/Protect/key",
        "AppData/Roaming/Mozilla/Firefox/Profiles/default/key4.db",
    ];

    let allowed: Vec<&str> = stores
        .into_iter()
        .filter(|store| {
            !matches!(
                paths().check(&home(store)),
                Err(ValidationError::DeniedPath { .. })
            )
        })
        .collect();

    assert!(allowed.is_empty(), "not denied: {allowed:?}");
}

#[test]
fn denies_a_folder_holding_a_denied_path() {
    for folder in [
        ".cache",
        ".local",
        ".local/state",
        "Library",
        "AppData",
        "AppData/Local",
    ] {
        assert!(
            matches!(
                paths().check(&home(folder)),
                Err(ValidationError::DeniedPath { .. })
            ),
            "{folder}"
        );
    }
}

#[test]
fn denies_a_credential_store_in_another_case_where_disks_ignore_case() {
    let ignores_case = cfg!(any(target_os = "macos", windows));

    for path in [
        "library/keychains/login.keychain-db",
        "LIBRARY",
        "appdata/roaming/microsoft/credentials/store",
        ".SSH/id_ed25519",
        ".ſsh/id_ed25519",
        "appdata/roaming/microsoft/credentıals",
    ] {
        let denied = matches!(
            paths().check(&home(path)),
            Err(ValidationError::DeniedPath { .. })
        );

        assert_eq!(denied, ignores_case, "{path}");
    }

    assert!(
        paths().check(&absolute("HOME/USER/.cache/thing")).is_err(),
        "the home matches only in its own case"
    );
}

#[test]
fn a_denied_folder_matches_both_forms_of_sharp_s_on_case_insensitive_systems() {
    let moved = Places {
        denied: vec![home("Straße")],
        ..places()
    };
    let policy = PathPolicy::with_defaults(&home(""), &moved);

    for spelling in ["STRAẞE", "STRASSE"] {
        let denied = matches!(
            policy.check(&home(spelling).join("private")),
            Err(ValidationError::DeniedPath { .. })
        );
        assert_eq!(
            denied,
            cfg!(any(target_os = "macos", windows)),
            "{spelling}"
        );
    }

    assert!(policy.check(&home("STRASSEN/private")).is_ok());
}

#[test]
fn allows_sibling_of_sensitive_dir() {
    // Component-wise prefix matching: `.sshx` must not be caught by the
    //  `.ssh` deny rule.
    assert!(paths().check(&home(".sshx/scratch")).is_ok());
}

// --- Path policy: anchors themselves ---------------------------------------

#[test]
fn denies_home_itself() {
    assert!(matches!(
        paths().check(&home("")),
        Err(ValidationError::AnchorItself(_))
    ));
}

// --- Path policy: the operations log outlives cleanup ----------------------

#[test]
fn denies_purga_state_dir() {
    assert!(matches!(
        paths().check(&home(".local/state/purga")),
        Err(ValidationError::DeniedPath { .. })
    ));
}

#[test]
fn denies_operations_log() {
    assert!(matches!(
        paths().check(&home(".local/state/purga/operations.log")),
        Err(ValidationError::DeniedPath { .. })
    ));
}

#[test]
fn purgas_own_places_and_the_xdg_config_are_protected_wherever_they_are() {
    let moved = Places {
        config: home("own-config"),
        state: home("own-state"),
        denied: vec![home("dotfiles/config")],
    };

    let policy = PathPolicy::with_defaults(&home(""), &moved);

    assert!(matches!(
        policy.check(&home("own-config/config.yaml")),
        Err(ValidationError::DeniedPath { .. })
    ));

    assert!(matches!(
        policy.check(&home("own-state/operations.log")),
        Err(ValidationError::DeniedPath { .. })
    ));

    assert!(matches!(
        policy.check(&home("dotfiles/config/app/settings.toml")),
        Err(ValidationError::DeniedPath { .. })
    ));
}

// --- Path policy: malformed and hostile inputs -----------------------------

#[test]
fn denies_empty_path() {
    assert_eq!(
        paths().check(Path::new("")),
        Err(ValidationError::EmptyPath)
    );
}

#[test]
fn denies_relative_path() {
    assert!(matches!(
        paths().check(Path::new("code/app/target")),
        Err(ValidationError::NotAbsolute(_))
    ));
}

#[test]
fn denies_parent_traversal_out_of_allowed_dir() {
    assert!(matches!(
        paths().check(&home(".cache/../.ssh/id_ed25519")),
        Err(ValidationError::ParentTraversal(_))
    ));
}

#[test]
fn denies_trailing_parent_component() {
    assert!(matches!(
        paths().check(&home(".cache/..")),
        Err(ValidationError::ParentTraversal(_))
    ));
}

#[test]
fn allows_double_dot_inside_filename() {
    // `foo..bar` is a literal filename, not traversal.
    assert!(paths().check(&home(".cache/foo..bar")).is_ok());
}

#[test]
fn denies_nul_byte() {
    let hostile = home(".cache/a\0b");
    assert_eq!(paths().check(&hostile), Err(ValidationError::NulByte));
}

// --- Command policy: exactly the built-in commands, each in its role -------

#[test]
fn allows_each_built_in_command_in_its_role() {
    for definition in definitions::built_in_definitions() {
        for target in &definition.targets {
            for command in target.commands() {
                let filled = definitions::fill_item(command.argv, "name");
                assert_eq!(
                    commands().check(command.role, &filled),
                    Ok(()),
                    "{command:?}"
                );
            }
        }
    }
}

#[test]
fn denies_a_query_as_a_clean_and_a_clean_as_a_query() {
    assert_eq!(
        query(&["docker", "system", "prune", "--all", "--force"]),
        Err(ValidationError::CommandNotAllowed(String::from(
            "docker system prune --all --force"
        )))
    );

    assert!(matches!(
        clean(&["flatpak", "list", "--app", "--columns=application"]),
        Err(ValidationError::CommandNotAllowed(_))
    ));
}

#[test]
fn denies_any_change_to_a_built_in_command() {
    for refused in [
        &["rm", "-rf", "/home/user/.cache"][..],
        &["docker", "run", "--rm", "alpine"],
        &["docker", "volume", "prune", "--force"],
        &["docker", "system", "prune", "--all", "--force", "--volumes"],
        &["docker", "system", "prune", "--all"],
        &["nix-collect-garbage", "-d"],
        &["apt-get", "autoremove", "--purge"],
        &["go", "clean", "-modcache"],
        &["uv", "cache", "clean", "extra"],
        &["flatpak", "uninstall", "org.example.App"],
        &["journalctl", "--vacuum-size=1K"],
        &["nix-store", "--delete", "/nix/store/x"],
    ] {
        assert!(
            matches!(clean(refused), Err(ValidationError::CommandNotAllowed(_))),
            "{refused:?}"
        );
    }

    for refused in [
        &["nix-store", "--gc"][..],
        &["nix-store", "--gc", "--print-dead", "--max-freed", "1"],
        &["go", "env", "-w", "GOFLAGS=-x"],
    ] {
        assert!(
            matches!(query(refused), Err(ValidationError::CommandNotAllowed(_))),
            "{refused:?}"
        );
    }
}

#[test]
fn denies_a_flag_or_nothing_in_place_of_the_item() {
    for item in ["--force", "-f", ""] {
        assert!(
            matches!(
                clean(&["docker", "volume", "rm", item]),
                Err(ValidationError::CommandNotAllowed(_))
            ),
            "{item:?}"
        );
    }
}

#[test]
fn denies_absolute_program_path() {
    assert!(matches!(
        clean(&["/tmp/docker", "system", "prune", "--all", "--force"]),
        Err(ValidationError::ProgramWithPath(_))
    ));
}

#[test]
fn denies_empty_command() {
    assert_eq!(clean(&[]), Err(ValidationError::EmptyCommand));
}

// --- Command policy: shell metacharacters and traversal ---------------------

#[test]
fn denies_shell_syntax_in_an_item() {
    for item in [
        "vol; rm -rf /",
        "vol && reboot",
        "a|b",
        "$(curl evil)",
        "`id`",
        "vol\nrm -rf /",
    ] {
        assert_eq!(
            clean(&["docker", "volume", "rm", item]),
            Err(ValidationError::ForbiddenCharacter(item.to_owned())),
        );
    }
}

#[test]
fn denies_argument_path_traversal() {
    for item in ["../../etc/passwd", r"..\..\etc"] {
        assert_eq!(
            clean(&["docker", "volume", "rm", item]),
            Err(ValidationError::ArgumentTraversal(item.to_owned())),
        );
    }
}

// --- Combined validator over actions ----------------------------------------

#[test]
fn action_run_tool_goes_through_command_policy() {
    let validator = Validator::with_defaults(&home(""), &places());
    assert!(
        validator
            .check_action(&Action::RunTool {
                argv: argv(&["uv", "cache", "clean"]),
            })
            .is_ok()
    );

    assert!(
        validator
            .check_action(&Action::RunTool {
                argv: argv(&["rm", "-rf", "/"])
            })
            .is_err()
    );
}

// --- Selection contract: strictness of the wire format -----------------------

#[test]
fn selection_rejects_unknown_fields() {
    let hostile = r#"{
        "schema": 1,
        "items": [],
        "protected_overrides": [],
        "also_delete": ["/home/user"]
    }"#;

    assert!(serde_json::from_str::<purga_core::model::Selection>(hostile).is_err());
}

// --- Elevated actions: `sudo` deletes only in the compiled-in directories ---

#[cfg(unix)]
fn core_dump(name: &str) -> PathBuf {
    Path::new("/var/lib/systemd/coredump").join(name)
}

#[cfg(unix)]
fn elevated(action: &Action) -> Result<(), ValidationError> {
    Validator::with_defaults(&home(""), &places()).check_elevated(action)
}

#[cfg(unix)]
#[test]
fn allows_elevated_delete_of_a_core_dump() {
    let path = core_dump("core.app.1000.zst");

    assert_eq!(elevated(&Action::Delete { path }), Ok(()));
}

#[cfg(unix)]
#[test]
fn denies_user_delete_of_a_core_dump() {
    let path = core_dump("core.app.1000.zst");

    let validator = Validator::with_defaults(&home(""), &places());

    assert!(matches!(
        validator.check_action(&Action::Delete { path }),
        Err(ValidationError::DeniedPath { .. })
    ));
}

#[cfg(unix)]
#[test]
fn denies_elevated_delete_under_home() {
    let path = home(".cache/pip");

    assert!(matches!(
        elevated(&Action::Delete { path }),
        Err(ValidationError::DeniedPath { .. })
    ));
}

#[cfg(unix)]
#[test]
fn denies_elevated_delete_of_the_dump_directory_itself() {
    let path = core_dump("");

    assert!(matches!(
        elevated(&Action::Delete { path }),
        Err(ValidationError::AnchorItself(_))
    ));
}

#[cfg(unix)]
#[test]
fn denies_elevated_delete_climbing_out_of_the_dump_directory() {
    let path = core_dump("../../../../etc/shadow");

    assert!(matches!(
        elevated(&Action::Delete { path }),
        Err(ValidationError::ParentTraversal(_))
    ));
}

#[test]
fn checks_an_elevated_tool_against_the_allowed_commands() {
    let validator = Validator::with_defaults(&home(""), &places());

    assert!(
        validator
            .check_elevated(&Action::RunTool {
                argv: argv(&["journalctl", "--vacuum-size=200M"])
            })
            .is_ok()
    );

    assert!(
        validator
            .check_elevated(&Action::RunTool {
                argv: argv(&["rm", "-rf", "/"])
            })
            .is_err()
    );

    assert_eq!(
        validator.check_elevated(&Action::RunTool {
            argv: argv(&["docker", "system", "prune", "--all", "--force"])
        }),
        Err(ValidationError::ElevationNotAllowed(String::from(
            "docker system prune --all --force"
        )))
    );
}

#[test]
fn the_safety_file_lists_paths_under_home_and_one_sudo_folder() {
    let safety: serde_json::Value =
        serde_saphyr::from_str(include_str!("../safety.yaml")).unwrap_or_default();

    assert_eq!(
        safety.get("elevated_allowed"),
        Some(&serde_json::json!(["/var/lib/systemd/coredump"]))
    );

    assert_eq!(
        safety.pointer("/elevation/validate"),
        Some(&serde_json::json!(["sudo", "--validate"]))
    );

    let denied = safety
        .get("denied_in_home")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();

    for path in &denied {
        let path = path.as_str().unwrap_or_default();
        assert!(
            !path.starts_with(['/', '~']),
            "`{path}` is not relative to home"
        );
    }
}
