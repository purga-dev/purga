//! The real host on the machine the tests run on; `cargo` is on `PATH`
//! wherever they run.

use std::path::PathBuf;

use purga_core::host::{Host, SCAN_TIMEOUT, SystemHost, ToolError};

fn host() -> SystemHost {
    SystemHost::new(PathBuf::from(env!("CARGO_TARGET_TMPDIR")))
}

fn argv(arguments: &[&str]) -> Vec<String> {
    arguments
        .iter()
        .map(|argument| (*argument).to_owned())
        .collect()
}

#[test]
fn runs_a_program_and_captures_its_output() {
    let output = host().run(&argv(&["cargo", "--version"]), SCAN_TIMEOUT);

    assert!(output.is_ok_and(|text| text.starts_with("cargo ")));
}

#[test]
fn reports_a_program_that_fails() {
    let output = host().run(&argv(&["cargo", "--no-such-flag"]), SCAN_TIMEOUT);

    assert!(matches!(output, Err(ToolError::Status(_))));
}

#[test]
fn reports_a_program_that_does_not_exist() {
    let output = host().run(&argv(&["purga-no-such-program"]), SCAN_TIMEOUT);

    assert!(matches!(output, Err(ToolError::Start(_))));
}

#[test]
fn refuses_an_empty_argv() {
    assert_eq!(host().run(&[], SCAN_TIMEOUT), Err(ToolError::Empty));
}

#[test]
fn reads_an_environment_variable() {
    assert_eq!(host().env("CARGO_PKG_NAME").as_deref(), Some("purga-core"));
}

#[test]
fn finds_a_program_on_path() {
    assert!(host().find_program("cargo").is_some());
    assert!(host().find_program("purga-no-such-program").is_none());
}

#[test]
fn lists_the_running_test_process() {
    let executable = std::env::current_exe().unwrap_or_default();
    let file_name = executable.file_name().unwrap_or_default().to_string_lossy();

    let processes = host().processes().unwrap_or_default();

    assert!(!file_name.is_empty());
    assert!(
        processes
            .iter()
            .any(|process| process.command_line.contains(file_name.as_ref())),
        "{processes:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn names_a_process_as_the_kernel_does() {
    let own = std::fs::read_to_string("/proc/self/comm").unwrap_or_default();

    let processes = host().processes().unwrap_or_default();

    assert!(
        processes
            .iter()
            .any(|process| process.name == own.trim_end())
    );
}

#[cfg(target_os = "linux")]
#[test]
fn lists_only_the_current_users_processes() {
    use std::os::unix::fs::MetadataExt;

    let owner = |path: &str| std::fs::metadata(path).ok().map(|metadata| metadata.uid());
    let processes = host().processes().unwrap_or_default();

    let lists_kernel_thread = processes.iter().any(|process| process.name == "kthreadd");

    assert!(owner("/proc/2") == owner("/proc/self") || !lists_kernel_thread);
}
