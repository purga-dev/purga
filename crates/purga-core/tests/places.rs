//! Where `purga` keeps its own files: the system's place by default, an XDG
//! variable over it, a `PURGA_*` variable over both.

mod common;

use std::path::Path;

use common::{FakeHost, TestResult, home};
use purga_core::definitions::Os;
use purga_core::places::Places;

fn host_on(home: &Path, operating_system: Os, env: &[(&str, &Path)]) -> FakeHost {
    let mut host = FakeHost::new(home);
    host.operating_system = operating_system;
    for (variable, value) in env {
        host.env
            .insert((*variable).to_owned(), value.display().to_string());
    }

    host
}

#[test]
fn each_system_has_its_own_place() -> TestResult {
    let home = home("places-defaults")?;
    let app_data = home.join("app-data");
    let local_app_data = home.join("local-app-data");
    let windows_env = [
        ("APPDATA", app_data.as_path()),
        ("LOCALAPPDATA", local_app_data.as_path()),
    ];

    assert_eq!(
        Places::for_host(&host_on(&home, Os::Linux, &[])),
        Places {
            config: home.join(".config").join("purga"),
            state: home.join(".local").join("state").join("purga"),
            xdg_config: None,
        }
    );

    assert_eq!(
        Places::for_host(&host_on(&home, Os::Macos, &[])),
        Places {
            config: home.join(".config").join("purga"),
            state: home
                .join("Library")
                .join("Application Support")
                .join("purga"),
            xdg_config: None,
        }
    );

    assert_eq!(
        Places::for_host(&host_on(&home, Os::Windows, &windows_env)),
        Places {
            config: app_data.join("purga"),
            state: local_app_data.join("purga"),
            xdg_config: None,
        }
    );

    Ok(())
}

#[test]
fn windows_without_its_variables_uses_the_home_app_data() -> TestResult {
    let home = home("places-windows-bare")?;

    assert_eq!(
        Places::for_host(&host_on(&home, Os::Windows, &[])),
        Places {
            config: home.join("AppData").join("Roaming").join("purga"),
            state: home.join("AppData").join("Local").join("purga"),
            xdg_config: None,
        }
    );

    Ok(())
}

#[test]
fn xdg_variables_move_both_on_every_system() -> TestResult {
    let home = home("places-xdg")?;
    let config = home.join("xdg-config");
    let state = home.join("xdg-state");
    let env = [
        ("XDG_CONFIG_HOME", config.as_path()),
        ("XDG_STATE_HOME", state.as_path()),
        ("APPDATA", home.as_path()),
        ("LOCALAPPDATA", home.as_path()),
    ];

    for operating_system in [Os::Linux, Os::Macos, Os::Windows] {
        assert_eq!(
            Places::for_host(&host_on(&home, operating_system, &env)),
            Places {
                config: config.join("purga"),
                state: state.join("purga"),
                xdg_config: Some(config.clone()),
            },
            "{operating_system:?}"
        );
    }

    Ok(())
}

#[test]
fn purga_variables_win_over_xdg() -> TestResult {
    let home = home("places-purga")?;
    let config = home.join("own-config");
    let state = home.join("own-state");
    let env = [
        ("PURGA_CONFIG_DIR", config.as_path()),
        ("PURGA_STATE_DIR", state.as_path()),
        ("XDG_CONFIG_HOME", home.as_path()),
        ("XDG_STATE_HOME", home.as_path()),
    ];

    assert_eq!(
        Places::for_host(&host_on(&home, Os::Linux, &env)),
        Places {
            config,
            state,
            xdg_config: Some(home.clone()),
        }
    );

    Ok(())
}

#[test]
fn a_relative_variable_is_ignored() -> TestResult {
    let home = home("places-relative")?;
    let relative = Path::new("relative");
    let env = [
        ("PURGA_CONFIG_DIR", relative),
        ("PURGA_STATE_DIR", relative),
        ("XDG_CONFIG_HOME", relative),
        ("XDG_STATE_HOME", relative),
    ];

    assert_eq!(
        Places::for_host(&host_on(&home, Os::Linux, &env)),
        Places::for_host(&host_on(&home, Os::Linux, &[]))
    );

    Ok(())
}
