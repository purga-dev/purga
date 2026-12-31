//! Screenshots of the bundled `main.js` in each state, drawn by a real GPU
//! renderer with no window on screen, so its looks can be judged from PNGs.
//! It needs a Vulkan driver (`mesa-vulkan-drivers` gives a software one), so
//! it runs only by name: `cargo test -p purga-app --test shots -- --ignored`.
//! The PNGs land in `shots/` under the cargo target's test directory.

#![cfg(target_os = "linux")]

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use common::{FakeHost, Sample, TestResult, home, write, yaml_list};
use gpui::{
    AnyWindowHandle, AppContext, Entity, HeadlessAppContext, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement, Pixels, PlatformInput, Point, Size, Styled, point,
    px, size,
};
use gpui_shell::ScriptView;
use purga_core::host::{Process, ToolError};

const WIDTHS: [f32; 3] = [360., 480., 960.];

const HEIGHT: f32 = 720.;

/// Tall enough for every row and every open fold, so no shot has to scroll.
const TALL: f32 = 1600.;

/// A usage command the built-in definitions run, which a user definition may reuse.
const TOOL_USAGE: [&str; 5] = ["docker", "system", "df", "--format", "json"];

/// A clean the built-in definitions run, which fails here.
const FAILING_CLEAN: [&str; 3] = ["go", "clean", "-cache"];

struct Root(Option<Entity<ScriptView>>);

impl gpui::Render for Root {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div().size_full().children(self.0.clone())
    }
}

/// One window over a fake home, and the folder its PNGs go to.
struct Shooter {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    view: Entity<ScriptView>,
    folder: PathBuf,
    width: f32,
}

impl Shooter {
    fn open(home: &Path, width: f32, height: f32) -> Result<Self, Box<dyn std::error::Error>> {
        let interface = home.join("interface");
        write(&interface.join("main.js"), include_str!("../app/main.js"))?;

        let fake_home = home.to_path_buf();
        gpui_shell::clear_exported_modules();
        gpui_shell::export_module(purga_app::module(move || host(&fake_home)))
            .map_err(|error| error.message().to_owned())?;

        let mut cx = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );

        cx.update(gpui_shell::components::init);
        let runtime = gpui_shell::components::new_isolated_runtime()?;
        let loaded = runtime.load_application(&interface, "main.js")?;

        let mounted = Rc::new(RefCell::new(None));
        let capture = mounted.clone();
        let window = cx.open_window(size(px(width), px(height)), move |window, cx| {
            let view = runtime.mount_application(&loaded, window, cx);
            let root = Root(view.as_ref().ok().cloned());
            *capture.borrow_mut() = Some(view);

            cx.new(|_| root)
        })?;

        let view = mounted.borrow_mut().take().ok_or("no window")??;
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shots");
        std::fs::create_dir_all(&folder)?;

