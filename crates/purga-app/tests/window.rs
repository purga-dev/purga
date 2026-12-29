//! The bundled `main.js` in a window with no screen, over a fake host: what
//! it shows after a scan, and a clean from the first press to the result.

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use common::{FakeHost, Sample, TestResult, home, write, yaml_list};
use gpui::{
    Entity, Modifiers, ParentElement, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px,
};
use gpui_shell::ScriptView;
use purga_core::host::Process;
use serde_json::Value;

/// How many pages down [`toggle`] looks for a row.
const PAGES: usize = 8;

/// The text every checked row carries in the tree.
const CHECKED: &str = ":checked[Bool(true)]";

/// The window's root view: the script's view, or nothing when it failed to
/// mount, which the test then reports.
struct Root(Option<Entity<ScriptView>>);

impl gpui::Render for Root {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div().children(self.0.clone())
    }
}

const DOCKER_USAGE: [&str; 5] = ["docker", "system", "df", "--format", "json"];

fn host(home: &Path) -> FakeHost {
    let mut host =
        FakeHost::new(home).with_tool(&DOCKER_USAGE, Ok(r#"{"Reclaimable":"1.31072MB"}"#));

    host.processes = Some(vec![Process {
        name: String::from("holder"),
        command_line: String::from("holder"),
    }]);

    host
}

fn docker_estimate() -> String {
    format!(
        "    estimate:\n      tool_sizes:\n        tool: {}\n        size: Reclaimable\n",
        yaml_list(&DOCKER_USAGE)
    )
}

fn definitions(home: &Path) -> TestResult {
    let folder = home.join(".config/purga/definitions");
    let children = r#"{ children: { dir: "{cache}/sample" } }"#;
    write(
        &folder.join("sample.yaml"),
        &Sample {
            select: children,
            ..Sample::default()
        }
        .yaml(),
    )?;

    write(
        &folder.join("risky.yaml"),
        &Sample {
            id: "risky",
            name: "Risky",
            risk: "unsafe",
            select: r#"{ path: "{cache}/risky" }"#,
            ..Sample::default()
        }
        .yaml(),
    )?;

    write(
        &folder.join("held.yaml"),
        &Sample {
            id: "held",
            name: "Held",
            select: r#"{ path: "{cache}/held" }"#,
            extra: "    owners:\n      - command: holder\n",
            ..Sample::default()
        }
        .yaml(),
    )?;

    write(
        &folder.join("tool.yaml"),
        &Sample {
            id: "tool",
            name: "Tool",
            select: "none",
            clean: "{ run_tool: [apt-get, clean] }",
            ..Sample::default()
        }
        .yaml(),
    )?;

    // 1.31072 MB are exactly 1.25 MiB, a tie `purga` rounds to even.
    write(
        &folder.join("sudo.yaml"),
        &Sample {
            id: "sudo",
            name: "Sudo",
            elevate: true,
            select: "none",
            clean: "{ run_tool: [apt-get, clean] }",
            extra: &docker_estimate(),
            ..Sample::default()
        }
        .yaml(),
    )?;

    write(
        &folder.join("listed.yaml"),
        &Sample {
            id: "listed",
            name: "Listed",
            risk: "unsafe",
            select: "{ tool_list: [docker, volume, ls, --filter, dangling=true, --quiet] }",
            clean: r#"{ run_tool: [docker, volume, rm, "{item}"] }"#,
            ..Sample::default()
        }
        .yaml(),
    )?;

    for (id, risk, select, extra) in [
        (
            "protected",
            "protected",
            r#"{ path: "{cache}/protected" }"#,
            "",
        ),
        ("gone", "safe", r#"{ path: "{cache}/gone" }"#, ""),
        (
            "young",
            "safe",
            r#"{ children: { dir: "{cache}/young" } }"#,
            "    age_days: 40\n",
        ),
    ] {
        let sample = Sample {
            id,
            name: id,
            risk,
            select,
            extra,
            ..Sample::default()
        };

        write(&folder.join(format!("{id}.yaml")), &sample.yaml())?;
        write(&home.join(".cache").join(id).join("a/blob"), id)?;
    }

    write(&home.join(".cache/young/b/blob"), "young")?;
    write(&folder.join("broken.yaml"), "schema: 1\n")?;

    write(&home.join(".cache/sample/one/blob"), "one")?;
    write(&home.join(".cache/sample/two/blob"), "two")?;
    write(&home.join(".cache/risky/blob"), "risky")?;

    write(&home.join(".cache/held/blob"), "held")
}

fn draw(context: &mut VisualTestContext, view: &Entity<ScriptView>) -> String {
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.update(|_, cx| {
        let view = view.read(cx);
        assert_eq!(view.build_error(), None);

        view.snapshot()
            .map(|snapshot| snapshot.debug_tree())
            .unwrap_or_default()
    })
}

#[gpui::test]
fn a_checked_row_is_cleaned_after_the_second_question(cx: &mut TestAppContext) {
    let result = clean_through_the_window(cx);
    assert!(result.is_ok(), "{result:?}");
}

fn clean_through_the_window(cx: &mut TestAppContext) -> TestResult {
    let home = home("window_clean")?;
    definitions(&home)?;
    let interface = home.join("interface");
    write(&interface.join("main.js"), include_str!("../app/main.js"))?;

    let fake_home = home.clone();
    gpui_shell::export_module(purga_app::module(move || host(&fake_home)))
        .map_err(|error| error.message().to_owned())?;

    cx.update(gpui_shell::components::init);
    let runtime = gpui_shell::components::new_isolated_runtime()?;
    let loaded = runtime.load_application(&interface, "main.js")?;

    let mounted = Rc::new(RefCell::new(None));
    let capture = mounted.clone();
    let window = cx.add_window(move |window, cx| {
        let view = runtime.mount_application(&loaded, window, cx);
        let root = Root(view.as_ref().ok().cloned());
        *capture.borrow_mut() = Some(view);

        root
    });

    let mut context = VisualTestContext::from_window(*window, cx);
    let view = mounted.borrow_mut().take().ok_or("no window")??;

    assert_scanned(&draw(&mut context, &view));

    // "Clean" is the last button at the bottom right, inside the window's
    //  24 pixel padding; "Delete for good" is then the first one.
    let size = context.update(|window, _| window.viewport_size());
    let last_button = point(size.width - px(34.), size.height - px(38.));
    let first_button = point(px(34.), size.height - px(38.));

    toggle(&mut context, &view, "sample/cache")?;
    toggle(&mut context, &view, "tool/cache")?;
    context.simulate_click(last_button, Modifiers::default());

    let both = draw(&mut context, &view);
    assert_shows(
        &both,
        &[
            "Delete these 2 for good (at least ",
            "Sample: Sample cache, 2 items",
            "apt-get clean",
        ],
    );

    let paths = sample_paths(&home)?;
    assert_eq!(paths.len(), 2);
    assert_shows(&both, &paths);

    // The second click of a double click on "Clean" keeps the files.
    context.simulate_click(last_button, Modifiers::default());
    let kept = draw(&mut context, &view);
    assert!(!kept.contains("Delete for good"), "{kept}");
    assert!(home.join(".cache/sample/one/blob").exists());

    toggle(&mut context, &view, "tool/cache")?;
    context.simulate_click(last_button, Modifiers::default());

    let confirming = draw(&mut context, &view);
    assert_shows(&confirming, &paths);
    assert!(!confirming.contains("apt-get clean"), "{confirming}");

    context.simulate_click(first_button, Modifiers::default());
    let cleaned = draw(&mut context, &view);
    assert!(cleaned.contains("sample/cache: cleaned ("), "{cleaned}");
    assert!(!cleaned.contains("apt-get clean"), "{cleaned}");

    assert_eq!(fs::read_dir(home.join(".cache/sample"))?.count(), 0);
    for left in ["risky/blob", "held/blob", "protected/a/blob", "gone/a/blob"] {
        assert!(home.join(".cache").join(left).exists(), "{left} is gone");
    }

    // A log that cannot be written stops the clean, and the window says so.
    let log = home.join(".local/state/purga/operations.log");
    fs::remove_file(&log)?;
    fs::create_dir_all(&log)?;

    clean(
        &mut context,
        &view,
        "tool/cache",
        [last_button, first_button],
    )?;

    let stopped = draw(&mut context, &view);
    assert!(
        stopped.contains("cannot write the operations log"),
        "{stopped}"
    );

    // The fake host runs no `apt-get`, so its clean fails, named by its command.
    fs::remove_dir(&log)?;

    clean(
        &mut context,
        &view,
        "tool/cache",
        [last_button, first_button],
    )?;

    let failed = draw(&mut context, &view);
    assert!(failed.contains("tool/cache: apt-get clean: "), "{failed}");

    // A folder gone between the question and the answer is refused, and the
    //  dozen broken files the rescan then finds push the rows down the list.
    toggle(&mut context, &view, "gone/cache")?;
    context.simulate_click(last_button, Modifiers::default());
    fs::remove_dir_all(home.join(".cache/gone"))?;
    for number in 0..12 {
        let broken = format!(".config/purga/definitions/broken-{number}.yaml");
        write(&home.join(broken), "schema: 1\n")?;
    }

    context.simulate_click(first_button, Modifiers::default());
    let refused = draw(&mut context, &view);
    assert!(
        refused.contains("not cleaned, the scan no longer offers this item"),
        "{refused}"
    );

    toggle(&mut context, &view, "tool/cache")?;
    context.simulate_click(last_button, Modifiers::default());
    let below = draw(&mut context, &view);
    assert!(below.contains("Delete this for good"), "{below}");

    changed_under_the_window(&mut context, &view, &home, [last_button, first_button])
}

/// With the question for `tool` open, its definition starts to need `sudo`:
/// the clean is refused, and the row, now without a checkbox, stays out of the
/// next one. Then a name that is not UTF-8 fails the scan.
fn changed_under_the_window(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    home: &Path,
    [last_button, first_button]: [gpui::Point<gpui::Pixels>; 2],
) -> TestResult {
    let tool = Sample {
        id: "tool",
        name: "Tool",
        elevate: true,
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    };

    write(
        &home.join(".config/purga/definitions/tool.yaml"),
        &tool.yaml(),
    )?;

    context.simulate_click(first_button, Modifiers::default());
    let refused = draw(context, view);
    assert!(refused.contains("this clean needs `sudo`"), "{refused}");

    context.simulate_click(last_button, Modifiers::default());
    let unchanged = draw(context, view);
    assert!(!unchanged.contains("for good"), "{unchanged}");

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;

        let name = std::ffi::OsStr::from_bytes(b"caf\xe9");
        write(&home.join(".cache/sample").join(name).join("blob"), "x")?;

        // "Scan again" sits left of "Clean", whose width follows its label.
        let failed = press_left_of(context, view, last_button, "The scan failed: ")?;
        assert!(
            failed.contains("path contains invalid UTF-8 characters"),
            "{failed}"
        );

        // The refusal of the clean before it stays on screen.
        assert!(failed.contains("this clean needs `sudo`"), "{failed}");
    }

    Ok(())
}

/// Presses leftwards along the row of `start` until the screen shows `shown`.
#[cfg(target_os = "linux")]
fn press_left_of(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    start: gpui::Point<gpui::Pixels>,
    shown: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut spot = start;
    while spot.x > px(0.) {
        context.simulate_click(spot, Modifiers::default());

        let tree = draw(context, view);
        if tree.contains(shown) {
            return Ok(tree);
        }

        spot.x -= px(4.);
    }

    Err(format!("no button shows `{shown}`:\n{}", draw(context, view)).into())
}

/// The rows, warnings and held-back lines the first scan shows.
fn assert_scanned(scanned: &str) {
    for line in [
        "broken.yaml: cannot parse",
        "unsafe: clean it with purga apply in a terminal",
        "protected: clean it with purga apply in a terminal",
        "needs sudo, so clean it with purga clean in a terminal",
        "size unknown",
        "1.2 MiB",
        "held/cache: held back, `holder` is running",
        "listed/cache: held back, the listing tool failed: ",
        "young/cache: 2 items held back, changed 30 days ago, the target waits 40",
    ] {
        assert!(scanned.contains(line), "missing `{line}`:\n{scanned}");
    }

    for terminal_only in ["risky", "protected", "sudo"] {
        let checkbox = format!(r#""target-{terminal_only}/cache""#);
        assert!(!scanned.contains(&checkbox), "{scanned}");
    }
}

/// Presses down the list until the row of `key` flips, scrolling down a page
/// when it is further. A press that flips another row is pressed again: a
/// row's place depends on the font, and some rows have no checkbox.
fn toggle(context: &mut VisualTestContext, view: &Entity<ScriptView>, key: &str) -> TestResult {
    let checked = format!(r#""target-{key}" {CHECKED}"#);
    let was = draw(context, view).contains(&checked);
    let others = draw(context, view).matches(CHECKED).count() - usize::from(was);
    let bottom = context.update(|window, _| window.viewport_size().height) - px(80.);

    for _ in 0..PAGES {
        for top in (40_u16..)
            .step_by(4)
            .map(|top| px(f32::from(top)))
            .take_while(|top| *top < bottom)
        {
            let spot = point(px(200.), top);
            context.simulate_click(spot, Modifiers::default());

            let tree = draw(context, view);
            let now = tree.contains(&checked);
            if now != was {
                return Ok(());
            }

            if tree.matches(CHECKED).count() != others + usize::from(now) {
                context.simulate_click(spot, Modifiers::default());
            }
        }

        context.simulate_event(ScrollEvent {
            position: point(px(200.), bottom / 2.),
            delta: ScrollDelta::Pixels(point(px(0.), -bottom / 2.)),
            ..ScrollEvent::default()
        });
    }

    Err(format!("no row toggles `{key}`:\n{}", draw(context, view)).into())
}

/// Checks the row of `key`, then presses "Clean" and "Delete for good".
fn clean(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    key: &str,
    buttons: [gpui::Point<gpui::Pixels>; 2],
) -> TestResult {
    toggle(context, view, key)?;
    for button in buttons {
        context.simulate_click(button, Modifiers::default());
    }

    Ok(())
}

/// Fails with the whole screen when it lacks one of `lines`.
fn assert_shows(screen: &str, lines: &[impl AsRef<str>]) {
    for line in lines {
        let line = line.as_ref();
        assert!(screen.contains(line), "missing `{line}`:\n{screen}");
    }
}

/// The sample folders as the scan reports them, as Rust debug strings, the
/// form `debug_tree` prints text in, so a Windows `\\` is doubled.
fn sample_paths(home: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let scanned = purga_app::scan(&host(home))?;
    let items = scanned
        .pointer("/report/entities")
        .and_then(Value::as_array)
        .and_then(|entities| {
            entities
                .iter()
                .find(|entity| entity.get("id").and_then(Value::as_str) == Some("sample"))
        })
        .and_then(|sample| sample.pointer("/targets/0/items"))
        .and_then(Value::as_array)
        .ok_or("the scan offers no sample folder")?;

    Ok(items
        .iter()
        .filter_map(|item| item.pointer("/action/path").and_then(Value::as_str))
        .map(|path| format!("{path:?}"))
        .collect())
}
