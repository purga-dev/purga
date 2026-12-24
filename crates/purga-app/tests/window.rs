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
    point, px, size,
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

/// The command of `quiet`, a row of unknown size named like its target.
const QUIET_CLEAN: [&str; 3] = ["go", "clean", "-cache"];

/// The host has `apt-get` and `docker` only while `sudo.yaml` is there, which
/// goes with the other files that run them, so the built-in rows they bring go
/// too.
fn host(home: &Path) -> FakeHost {
    let mut host = FakeHost::new(home).with_tool(&QUIET_CLEAN, Ok(""));

    if home.join(".config/purga/definitions/sudo.yaml").exists() {
        host = host
            .with_program("apt-get")
            .with_tool(&DOCKER_USAGE, Ok(r#"{"Reclaimable":"1.31072MB"}"#));
    }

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

/// The folders of the sample rows that hold one file each, four in a row of
/// children so that the question folds one of them.
const CACHES: [&str; 7] = [
    "sample/one",
    "sample/two",
    "sample/three",
    "sample/four",
    "risky",
    "held",
    "service",
];

/// A background service whose cache comes back only by downloading it again.
fn service(folder: &Path) -> TestResult {
    let sample = Sample {
        id: "service",
        name: "Service",
        risk: "risky",
        select: r#"{ path: "{cache}/service" }"#,
        ..Sample::default()
    };

    write(
        &folder.join("service.yaml"),
        &sample.yaml().replace("kind: toolchain", "kind: service"),
    )
}

fn tools(folder: &Path) -> TestResult {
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

    write(
        &folder.join("quiet.yaml"),
        &Sample {
            id: "quiet",
            name: "Sample cache",
            select: "none",
            clean: &format!("{{ run_tool: {} }}", yaml_list(&QUIET_CLEAN)),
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

    tools(&folder)?;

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
    service(&folder)?;

    CACHES
        .iter()
        .try_for_each(|cache| write(&home.join(".cache").join(cache).join("blob"), cache))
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

    let closed = draw(&mut context, &view);
    for folded in [
        "broken.yaml: cannot parse",
        "Risky: Sample cache",
        "Held: Sample cache",
    ] {
        assert!(!closed.contains(folded), "{folded} shows folded:\n{closed}");
    }

    // The built-in rows the fake tools bring push the last fold below a window
    //  of the default height, so the folds open in a taller one.
    let full = context.update(|window, _| window.viewport_size());
    context.simulate_resize(size(full.width, full.height * 2.));

    assert_scanned(&open_folds(
        &mut context,
        &view,
        &[
            "broken.yaml: cannot parse",
            "Risky: Sample cache",
            "Held: Sample cache",
        ],
    )?);

    // In a window too low for every row, the last row is reached by scrolling.
    context.simulate_resize(size(full.width, px(300.)));

    toggle(&mut context, &view, "tool/cache")?;
    toggle(&mut context, &view, "tool/cache")?;

    context.simulate_resize(full);
    context.simulate_event(ScrollEvent {
        position: point(px(200.), px(200.)),
        delta: ScrollDelta::Pixels(point(px(0.), full.height)),
        ..ScrollEvent::default()
    });

    // "Clean selected" is the last button at the bottom right, inside the
    //  window's 24 pixel padding.
    let size = context.update(|window, _| window.viewport_size());
    let last_button = point(size.width - px(34.), size.height - px(38.));

    let paths = asked_and_kept(&mut context, &view, &home, last_button)?;

    toggle(&mut context, &view, "tool/cache")?;
    context.simulate_click(last_button, Modifiers::default());

    let confirming = draw(&mut context, &view);
    assert_shows(&confirming, &paths);
    assert!(!confirming.contains("apt-get clean"), "{confirming}");

    let first_button = press_delete(&mut context, &view, last_button)?;
    let cleaned = draw(&mut context, &view);
    assert_shows(&cleaned, &["Freed ", "Sample: Sample cache"]);
    assert!(!cleaned.contains("apt-get clean"), "{cleaned}");

    assert_eq!(fs::read_dir(home.join(".cache/sample"))?.count(), 0);
    for left in ["risky/blob", "held/blob", "protected/a/blob", "gone/a/blob"] {
        assert!(home.join(".cache").join(left).exists(), "{left} is gone");
    }

    failed_cleans(&mut context, &view, &home, [last_button, first_button])?;

    // A folder gone between the question and the answer is refused, and the
    //  rescan finds a dozen broken files.
    toggle(&mut context, &view, "gone/cache")?;
    context.simulate_click(last_button, Modifiers::default());
    fs::remove_dir_all(home.join(".cache/gone"))?;
    for number in 0..12 {
        let broken = format!(".config/purga/definitions/broken-{number}.yaml");
        write(&home.join(broken), "schema: 1\n")?;
    }

    context.simulate_click(first_button, Modifiers::default());
    let refused = draw(&mut context, &view);
    assert_shows(
        &refused,
        &[
            "gone: Sample cache: ",
            "gone: the scan no longer offers this item",
            "13 cleaning rule files have mistakes",
            "broken-11.yaml: cannot parse",
        ],
    );

    toggle(&mut context, &view, "tool/cache")?;
    context.simulate_click(last_button, Modifiers::default());
    let below = draw(&mut context, &view);
    assert!(below.contains("Delete these for good?"), "{below}");

    changed_under_the_window(&mut context, &view, &home, [last_button, first_button])?;

    emptied(&mut context, &view, &home, last_button)
}

/// Asks to clean two checked rows, then keeps them by Escape and by a double
/// click, and returns the paths the question showed.
fn asked_and_kept(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    home: &Path,
    last_button: gpui::Point<gpui::Pixels>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    // "Clean selected" does nothing while no row is checked.
    context.simulate_click(last_button, Modifiers::default());
    let unchecked = draw(context, view);
    assert!(!unchecked.contains("for good?"), "{unchecked}");
    assert!(unchecked.contains("Nothing selected"), "{unchecked}");
    assert!(!unchecked.contains("✓"), "{unchecked}");

    toggle(context, view, "sample/cache")?;
    toggle(context, view, "tool/cache")?;
    toggle(context, view, "service/cache")?;
    assert_shows(&draw(context, view), &["3 selected, at least ", "✓"]);
    context.simulate_click(last_button, Modifiers::default());

    let both = draw(context, view);
    assert_shows(
        &both,
        &[
            "Delete at least ",
            " for good?",
            "Sample: Sample cache",
            "apt-get clean",
            "Has to download or build again",
        ],
    );

    // The question shows three paths of a row and folds the rest, each once.
    let paths = sample_paths(home)?;
    assert_eq!(paths.len(), 4);
    let shown = paths.iter().filter(|path| both.contains(path.as_str()));
    assert_eq!(shown.count(), 3, "{both}");

    let wanted: Vec<&str> = paths.iter().map(String::as_str).collect();
    let unfolded = open_folds(context, view, &wanted)?;
    for path in &paths {
        assert_eq!(
            unfolded.matches(path.as_str()).count(),
            1,
            "{path}:\n{unfolded}"
        );
    }

    // Escape answers "Keep them".
    context.simulate_keystrokes("escape");
    let escaped = draw(context, view);
    assert!(!escaped.contains("for good?"), "{escaped}");
    context.simulate_click(last_button, Modifiers::default());

    // The second click of a double click on "Clean selected" keeps the files.
    context.simulate_click(last_button, Modifiers::default());
    let kept = draw(context, view);
    assert!(!kept.contains("for good?"), "{kept}");
    assert!(home.join(".cache/sample/one/blob").exists());

    // From the keyboard: back onto "Clean selected", Enter asks, Escape keeps.
    context.update(|window, cx| {
        window.focus_prev(cx);
        window.draw(cx).clear(cx);
    });

    let enter = gpui::Keystroke::parse("enter")?;
    context.simulate_event(gpui::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });

    context.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    let asked = draw(context, view);
    assert!(asked.contains("for good?"), "{asked}");

    context.simulate_keystrokes("escape");
    let escaped = draw(context, view);
    assert!(!escaped.contains("for good?"), "{escaped}");

    toggle(context, view, "service/cache")?;

    Ok(paths)
}

/// With a row of unknown size beside a row the window leaves to a terminal,
/// the headline cannot name an amount, nor can the clean of that row. Then
/// with only the terminal row, then with nothing at all, the headline says
/// there is nothing to clean here.
fn emptied(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    home: &Path,
    last_button: gpui::Point<gpui::Pixels>,
) -> TestResult {
    let folder = home.join(".config/purga/definitions");
    for file in fs::read_dir(&folder)? {
        let path = file?.path();
        if !path.ends_with("risky.yaml") && !path.ends_with("quiet.yaml") {
            fs::remove_file(path)?;
        }
    }

    let unknown = press_left_of(context, view, last_button, "Some space can be cleaned")?;
    assert!(unknown.contains(r#""Sample cache""#), "{unknown}");
    assert!(!unknown.contains("Sample cache: Sample cache"), "{unknown}");

    let first_button = point(px(40.), last_button.y);
    clean(context, view, "quiet/cache", [last_button, first_button])?;
    let cleaned = draw(context, view);
    assert!(cleaned.contains(r#""Cleaned""#), "{cleaned}");

    fs::remove_file(folder.join("quiet.yaml"))?;
    press_left_of(
        context,
        view,
        last_button,
        "Nothing can be cleaned here right now",
    )?;

    fs::remove_file(folder.join("risky.yaml"))?;
    press_left_of(context, view, last_button, "Nothing to clean right now")?;

    Ok(())
}

/// A clean stopped by a log that cannot be written, then one whose command
/// fails: the window names each.
fn failed_cleans(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    home: &Path,
    buttons: [gpui::Point<gpui::Pixels>; 2],
) -> TestResult {
    // A log that cannot be written stops the clean, and the window says so.
    let log = home.join(".local/state/purga/operations.log");
    fs::remove_file(&log)?;
    fs::create_dir_all(&log)?;

    clean(context, view, "tool/cache", buttons)?;

    let stopped = draw(context, view);
    assert!(
        stopped.contains("cannot write the operations log"),
        "{stopped}"
    );

    // The fake host runs no `apt-get`, so its clean fails, named by its command.
    fs::remove_dir(&log)?;

    clean(context, view, "tool/cache", buttons)?;

    let failed = draw(context, view);
    assert_shows(
        &failed,
        &["Not cleaned", "Tool: Sample cache: apt-get clean: "],
    );

    Ok(())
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

        // A clean whose rescan fails still shows what it freed.
        toggle(context, view, "service/cache")?;
        context.simulate_click(last_button, Modifiers::default());

        let name = std::ffi::OsStr::from_bytes(b"caf\xe9");
        write(&home.join(".cache/sample").join(name).join("blob"), "x")?;

        context.simulate_click(first_button, Modifiers::default());
        let failed = draw(context, view);
        assert_shows(
            &failed,
            &["Freed ", "Service: Sample cache", "The scan failed"],
        );

        assert!(!failed.contains("invalid UTF-8"), "{failed}");

        let details = open_folds(context, view, &["path contains invalid UTF-8 characters"])?;
        assert!(!details.contains("Error: "), "{details}");

        // "Scan again", the one button now, clears what the clean reported.
        context.simulate_click(last_button, Modifiers::default());
        let again = draw(context, view);
        assert_shows(&again, &["The scan failed"]);
        assert!(!again.contains("Freed "), "{again}");
    }

    Ok(())
}

/// Presses leftwards along the row of `start` until the screen shows `shown`.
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

/// Presses rightwards from the left of the row of `last_button`, where the
/// bar's buttons are, until the question goes, which "Delete for good" does
/// before "Keep them" can: the spot of "Delete for good".
fn press_delete(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    last_button: gpui::Point<gpui::Pixels>,
) -> Result<gpui::Point<gpui::Pixels>, Box<dyn std::error::Error>> {
    let mut spot = point(px(24.), last_button.y);
    while spot.x < last_button.x {
        context.simulate_click(spot, Modifiers::default());
        if !draw(context, view).contains("for good?") {
            return Ok(spot);
        }

        spot.x += px(4.);
    }

    Err(format!("no press answers the question:\n{}", draw(context, view)).into())
}

/// The rows, warnings and folded lines the first scan shows, every fold open.
/// A fold's caption is a button label, which the tree does not carry, so its
/// count shows only in the screenshots.
fn assert_scanned(scanned: &str) {
    for line in [
        "Some cleaning rules could not be loaded",
        "broken.yaml: cannot parse",
        "They need your password or extra care",
        "Risky: Sample cache",
        "B, needs extra care: clean it with purga apply",
        "protected: Sample cache",
        "Sudo: Sample cache",
        r"1.2\u{a0}MiB, needs your password: clean it with purga clean",
        "size unknown",
        "Held: Sample cache: `holder` is running",
        "Listed: Sample cache: the listing tool failed: ",
        "B can be cleaned",
        "Background services",
        "Service: Sample cache",
        "Has to download or build again",
        "young: Sample cache, 2 items: changed 30 days ago, the target waits 40",
    ] {
        assert!(scanned.contains(line), "missing `{line}`:\n{scanned}");
    }

    // The largest row comes first.
    let row = |key: &str| scanned.find(&format!(r#""target-{key}""#));
    assert!(row("sample/cache") < row("gone/cache"), "{scanned}");

    // Each kind of row sits under its own title, in a fixed order.
    let title = |text: &str| scanned.find(&format!(r#""{text}""#));
    assert!(
        title("Background services") < row("service/cache"),
        "{scanned}"
    );

    assert!(row("service/cache") < title("Developer tools"), "{scanned}");
    assert!(title("Developer tools") < row("sample/cache"), "{scanned}");

    assert!(!scanned.contains("✓"), "{scanned}");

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

/// Presses down the left edge of the list, where each fold's caption starts,
/// until every one of `lines` shows, scrolling down a page when they are
/// further, then scrolls back to the top. A press that checks a row or closes
/// a fold opened before is pressed again.
fn open_folds(
    context: &mut VisualTestContext,
    view: &Entity<ScriptView>,
    lines: &[&str],
) -> Result<String, Box<dyn std::error::Error>> {
    let shown = |tree: &str| lines.iter().filter(|line| tree.contains(**line)).count();
    let bottom = context.update(|window, _| window.viewport_size().height) - px(80.);
    let scroll = |context: &mut VisualTestContext, pixels: gpui::Pixels| {
        context.simulate_event(ScrollEvent {
            position: point(px(200.), bottom / 2.),
            delta: ScrollDelta::Pixels(point(px(0.), pixels)),
            ..ScrollEvent::default()
        });
    };

    for _ in 0..PAGES {
        for top in (40_u16..)
            .step_by(4)
            .map(|top| px(f32::from(top)))
            .take_while(|top| *top < bottom)
        {
            let before = draw(context, view);
            let spot = point(px(40.), top);
            context.simulate_click(spot, Modifiers::default());

            let tree = draw(context, view);
            if shown(&tree) == lines.len() {
                scroll(context, bottom * PAGES as f32);
                return Ok(draw(context, view));
            }

            let checks = |tree: &str| tree.matches(CHECKED).count();
            if checks(&tree) != checks(&before) || shown(&tree) < shown(&before) {
                context.simulate_click(spot, Modifiers::default());
            }
        }

        scroll(context, -bottom / 2.);
    }

    Err(format!("no fold opens {lines:?}:\n{}", draw(context, view)).into())
}

/// Checks the row of `key`, then presses "Clean selected" and "Delete for good".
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