        Ok(Self {
            cx,
            window: window.into(),
            view,
            folder,
            width,
        })
    }

    /// The element tree as text, after every pending task ran.
    fn tree(&mut self) -> Result<String, Box<dyn std::error::Error>> {
        self.cx.run_until_parked();

        self.peek()
    }

    /// The element tree as text, before pending tasks run.
    fn peek(&mut self) -> Result<String, Box<dyn std::error::Error>> {
        let view = self.view.clone();
        let tree = self.cx.update_window(self.window, |_, window, cx| {
            window.draw(cx).clear(cx);

            let view = view.read(cx);
            assert_eq!(view.build_error(), None);

            view.snapshot()
                .map(|snapshot| snapshot.debug_tree())
                .unwrap_or_default()
        })?;

        Ok(tree)
    }

    /// Draws the window as it is now, before pending tasks run, to `<name>-<width>.png`.
    fn shoot(&mut self, name: &str) -> TestResult {
        let image = self.cx.update_window(self.window, |_, window, cx| {
            window.draw(cx).clear(cx);

            window.render_to_image()
        })??;

        let path = self.folder.join(format!("{name}-{}.png", self.width));
        image.save(&path)?;

        Ok(())
    }

    fn click(&mut self, position: Point<Pixels>) -> TestResult {
        self.cx.update_window(self.window, |_, window, cx| {
            let press = MouseDownEvent {
                position,
                modifiers: Modifiers::default(),
                button: MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            };

            window.dispatch_event(PlatformInput::MouseDown(press), cx);

            let release = MouseUpEvent {
                position,
                modifiers: Modifiers::default(),
                button: MouseButton::Left,
                click_count: 1,
            };

            window.dispatch_event(PlatformInput::MouseUp(release), cx);
        })?;

        Ok(())
    }

    fn viewport(&mut self) -> Result<Size<Pixels>, Box<dyn std::error::Error>> {
        Ok(self
            .cx
            .update_window(self.window, |_, window, _| window.viewport_size())?)
    }

    /// Presses down the right of the list, where the sizes are, until
    /// `wanted` rows are checked, pressing again any press that unchecked one.
    fn check_rows(&mut self, wanted: usize) -> TestResult {
        let bottom = self.viewport()?.height - px(80.);
        let mut checked = checked_rows(&self.tree()?);

        for top in (40_u16..).step_by(4).map(|top| px(f32::from(top))) {
            if checked >= wanted || top > bottom {
                break;
            }

            let spot = point(px(self.width - 60.), top);
            self.click(spot)?;

            let now = checked_rows(&self.tree()?);
            if now < checked {
                self.click(spot)?;
            }

            checked = checked_rows(&self.tree()?);
        }

        if checked < wanted {
            return Err(format!("only {checked} rows checked:\n{}", self.tree()?).into());
        }

        Ok(())
    }

    /// Presses down the left edge of the list, where each fold's caption
    /// starts, until every one of `lines` shows; a press that checks a row or
    /// closes a fold opened before is pressed again.
    fn open_folds(&mut self, lines: &[&str]) -> TestResult {
        let shown = |tree: &str| lines.iter().filter(|line| tree.contains(**line)).count();
        let bottom = self.viewport()?.height - px(80.);

        for top in (40_u16..)
            .step_by(4)
            .map(|top| px(f32::from(top)))
            .take_while(|top| *top < bottom)
        {
            let before = self.tree()?;
            let spot = point(px(40.), top);
            self.click(spot)?;

            let tree = self.tree()?;
            if shown(&tree) == lines.len() {
                return Ok(());
            }

            if checked_rows(&tree) != checked_rows(&before) || shown(&tree) < shown(&before) {
                self.click(spot)?;
            }
        }

        Err(format!("no fold opens {lines:?}:\n{}", self.tree()?).into())
    }

    /// Presses along the bottom of the window until the screen shows
    /// `shown`, right to left, or left to right when `from_left`.
    fn press_until(&mut self, shown: &str, from_left: bool) -> TestResult {
        let viewport = self.viewport()?;
        let step = if from_left { px(6.) } else { px(-6.) };

        let start = if from_left {
            px(20.)
        } else {
            viewport.width - px(20.)
        };

        let spot = point(start, viewport.height - px(38.));
        if self.press_along(spot, step, shown)? {
            return Ok(());
        }

        Err(format!("no press shows `{shown}`:\n{}", self.tree()?).into())
    }

    /// Presses from `spot` in steps of `step` until the screen shows `shown`,
    /// or the press leaves the window.
    fn press_along(
        &mut self,
        mut spot: Point<Pixels>,
        step: Pixels,
        shown: &str,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let width = self.viewport()?.width;
        while spot.x > px(0.) && spot.x < width {
            self.click(spot)?;

            if self.peek()?.contains("Cleaning") {
                self.shoot("5-cleaning")?;
            }

            if self.tree()?.contains(shown) {
                return Ok(true);
            }

            spot.x += step;
        }

        Ok(false)
    }
}

