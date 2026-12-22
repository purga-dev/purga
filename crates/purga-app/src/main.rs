//! A GPUI window whose whole interface is a script, `main.js`: the script
//! draws it, and in this window reaches the machine only through the
//! library's `purga` module.
//! With arguments, the binary runs `gpui-shell`'s own commands instead, such
//! as `dev -d <folder>`, which reloads an edited interface on save, and
//! `check -d <folder>`.

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use gpui::{AnyView, App, Task, TitlebarOptions, Window, WindowOptions};
use gpui_shell::host::HostBrand;
use gpui_shell::{ShellRuntime, anyhow};
use purga_core::host::{self, SystemHost};
use purga_core::places;

fn main() -> ExitCode {
    let home = std::env::home_dir().unwrap_or_default();
    if !host::is_usable_home(&home) {
        let _ = writeln!(
            io::stderr(),
            "purga-app: the home directory `{}` must be an existing absolute folder below the filesystem root",
            home.display()
        );

        return ExitCode::FAILURE;
    }

    if let Some(problem) = places::folders_problem() {
        let _ = writeln!(
            io::stderr(),
            "purga-app: the built-in folders.yaml does not parse: {problem}"
        );

        return ExitCode::FAILURE;
    }

    if let Err(error) = gpui_shell::export_module(purga_app::module({
        let home = home.clone();

        move || SystemHost::new(home.clone())
    })) {
        let _ = writeln!(io::stderr(), "purga-app: {}", error.message());
        return ExitCode::FAILURE;
    }

    if std::env::args_os().nth(1).is_some() {
        let components = match gpui_shell::components::components() {
            Ok(components) => components,
            Err(error) => {
                let _ = writeln!(io::stderr(), "purga-app: {error:#}");
                return ExitCode::FAILURE;
            }
        };

        let brand = HostBrand::new("purga-app", env!("CARGO_PKG_VERSION"));
        gpui_shell::host::main_with_brand_and_components(brand, components);
        return ExitCode::SUCCESS;
    }

    let root = match purga_app::interface_root(&SystemHost::new(home)) {
        Ok(root) => root,
        Err(error) => {
            let _ = writeln!(
                io::stderr(),
                "purga-app: cannot write the interface: {error}"
            );

            return ExitCode::FAILURE;
        }
    };

    gpui_platform::application()
        .with_assets(gpui_shell::AppAssets::new(root.clone()))
        .run(move |cx| {
            let opening = open(&root, cx);
            cx.spawn(async move |cx| {
                if let Err(error) = opening.await {
                    let _ = writeln!(io::stderr(), "purga-app: {error:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });

    ExitCode::SUCCESS
}

/// Opens the window whose root view is the script in `root`; a window opens
/// on a later turn of the loop, so the result is a task.
fn open(root: &Path, cx: &mut App) -> Task<anyhow::Result<()>> {
    let components = match gpui_shell::components::components() {
        Ok(components) => components,
        Err(error) => return Task::ready(Err(error.into())),
    };

    // The catalog's opener roots the window at the `Root` its overlays look
    //  for, and takes the system title bar away for the script's `TitleBar`.
    //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/components/mod.rs
    let Some(open_window) = components.window_opener() else {
        return Task::ready(Err(anyhow::anyhow!(
            "the component catalog opens no window"
        )));
    };

    gpui_shell::init_with_components(cx, &components);
    let runtime = match ShellRuntime::new_with_components(cx, components) {
        Ok(runtime) => runtime,
        Err(error) => return Task::ready(Err(error)),
    };

    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("purga".into()),
            ..TitlebarOptions::default()
        }),
        ..WindowOptions::default()
    };

    let root = root.to_path_buf();
    let opening = open_window(
        cx,
        options,
        Box::new(move |window: &mut Window, cx: &mut App| -> AnyView {
            runtime.load(&root, window, cx).into()
        }),
    );

    cx.spawn(async move |_| opening.await.map(drop))
}