fn host(home: &Path) -> FakeHost {
    let mut host = FakeHost::new(home)
        .with_tool(&TOOL_USAGE, Ok(r#"{"Reclaimable":"734.003MB"}"#))
        .with_tool(
            &FAILING_CLEAN,
            Err(ToolError::Status(String::from("exit status: 1"))),
        );

    host.processes = Some(vec![Process {
        name: String::from("holder"),
        command_line: String::from("holder"),
    }]);

    host
}

/// A definition of `kind` whose target is `label`: the shared fixture writes
/// every one as a toolchain with one label.
fn definition(home: &Path, kind: &str, label: &str, sample: &Sample) -> TestResult {
    let yaml = sample
        .yaml()
        .replacen("kind: toolchain", &format!("kind: {kind}"), 1)
        .replacen("label: Sample cache", &format!("label: {label}"), 1);

    write(
        &home
            .join(".config/purga/definitions")
            .join(format!("{}.yaml", sample.id)),
        &yaml,
    )
}

/// One entity of each kind with a row a user can clean, a terminal-only row
/// of each reason, a held-back target and a broken file, with sizes from
/// kilobytes to megabytes.
fn definitions(home: &Path) -> TestResult {
    definition(
        home,
        "application",
        "Photo previews",
        &Sample {
            id: "photos",
            name: "Photo Editor",
            description: "Previews the editor draws again when a photo opens.",
            select: r#"{ children: { dir: "{cache}/photos" } }"#,
            ..Sample::default()
        },
    )?;

    definition(
        home,
        "application",
        "Downloaded installers",
        &Sample {
            id: "launcher",
            name: "Game Launcher",
            description: "Downloaded installers, kept after the game is installed.",
            risk: "risky",
            select: r#"{ path: "{cache}/launcher" }"#,
            ..Sample::default()
        },
    )?;

    definition(
        home,
        "service",
        "Unused images",
        &Sample {
            id: "engine",
            name: "Container Engine",
            description: "Images and build layers no container uses.",
            risk: "unsafe",
            select: "none",
            clean: "{ run_tool: [docker, system, prune, --all, --force] }",
            extra: &format!(
                "    estimate:\n      tool_sizes:\n        tool: {}\n        size: Reclaimable\n",
                yaml_list(&TOOL_USAGE)
            ),
            ..Sample::default()
        },
    )?;

    definition(
        home,
        "service",
        "Sync cache",
        &Sample {
            id: "sync",
            name: "Sync Service",
            description: "Copies the sync service fetches again.",
            select: "none",
            clean: &format!("{{ run_tool: {} }}", yaml_list(&FAILING_CLEAN)),
            ..Sample::default()
        },
    )?;

    definition(
        home,
        "toolchain",
        "Package cache",
        &Sample {
            id: "builds",
            name: "Build Tool",
            description: "Packages the build tool downloads again when needed.",
            select: r#"{ path: "{cache}/builds" }"#,
            ..Sample::default()
        },
    )?;

    definition(
        home,
        "toolchain",
        "Package cache",
        &Sample {
            id: "busy",
            name: "Package Manager",
            select: r#"{ path: "{cache}/busy" }"#,
            extra: "    owners:\n      - command: holder\n",
            ..Sample::default()
        },
    )?;

    system_definitions(home)?;

    write(
        &home.join(".config/purga/definitions/broken.yaml"),
        "schema: 1\n",
    )?;

    files(home)
}

fn system_definitions(home: &Path) -> TestResult {
    definition(
        home,
        "system",
        "Old journal files",
        &Sample {
            id: "logs",
            name: "System Logs",
            description: "Old journal files of the system log.",
            elevate: true,
            select: "none",
            clean: "{ run_tool: [apt-get, clean] }",
            ..Sample::default()
        },
    )?;

    definition(
        home,
        "system",
        "Thumbnails",
        &Sample {
            id: "thumbnails",
            name: "Thumbnails",
            description: "Small pictures of files, drawn again when a folder opens.",
            select: r#"{ path: "{cache}/thumbnails" }"#,
            ..Sample::default()
        },
    )?;

    definition(
        home,
        "system",
        "Trash",
        &Sample {
            id: "trash",
            name: "Trash",
            description: "Files moved to the trash.",
            risk: "unsafe",
            select: r#"{ path: "{data}/Trash" }"#,
            ..Sample::default()
        },
    )
}

/// The files the definitions find, from one to twelve megabytes, the photo
/// previews in five folders so the question folds two of them.
fn files(home: &Path) -> TestResult {
    let megabyte = "x".repeat(1 << 20);
    for (file, megabytes) in [
        (".cache/photos/one/blob", 3),
        (".cache/photos/two/blob", 1),
        (".cache/photos/three/blob", 1),
        (".cache/photos/four/blob", 1),
        (".cache/photos/five/blob", 1),
        (".cache/thumbnails/blob", 1),
        (".cache/launcher/setup", 12),
        (".cache/builds/package", 7),
        (".cache/busy/package", 2),
        (".local/share/Trash/old", 5),
    ] {
        write(&home.join(file), &megabyte.repeat(megabytes))?;
    }

    Ok(())
}

/// Every state the window shows once a scan found rows: the scan running, the
/// rows, three of them checked, the question, the clean running, the result
/// with a row that failed; then, in a window tall enough to need no scroll,
/// every fold open, in the list and in the question.
fn rows(width: f32) -> TestResult {
    let home = home(&format!("shots_rows_{width}"))?;
    definitions(&home)?;
    let mut shooter = Shooter::open(&home, width, HEIGHT)?;

    shooter.shoot("1-scanning")?;
    shooter.tree()?;
    shooter.shoot("2-rows")?;

    shooter.check_rows(3)?;
    shooter.shoot("3-checked")?;

    shooter.press_until("for good", false)?;
    shooter.shoot("4-question")?;

    shooter.press_until("Freed", true)?;
    shooter.shoot("6-cleaned")?;

    let home = common::home(&format!("shots_folds_{width}"))?;
    definitions(&home)?;

    let mut shooter = Shooter::open(&home, width, TALL)?;
    shooter.tree()?;

    shooter.open_folds(&[
        "broken.yaml: cannot parse",
        "Container Engine: Unused images",
        "Package Manager: Package cache",
    ])?;

    shooter.shoot("2-folds-open")?;

    shooter.check_rows(3)?;
    shooter.press_until("for good", false)?;
    shooter.open_folds(&["photos/two"])?;

    shooter.shoot("4-question-open")
}

/// A home where nothing is found, and one whose scan fails.
fn empty_and_failed(width: f32) -> TestResult {
    let home = home(&format!("shots_empty_{width}"))?;
    let mut shooter = Shooter::open(&home, width, HEIGHT)?;
    shooter.tree()?;
    shooter.shoot("7-empty")?;

    let home = common::home(&format!("shots_failed_{width}"))?;
    definitions(&home)?;

    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9");
    write(&home.join(".cache/photos").join(name).join("blob"), "x")?;

    let mut shooter = Shooter::open(&home, width, HEIGHT)?;
    shooter.tree()?;

    shooter.shoot("8-failed")
}

#[test]
#[ignore = "needs a Vulkan driver; run by name"]
fn every_state_is_drawn_to_a_png() -> TestResult {
    for width in WIDTHS {
        rows(width)?;
        empty_and_failed(width)?;
    }

    Ok(())
}

/// How many rows the bar under the list says are selected.
fn checked_rows(tree: &str) -> usize {
    tree.split("text \"")
        .filter_map(|text| text.split_once(" selected, "))
        .find_map(|(number, _)| number.parse().ok())
        .unwrap_or(0)
}
