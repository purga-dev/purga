//! The tree's keys and mouse against a real scan of fixture files, and what a
//! frame shows, drawn into a buffer.

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use common::{FakeHost, Sample, TestResult, catalog, home, write};
use purga::tui;
use purga::tui::app::{App, Check, CleanRun, Request, Row, Screen};
use purga::tui::keys::Keymap;
use purga::tui::view;
use purga_core::apply::{self, ItemOutcome, Mode, Outcome, Refusal};
use purga_core::definitions::{Catalog, Layer};
use purga_core::detect::{self, ScanProgress};
use purga_core::host::{Host, Process, ToolError};
use purga_core::model::{Action, Risk, SelectedItem, Selection};
use purga_core::validator::Validator;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};

/// A safe cache and a protected one, each holding one directory.
const TWO_TARGETS: &str = "\
schema: 1
id: sample
kind: toolchain
name: Sample
detect: always
targets:
  - id: cache
    label: Sample cache
    description: Files the sample tool downloads again.
    risk: safe
    os: [linux]
    select:
      path: \"{cache}/sample\"
    clean: delete
  - id: keep
    label: Sample keep
    description: Files the sample tool cannot download again.
    risk: protected
    os: [linux]
    select:
      path: \"{cache}/keep\"
    clean: delete
";

/// The user definitions directory `purga` reads under a fake Linux home.
fn definitions(home: &Path) -> PathBuf {
    home.join(".config/purga/definitions")
}

struct Scanned {
    app: App,
    catalog: Catalog,
    host: FakeHost,
}

fn scanned(test: &str) -> Result<Scanned, Box<dyn std::error::Error>> {
    let home = home(test)?;
    write(&home.join(".cache/sample/blob"), "0123456789")?;
    write(&home.join(".cache/keep/blob"), "0123456789")?;
    write(&definitions(&home).join("sample.yaml"), TWO_TARGETS)?;

    let host = FakeHost::new(&home);
    let catalog = catalog(TWO_TARGETS);
    let report = detect::scan(&catalog, &host, &Validator::for_host(&host));

    Ok(Scanned {
        app: App::new(report, Vec::new()),
        catalog,
        host,
    })
}

fn config_file(host: &FakeHost) -> PathBuf {
    host.home().join(".config/purga/config.yaml")
}

/// The result screen of a run of `total` items.
fn ended(total: usize, finished: Vec<ItemOutcome>, stopped: Option<String>) -> Screen {
    Screen::Clean(CleanRun {
        finished,
        now: None,
        stopped,
        total,
    })
}

fn press(app: &mut App, keys: &str) -> Request {
    let mut request = Request::Nothing;
    for key in keys.chars() {
        request = app.handle(KeyEvent::from(KeyCode::Char(key)));
    }

    request
}

fn applied(request: Request) -> Result<Selection, Box<dyn std::error::Error>> {
    match request {
        Request::Apply(selection) => Ok(selection),
        other => Err(format!("expected an apply request, got {other:?}").into()),
    }
}

fn screen_text(app: &mut App) -> Result<String, Box<dyn std::error::Error>> {
    screen_at(app, 100, 20)
}

fn screen_at(app: &mut App, width: u16, height: u16) -> Result<String, Box<dyn std::error::Error>> {
    let mut terminal = Terminal::new(TestBackend::new(width, height))?;
    terminal.draw(|frame| view::draw(frame, app))?;

    let buffer = terminal.backend().buffer();
    let width = usize::from(buffer.area.width);
    let symbols: Vec<&str> = buffer
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();

    Ok(symbols
        .chunks(width)
        .map(|line| line.concat())
        .collect::<Vec<String>>()
        .join("\n"))
}

/// The color and modifiers every cell of `text` shares on the first screen
/// line holding `line`, or `None` when the cells differ.
fn style_of(
    app: &mut App,
    line: &str,
    text: &str,
) -> Result<Option<Style>, Box<dyn std::error::Error>> {
    let mut terminal = Terminal::new(TestBackend::new(100, 20))?;
    terminal.draw(|frame| view::draw(frame, app))?;

    let buffer = terminal.backend().buffer();
    let length = text.chars().count();

    Ok(buffer
        .content()
        .chunks(usize::from(buffer.area.width))
        .find(|row| {
            row.iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                .contains(line)
        })
        .and_then(|row| {
            row.windows(length).find(|cells| {
                cells
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>()
                    == text
            })
        })
        .and_then(|cells| {
            let styles: Vec<Style> = cells
                .iter()
                .map(|cell| Style::new().fg(cell.fg).add_modifier(cell.modifier))
                .collect();

            styles
                .iter()
                .all(|style| Some(style) == styles.first())
                .then(|| styles.first().copied())
                .flatten()
        }))
}

#[test]
fn entities_start_open_and_targets_closed() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-rows")?;

    assert_eq!(
        app.rows(),
        vec![Row::Entity(0), Row::Target(0, 0), Row::Target(0, 1)]
    );

    press(&mut app, "jjjj");
    assert_eq!(app.table.selected(), Some(2));

    Ok(())
}

#[test]
fn the_jump_keys_reach_the_ends_and_a_page_key_moves_what_the_screen_shows() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-jump")?;
    press(&mut app, "jlj");
    press(&mut app, "jl");
    assert_eq!(app.rows().len(), 5);

    press(&mut app, "G");
    assert_eq!(app.table.selected(), Some(4));

    press(&mut app, "g");
    assert_eq!(app.table.selected(), Some(0));

    app.handle(KeyEvent::from(KeyCode::End));
    assert_eq!(app.table.selected(), Some(4));

    press(&mut app, "k");
    assert_eq!(app.table.selected(), Some(3));

    app.handle(KeyEvent::from(KeyCode::Home));
    assert_eq!(app.table.selected(), Some(0));

    let screen = screen_at(&mut app, 100, 9)?;
    assert!(!screen.contains("▾ Sample keep"), "{screen}");
    assert_eq!(screen.matches("[ ]").count(), 3, "{screen}");

    app.handle(KeyEvent::from(KeyCode::PageDown));
    assert_eq!(app.table.selected(), Some(3));

    app.handle(KeyEvent::from(KeyCode::PageDown));
    assert_eq!(app.table.selected(), Some(4));

    app.handle(KeyEvent::from(KeyCode::PageUp));
    assert_eq!(app.table.selected(), Some(1));

    app.handle(KeyEvent::from(KeyCode::PageUp));
    app.handle(KeyEvent::from(KeyCode::PageUp));
    assert_eq!(app.table.selected(), Some(0));

    let screen = screen_at(&mut app, 100, 7)?;
    assert_eq!(screen.matches("[ ]").count(), 1, "{screen}");

    app.handle(KeyEvent::from(KeyCode::PageDown));
    assert_eq!(app.table.selected(), Some(1));

    Ok(())
}

#[test]
fn expand_all_shows_every_item_and_both_keep_the_cursor_on_its_row() -> TestResult {
    let Scanned { app, .. } = scanned("tui-collapse-all")?;
    let mut report = app.report;
    report.entities.extend(report.entities.clone());

    let mut app = App::new(report, Vec::new());
    let entities = app.report.entities.len();
    let every_row: usize = app
        .report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .map(|target| 1 + target.items.len())
        .sum::<usize>()
        + entities;

    let screen = screen_at(&mut app, 140, 20)?;
    assert!(screen.contains("z/Z collapse/expand all"), "{screen}");

    press(&mut app, "z");
    assert_eq!(app.rows().len(), entities);

    press(&mut app, "Z");
    assert_eq!(app.rows().len(), every_row);

    press(&mut app, "Gz");
    assert_eq!(app.rows().len(), entities);
    assert_eq!(app.table.selected(), Some(entities - 1));

    press(&mut app, "Z");
    let selected = app
        .table
        .selected()
        .and_then(|index| app.rows().get(index).copied());

    assert_eq!(selected, Some(Row::Entity(entities - 1)));

    Ok(())
}

#[test]
fn collapsing_every_row_of_a_scrolled_tree_scrolls_back_to_the_top() -> TestResult {
    let Scanned { app, .. } = scanned("tui-collapse-all-scrolled")?;
    let mut report = app.report;
    report.entities.extend(report.entities.clone());

    let mut app = App::new(report, Vec::new());
    let entities = app.report.entities.len();

    press(&mut app, "Zj");
    screen_at(&mut app, 100, 12)?;
    assert_eq!(app.table.offset(), 0);

    press(&mut app, "G");
    screen_at(&mut app, 100, 12)?;
    let scrolled = app.table.offset();
    assert!(scrolled > 0);

    press(&mut app, "k");
    screen_at(&mut app, 100, 12)?;
    assert_eq!(app.table.offset(), scrolled);

    press(&mut app, "z");
    let closed = screen_at(&mut app, 100, 8)?;

    assert_eq!(closed.matches("[ ]").count(), entities, "{closed}");
    assert_eq!(app.rows().len(), entities);
    assert_eq!(app.table.offset(), 0);

    Ok(())
}

#[test]
fn a_narrow_footer_still_shows_clean() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-narrow-footer")?;
    let screen = screen_at(&mut app, 50, 16)?;
    assert!(screen.contains("Enter clean"), "{screen}");

    Ok(())
}

#[test]
fn a_narrow_footer_keeps_quit_ahead_of_a_long_clean_key() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-narrow-footer-quit")?;
    app = app.with_keys(Keymap::parse("keys:\n  clean: [backspace]\n"));
    let screen = screen_at(&mut app, 30, 10)?;

    assert!(screen.contains("q quit"), "{screen}");

    Ok(())
}

#[test]
fn opening_a_target_lists_its_items_and_closing_returns_to_it() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-open")?;

    press(&mut app, "jlj");
    assert_eq!(app.rows().get(2), Some(&Row::Item(0, 0, 0)));
    assert_eq!(app.table.selected(), Some(2));

    press(&mut app, "h");
    assert_eq!(app.table.selected(), Some(1));

    press(&mut app, "h");
    assert_eq!(app.rows().get(2), Some(&Row::Target(0, 1)));
    assert_eq!(app.table.selected(), Some(1));

    Ok(())
}

#[test]
fn checking_an_entity_skips_its_protected_target() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-entity")?;

    press(&mut app, " ");

    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);
    assert_eq!(app.check(Row::Target(0, 1)), Check::Unchecked);
    assert_eq!(app.check(Row::Entity(0)), Check::Partly);
    assert_eq!(app.screen, Screen::Browse);

    Ok(())
}

#[test]
fn a_protected_target_is_checked_only_after_y() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-protected")?;

    press(&mut app, "jj ");
    assert_eq!(
        app.screen,
        Screen::ConfirmProtected {
            entity: 0,
            target: 1
        }
    );

    let asked = screen_text(&mut app)?;
    assert!(
        asked.contains("\"Sample keep\" is protected: it may hold data you want."),
        "{asked}"
    );

    assert!(asked.contains("A clean deletes it for good."), "{asked}");
    assert!(!asked.contains('`'), "{asked}");
    assert!(asked.contains("y check it, Esc cancels"), "{asked}");

    press(&mut app, "n");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Target(0, 1)), Check::Unchecked);

    press(&mut app, " y");
    assert_eq!(app.check(Row::Target(0, 1)), Check::Checked);

    press(&mut app, "  ");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Target(0, 1)), Check::Checked);

    Ok(())
}

#[test]
fn clean_waits_for_a_checked_item_and_for_y() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-confirm")?;

    press(&mut app, "d");
    assert_eq!(app.screen, Screen::Browse);

    press(&mut app, "a");
    press(&mut app, "dx");
    assert_eq!(app.screen, Screen::Browse);

    let selection = applied(press(&mut app, "dy"))?;
    let targets: Vec<&str> = selection
        .items
        .iter()
        .map(|item| item.target_id.as_str())
        .collect();

    assert_eq!(targets, vec!["cache"]);

    Ok(())
}

#[test]
fn the_selection_passes_apply_with_its_protected_override() -> TestResult {
    let Scanned {
        mut app,
        catalog,
        host,
    } = scanned("tui-apply")?;

    let selection = applied(press(&mut app, " jj ydy"))?;
    let report = apply::plan(&selection, &catalog, &host)?.run(Mode::DryRun)?;

    let outcomes: Vec<&Outcome> = report.outcomes.iter().map(|item| &item.outcome).collect();
    assert_eq!(outcomes, vec![&Outcome::Planned, &Outcome::Planned]);

    Ok(())
}

#[test]
fn a_rescan_reads_the_definitions_again() -> TestResult {
    let home = home("tui-rescan")?;
    write(&home.join(".cache/sample/blob"), "0123456789")?;
    let host = FakeHost::new(&home);

    let has_sample = |app: &App| {
        app.report
            .entities
            .iter()
            .any(|entity| entity.id == "sample")
    };

    let mut first = tui::scan(&host, &mut |_| Ok(()));
    assert!(!has_sample(&first));
    assert_eq!(press(&mut first, "r"), Request::Rescan);

    write(&definitions(&home).join("sample.yaml"), TWO_TARGETS)?;
    write(&definitions(&home).join("broken.yaml"), "schema: 1\nid: [")?;

    let again = tui::scan(&host, &mut |_| Ok(()));
    assert!(has_sample(&again));
    assert_eq!(again.problems.len(), 1, "{:?}", again.problems);

    Ok(())
}

#[test]
fn a_clean_reads_the_definitions_as_they_are_now() -> TestResult {
    let Scanned { mut app, host, .. } = scanned("tui-edited")?;
    let selection = applied(press(&mut app, "ady"))?;

    let protected = TWO_TARGETS.replace("risk: safe", "risk: protected");
    write(&definitions(&host.home).join("sample.yaml"), &protected)?;

    let run = tui::clean(
        &selection,
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |_| Ok(ControlFlow::Continue(())),
    )?;

    let outcomes: Vec<&Outcome> = run.finished.iter().map(|item| &item.outcome).collect();

    assert_eq!(
        outcomes,
        [&Outcome::Refused {
            refusal: Refusal::ProtectedWithoutOverride
        }]
    );

    assert!(host.home.join(".cache/sample/blob").exists());

    Ok(())
}

#[test]
fn ctrl_or_alt_with_a_key_does_nothing() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-modifiers")?;
    press(&mut app, "a");

    for modifiers in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
        for code in [KeyCode::Char('d'), KeyCode::Enter, KeyCode::Char('q')] {
            let request = app.handle(KeyEvent::new(code, modifiers));
            assert_eq!((request, &app.screen), (Request::Nothing, &Screen::Browse));
        }
    }

    press(&mut app, "d");
    let request = app.handle(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL));
    assert_eq!(
        (request, &app.screen),
        (Request::Nothing, &Screen::ConfirmApply)
    );

    press(&mut app, "n");
    app.handle(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT));
    assert_eq!(app.screen, Screen::Help);

    Ok(())
}

#[test]
fn the_frame_shows_targets_with_risk_and_the_checked_total() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-frame")?;

    press(&mut app, "a");
    let text = screen_text(&mut app)?;

    assert!(text.contains(" in 1 item"), "{text}");

    assert!(!text.contains("checked 0 B"), "{text}");
    assert!(text.contains("[x] ▸ Sample cache"), "{text}");
    assert!(text.contains("[ ] ▸ Sample keep"), "{text}");
    assert!(text.contains("protected"), "{text}");

    assert_eq!(
        style_of(&mut app, "Sample keep", "protected")?,
        Some(Style::new().fg(Color::Red).add_modifier(Modifier::BOLD))
    );

    assert_eq!(
        style_of(&mut app, "Sample cache", "safe")?,
        Some(Style::new().fg(Color::Green))
    );

    for (line, text, style) in [
        (
            "found",
            "purga",
            Style::new().fg(Color::Reset).add_modifier(Modifier::BOLD),
        ),
        (
            "Items",
            "Risk",
            Style::new()
                .fg(Color::Reset)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        ),
        (
            "▾ Sample",
            "Sample",
            Style::new()
                .fg(Color::Reset)
                .add_modifier(Modifier::BOLD | Modifier::REVERSED),
        ),
    ] {
        assert_eq!(style_of(&mut app, line, text)?, Some(style), "{text}");
    }

    assert_eq!(
        style_of(&mut app, "Down/Up move", "Down/Up move")?,
        Some(Style::new().fg(Color::DarkGray))
    );

    assert!(
        text.contains("From: your own sample definition, tags: "),
        "{text}"
    );

    assert!(text.contains("Down/Up move"), "{text}");

    app.report
        .entities
        .get_mut(0)
        .ok_or("no entity")?
        .origin
        .layer = Layer::BuiltIn;

    let built_in = screen_text(&mut app)?;
    assert!(
        built_in.contains("From: built-in sample definition, tags: "),
        "{built_in}"
    );

    for (width, height) in [(30, 10), (60, 12)] {
        let short = screen_at(&mut app, width, height)?;
        assert!(short.contains("Sample keep"), "{width}x{height}\n{short}");
    }

    Ok(())
}

#[test]
fn the_review_names_the_count_and_the_actions() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-review")?;

    press(&mut app, "ad");
    let text = screen_text(&mut app)?;

    assert!(text.contains("Clean 1 item, "), "{text}");
    assert!(text.contains("delete: 1 item"), "{text}");

    let small = screen_at(&mut app, 60, 9)?;
    let after_question = small
        .lines()
        .find(|line| line.contains("Clean 1 item"))
        .and_then(|line| line.split_once('?'))
        .and_then(|(_, rest)| rest.split_once('│'));

    assert!(
        after_question.is_some_and(|(inside, _)| inside.trim().is_empty()),
        "{small}"
    );

    Ok(())
}

#[test]
fn an_empty_scan_says_so() -> TestResult {
    let home = home("tui-empty")?;
    let host = FakeHost::new(&home);
    let catalog = catalog(TWO_TARGETS);
    let mut app = App::new(
        detect::scan(&catalog, &host, &Validator::for_host(&host)),
        Vec::new(),
    );

    let empty = screen_text(&mut app)?;
    assert!(
        empty.contains("Nothing to clean was found. r scans again, q quits."),
        "{empty}"
    );

    mouse(&mut app, MouseEventKind::ScrollDown, 0, 1);
    mouse(&mut app, MouseEventKind::ScrollUp, 0, 1);
    press(&mut app, "A");
    assert_eq!(screen_text(&mut app)?, empty);

    app = app.with_keys(Keymap::parse(
        "keys:\n  rescan: [s]\n  sort: [o]\n  quit: [x]\n",
    ));
    let rebound = screen_text(&mut app)?;
    assert!(rebound.contains("s scans again, x quits."), "{rebound}");

    Ok(())
}

#[test]
fn a_finished_clean_shows_each_item_and_ends_on_any_key() -> TestResult {
    let Scanned {
        mut app,
        catalog,
        host,
    } = scanned("tui-clean")?;

    let selection = applied(press(&mut app, "ady"))?;

    let report = apply::plan(&selection, &catalog, &host)?.run(Mode::Apply)?;
    app.screen = ended(1, report.outcomes, None);
    let done = screen_text(&mut app)?;

    assert!(done.contains("Finished, 1 of 1 cleaned, "), "{done}");
    assert!(!done.contains(" 0 B freed"), "{done}");
    assert!(
        has_line(&done, &["sample/cache", "cleaned", "delete "]),
        "{done}"
    );

    assert!(done.contains("any key scans again, q quits"), "{done}");
    for section in [" purga, Result ", " Done ", "Result"] {
        assert!(done.contains(section), "{section}: {done}");
    }

    for (line, text, style) in [
        (
            "sample/cache",
            "cleaned",
            Style::new()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD),
        ),
        ("sample/cache", "delete ", Style::new().fg(Color::DarkGray)),
        (
            "Finished",
            " freed",
            Style::new()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD),
        ),
        (
            "purga, Result",
            "purga, Result",
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        ("purga, Result", "┌", Style::new().fg(Color::DarkGray)),
        ("any key", "any key", Style::new().fg(Color::DarkGray)),
        (
            "Action",
            "Target",
            Style::new()
                .fg(Color::Reset)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        ),
    ] {
        assert_eq!(style_of(&mut app, line, text)?, Some(style), "{text}");
    }

    app.screen = ended(
        1,
        Vec::new(),
        Some(String::from("the run stopped: disk full")),
    );

    let stopped = screen_text(&mut app)?;

    assert!(stopped.contains("the run stopped: disk full"), "{stopped}");
    assert!(stopped.contains("Stopped, 0 of 1 cleaned"), "{stopped}");
    assert!(!stopped.contains("Finished"), "{stopped}");

    assert_eq!(
        style_of(&mut app, "disk full", "the run stopped")?,
        Some(
            Style::new()
                .fg(Color::LightRed)
                .add_modifier(Modifier::BOLD)
        )
    );

    assert_eq!(
        style_of(&mut app, "Nothing was cleaned.", "Nothing was cleaned.")?,
        Some(Style::new().fg(Color::DarkGray))
    );

    assert_eq!(press(&mut app, "j"), Request::Rescan);
    assert_eq!(press(&mut app, "q"), Request::Quit);
    assert_eq!(app.handle(KeyEvent::from(KeyCode::Esc)), Request::Quit);

    Ok(())
}

#[test]
fn the_message_screen_centers_its_line() -> TestResult {
    let mut terminal = Terminal::new(TestBackend::new(40, 9))?;
    terminal.draw(|frame| view::draw_message(frame, "Scanning…"))?;

    let buffer = terminal.backend().buffer();
    let rows: Vec<String> = buffer
        .content()
        .chunks(40)
        .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
        .collect();

    let line = rows.get(4).ok_or("no middle row")?;
    let left = line.len() - line.trim_start().len();
    let right = line.len() - line.trim_end().len();

    assert_eq!(line.trim(), "Scanning…", "{rows:?}");
    assert!(left.abs_diff(right) <= 1, "{left} left, {right} right");

    Ok(())
}

#[test]
fn the_scan_screen_names_the_definition_and_fills_a_bar() -> TestResult {
    let mut terminal = Terminal::new(TestBackend::new(40, 9))?;
    let progress = ScanProgress {
        index: 1,
        total: 4,
        name: "Sample",
    };

    terminal.draw(|frame| view::draw_scan(frame, progress))?;

    let buffer = terminal.backend().buffer();
    let rows: Vec<String> = buffer
        .content()
        .chunks(40)
        .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
        .collect();

    assert_eq!(
        rows.get(3).map(|row| row.trim()),
        Some("Scanning Sample"),
        "{rows:?}"
    );

    assert_eq!(
        rows.get(5).map(String::as_str),
        Some("██████████    1 of 4 done               "),
        "a quarter of the bar is filled"
    );

    Ok(())
}

#[test]
fn the_scan_announces_each_definition_it_reads() -> TestResult {
    let home = home("tui-scan-announced")?;
    write(
        &definitions(&home).join("sample.yaml"),
        &Sample::default().yaml(),
    )?;

    let mut names = Vec::new();
    tui::scan(&FakeHost::new(&home), &mut |progress| {
        names.push(progress.name.to_owned());

        Ok(())
    });

    assert!(names.contains(&String::from("Sample")), "{names:?}");

    Ok(())
}

#[test]
fn a_scan_whose_screen_cannot_be_drawn_still_returns_the_tree() -> TestResult {
    let home = home("tui-scan-draw-fails")?;
    write(
        &definitions(&home).join("first.yaml"),
        &Sample::default().yaml(),
    )?;

    let second = Sample {
        id: "second",
        name: "Second",
        ..Sample::default()
    };

    write(&definitions(&home).join("second.yaml"), &second.yaml())?;

    let mut draws = 0;
    let app = tui::scan(&FakeHost::new(&home), &mut |_| {
        draws += 1;

        Err(std::io::Error::other("the terminal is gone"))
    });

    assert!(
        app.report
            .entities
            .iter()
            .any(|entity| entity.id == "second"),
        "the scan went on past the failed draw"
    );

    assert_eq!(draws, 1, "no draw after the first failed");

    Ok(())
}

/// Whether one line of `text` holds every one of `parts`, in that order.
fn has_line(text: &str, parts: &[&str]) -> bool {
    text.lines().any(|line| {
        let mut rest = line;

        parts.iter().all(|part| {
            rest.find(part)
                .map(|start| rest = rest.get(start + part.len()..).unwrap_or_default())
                .is_some()
        })
    })
}

fn details_top(text: &str) -> Option<usize> {
    text.lines().position(|line| line.contains(" Details "))
}

#[test]
fn the_details_pane_fits_its_text_and_says_what_the_risk_means() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-details")?;

    press(&mut app, "j");
    let target = screen_at(&mut app, 300, 20)?;
    press(&mut app, "lj");
    let item = screen_at(&mut app, 300, 20)?;

    assert!(
        target.contains("Risk: safe (routine cleanup by clean --yes)"),
        "{target}"
    );

    assert!(
        item.contains("Risk: safe (routine cleanup by clean --yes)"),
        "{item}"
    );

    assert_eq!(details_top(&target), Some(15), "{target}");
    assert_eq!(details_top(&item), Some(15), "{item}");

    let tall = screen_at(&mut app, 24, 60)?;
    assert_eq!(details_top(&tall), Some(51), "{tall}");

    Ok(())
}

#[test]
fn a_short_terminal_shows_the_action_below_a_risky_item() -> TestResult {
    let home = home("tui-risky-item")?;
    write(&home.join(".cache/risky/blob"), "data")?;
    let host = FakeHost::new(&home);
    let report = detect::scan(&catalog(THREE_RISKS), &host, &Validator::for_host(&host));
    let mut app = App::new(report, Vec::new());

    press(&mut app, "jlj");
    let item = screen_at(&mut app, 50, 12)?;
    assert!(item.contains("Risk: risky"), "{item}");
    assert!(item.contains("delete "), "{item}");

    Ok(())
}

#[test]
fn a_path_too_long_for_the_details_pane_keeps_the_risk_line() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-details-long")?;

    press(&mut app, "jlj");
    let short = screen_at(&mut app, 50, 12)?;
    assert!(short.contains("delete "), "{short}");

    let item = screen_at(&mut app, 30, 20)?;

    assert!(item.contains("Risk: safe"), "{item}");

    Ok(())
}

#[test]
fn a_folded_entity_shows_the_highest_risk_of_its_targets() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-highest-risk")?;

    press(&mut app, "h");
    assert!(!app.is_open(Row::Entity(0)));

    let folded = screen_text(&mut app)?;
    let entity = folded
        .lines()
        .find(|line| line.contains("Sample"))
        .ok_or("no entity row")?;

    assert!(entity.contains("protected"), "{folded}");
    assert!(
        folded.contains("Highest risk inside: protected ("),
        "{folded}"
    );

    let wide = screen_at(&mut app, 300, 20)?;

    assert!(
        wide.contains("it may hold data you want, so purga asks before checking it"),
        "{wide}"
    );

    Ok(())
}

#[test]
fn u_unchecks_every_row() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-uncheck-all")?;

    press(&mut app, "a");
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    press(&mut app, "u");
    assert_eq!(app.check(Row::Entity(0)), Check::Unchecked);

    Ok(())
}

#[test]
fn the_review_warns_about_a_target_that_may_hold_data() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-review-warning")?;

    press(&mut app, "a");
    press(&mut app, "d");
    let safe = screen_text(&mut app)?;
    press(&mut app, "x");

    press(&mut app, "jj y");
    press(&mut app, "d");
    let review = screen_text(&mut app)?;

    assert!(!safe.contains("Warning"), "{safe}");
    assert!(
        review.contains("Warning, these may hold data you want:"),
        "{review}"
    );

    assert!(review.contains("  Sample: Sample keep"), "{review}");

    Ok(())
}

#[test]
fn clean_with_nothing_checked_says_how_to_check_until_the_next_key() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-nothing-checked")?;

    assert_eq!(press(&mut app, "d"), Request::Nothing);
    assert_eq!(app.screen, Screen::Browse);
    let notice = screen_text(&mut app)?;

    assert!(
        notice.contains("Nothing is checked: Space checks the row, a every safe target"),
        "{notice}"
    );

    assert_eq!(
        style_of(&mut app, "Nothing is checked", "Nothing is checked")?,
        Some(Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD))
    );

    press(&mut app, "j");
    let next = screen_text(&mut app)?;

    assert!(!next.contains("Nothing is checked"), "{next}");
    assert!(next.contains("Space check"), "{next}");

    Ok(())
}

#[test]
fn a_refused_or_failed_item_shows_its_reason_and_the_run_ends_in_red() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-refused-row")?;
    app.screen = ended(
        2,
        vec![
            ItemOutcome {
                entity_id: String::from("sample"),
                target_id: String::from("cache"),
                action: Action::RunTool {
                    argv: vec![String::from("tool"), String::from("prune")],
                },
                outcome: Outcome::Refused {
                    refusal: Refusal::NotOffered,
                },
            },
            ItemOutcome {
                entity_id: String::from("sample"),
                target_id: String::from("keep"),
                action: Action::RunTool {
                    argv: vec![String::from("tool"), String::from("wipe")],
                },
                outcome: Outcome::Failed {
                    message: String::from("exit status 1"),
                },
            },
        ],
        None,
    );

    let screen = screen_text(&mut app)?;

    assert!(
        has_line(
            &screen,
            &[
                "sample/cache",
                "refused",
                "the scan no longer offers this item: run_tool tool prune"
            ]
        ),
        "{screen}"
    );

    assert!(screen.contains("Finished, 0 of 2 cleaned, "), "{screen}");
    assert!(screen.contains("2 items refused or failed"), "{screen}");

    for (line, text, modifier) in [
        ("sample/cache", "refused", Modifier::BOLD),
        ("sample/cache", "run_tool", Modifier::empty()),
        ("sample/keep", "failed", Modifier::BOLD),
        ("sample/keep", "run_tool", Modifier::empty()),
        ("refused or failed", "2 items", Modifier::BOLD),
    ] {
        assert_eq!(
            style_of(&mut app, line, text)?,
            Some(Style::new().fg(Color::LightRed).add_modifier(modifier)),
            "{line}: {text}"
        );
    }

    Ok(())
}

#[test]
fn an_80_column_result_shows_why_the_run_stopped_and_why_an_item_failed() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-narrow-result")?;
    app.screen = ended(
        2,
        vec![ItemOutcome {
            entity_id: String::from("npm"),
            target_id: String::from("cache"),
            action: Action::Delete {
                path: PathBuf::from("/home/alice/.npm/_cacache/content-v2"),
            },
            outcome: Outcome::Failed {
                message: String::from("Permission denied (os error 13)"),
            },
        }],
        Some(String::from(
            "cannot write the operations log `/home/alice/.local/state/purga/operations.log`: No space left on device (os error 28)",
        )),
    );

    let screen = screen_at(&mut app, 80, 10)?;

    assert!(screen.contains("No space left on device"), "{screen}");
    assert!(screen.contains("Permission denied"), "{screen}");

    Ok(())
}

#[test]
fn every_screen_keeps_its_key_text_from_small_to_large_terminals() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-sizes")?;
    press(&mut app, "a");

    for (width, height) in [(30, 10), (80, 24), (220, 60)] {
        app.screen = Screen::Browse;
        let browse = screen_at(&mut app, width, height)?;

        press(&mut app, "d");
        let review = screen_at(&mut app, width, height)?;

        applied(press(&mut app, "y"))?;
        app.screen = ended(1, Vec::new(), None);
        let clean = screen_at(&mut app, width, height)?;

        let size = format!("{width}x{height}");

        assert!(browse.contains("Sample"), "{size}\n{browse}");
        assert!(review.contains("y clean"), "{size}\n{review}");
        assert!(review.contains("back"), "{size}\n{review}");
        assert!(clean.contains("Finished"), "{size}\n{clean}");

        assert!(browse.contains("? help"), "{size}\n{browse}");
        assert!(browse.contains("q quit"), "{size}\n{browse}");

        assert_eq!(browse.contains("Items"), width >= 70, "{size}\n{browse}");
        assert_eq!(browse.contains("Risk"), width >= 50, "{size}\n{browse}");
    }

    Ok(())
}

#[test]
fn the_clean_table_reads_target_size_result_and_action_from_the_left() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-clean-wide")?;
    app.screen = ended(
        1,
        vec![ItemOutcome {
            entity_id: String::from("sample"),
            target_id: String::from("store"),
            action: Action::RunTool {
                argv: vec![String::from("tool"), String::from("prune")],
            },
            outcome: Outcome::Cleaned { size_bytes: None },
        }],
        None,
    );

    let wide = screen_at(&mut app, 160, 20)?;
    let row = wide
        .lines()
        .find(|line| line.contains("sample/store"))
        .ok_or("no row")?;

    assert!(
        has_line(
            row,
            &["sample/store", "unknown", "cleaned", "run_tool tool prune"]
        ),
        "{wide}"
    );

    assert!(row.starts_with("│sample/store"), "{wide}");
    assert!(!row.contains("size unknown"), "{wide}");
    assert!(
        wide.contains("Finished, 1 of 1 cleaned, size unknown freed"),
        "{wide}"
    );

    app.screen = ended(
        1,
        vec![ItemOutcome {
            entity_id: String::from("sample"),
            target_id: String::from("cache"),
            action: Action::RunTool {
                argv: vec![String::from("tool"), String::from("prune")],
            },
            outcome: Outcome::Cleaned {
                size_bytes: Some(8192),
            },
        }],
        None,
    );

    let known = screen_at(&mut app, 160, 20)?;
    assert!(
        has_line(&known, &["sample/cache", "8.0 KiB", "cleaned"]),
        "{known}"
    );

    Ok(())
}

/// A size-unknown target declared before an empty one.
const UNKNOWN_THEN_EMPTY: &str = "\
schema: 1
id: sample
kind: toolchain
name: Sample
detect: always
targets:
  - id: tool
    label: Sample tool
    description: A cache the sample tool cleans itself.
    risk: safe
    os: [linux]
    select: none
    clean:
      run_tool: [apt-get, clean]
  - id: cache
    label: Sample cache
    description: Files the sample tool downloads again.
    risk: safe
    os: [linux]
    select:
      path: \"{cache}/sample\"
    clean: delete
";

/// One target of each risk `a` must tell apart.
const THREE_RISKS: &str = "\
schema: 1
id: sample
kind: toolchain
name: Sample
detect: always
targets:
  - id: safe
    label: Sample downloads
    description: Files the sample tool downloads again.
    risk: safe
    os: [linux]
    select:
      path: \"{cache}/safe\"
    clean: delete
  - id: risky
    label: Sample builds
    description: Files the sample tool may need again.
    risk: risky
    os: [linux]
    select:
      path: \"{cache}/risky\"
    clean: delete
  - id: unsafe
    label: Sample notes
    description: Files the user may want.
    risk: unsafe
    os: [linux]
    select:
      path: \"{cache}/unsafe\"
    clean: delete
";

#[test]
fn a_checks_only_the_safe_targets() -> TestResult {
    let home = home("tui-a-safe")?;
    for name in ["safe", "risky", "unsafe"] {
        write(&home.join(format!(".cache/{name}/blob")), "0123456789")?;
    }

    let host = FakeHost::new(&home);
    let report = detect::scan(&catalog(THREE_RISKS), &host, &Validator::for_host(&host));
    let mut app = App::new(report, Vec::new());

    press(&mut app, "a");

    assert_eq!(app.checked_targets(), [(0, 0)]);

    assert_eq!(
        style_of(&mut app, "Sample builds", "risky")?,
        Some(Style::new().fg(Color::Yellow))
    );

    assert_eq!(
        style_of(&mut app, "Sample notes", "unsafe")?,
        Some(Style::new().fg(Color::LightRed))
    );

    Ok(())
}

/// Size and name each put every level in an order unlike the scan's, and the names mix
/// upper and lower case, so a sort that minded case would give yet another order.
fn sortable(test: &str) -> Result<App, Box<dyn std::error::Error>> {
    let home = home(test)?;
    for name in ["safe", "risky", "unsafe"] {
        write(&home.join(format!(".cache/{name}/blob")), "0123456789")?;
    }

    let host = FakeHost::new(&home);
    let mut report = detect::scan(&catalog(THREE_RISKS), &host, &Validator::for_host(&host));
    let sample = report.entities.first_mut().ok_or("no entity")?;
    for (target, size) in sample.targets.iter_mut().zip([30, 10, 20]) {
        let item = target.items.first_mut().ok_or("no item")?;
        item.size_bytes = Some(size);
    }

    let builds = sample.targets.get_mut(1).ok_or("no target")?;
    builds.label = String::from("sample builds");

    let mut another = sample.clone();
    another.name = String::from("another");
    another.targets.truncate(1);

    let target = another.targets.first_mut().ok_or("no target")?;
    target.risk = Risk::Protected;

    let mut second = target.items.first().ok_or("no item")?.clone();
    second.action = Action::Delete {
        path: home.join(".cache").join("Zzz"),
    };

    second.size_bytes = Some(5);
    target.items.insert(0, second);

    let first = target.items.last_mut().ok_or("no item")?;
    first.size_bytes = Some(70);

    report.entities.push(another);

    let mut app = App::new(report, Vec::new());
    press(&mut app, "jl");

    Ok(app)
}

type Step = (
    &'static str,
    &'static str,
    [usize; 2],
    [usize; 3],
    [usize; 2],
);

#[test]
fn s_changes_the_column_and_keeps_the_direction_capital_s_turns_it_around() -> TestResult {
    let mut app = sortable("tui-sort")?;

    // Keys and column title, then the order of the entities, of `Sample`'s
    //  targets and of `another`'s items.
    let steps: [Step; 6] = [
        ("", "Size ▼", [1, 0], [0, 2, 1], [1, 0]),
        ("s", "Risk ▼", [1, 0], [2, 1, 0], [0, 1]),
        ("S", "Risk ▲", [0, 1], [0, 1, 2], [0, 1]),
        ("Ss", "Name ▼", [0, 1], [2, 0, 1], [0, 1]),
        ("S", "Name ▲", [1, 0], [1, 0, 2], [1, 0]),
        ("s", "Size ▲", [0, 1], [1, 2, 0], [0, 1]),
    ];

    for (keys, column, entities, targets, items) in steps {
        press(&mut app, keys);

        let rows = app.rows();
        let screen = screen_at(&mut app, 140, 20)?;

        assert!(screen.contains("s sort"), "{keys}\n{screen}");
        assert!(screen.contains(column), "{keys}\n{screen}");
        assert_eq!(screen.matches(['▼', '▲']).count(), 1, "{keys}\n{screen}");
        assert!(screen.contains("S reverse"), "{keys}\n{screen}");

        let order =
            |pick: fn(&Row) -> Option<usize>| rows.iter().filter_map(pick).collect::<Vec<_>>();

        assert_eq!(
            order(|row| match row {
                Row::Entity(entity) => Some(*entity),
                _ => None,
            }),
            entities,
            "{keys}"
        );

        assert_eq!(
            order(|row| match row {
                Row::Target(0, target) => Some(*target),
                _ => None,
            }),
            targets,
            "{keys}"
        );

        assert_eq!(
            order(|row| match row {
                Row::Item(1, 0, item) => Some(*item),
                _ => None,
            }),
            items,
            "{keys}"
        );
    }

    Ok(())
}

#[test]
fn s_and_capital_s_keep_the_cursor_on_its_row() -> TestResult {
    let mut app = sortable("tui-sort-cursor")?;

    for key in ["S", "ss"] {
        let before = app.table.selected();
        press(&mut app, key);

        let selected = app
            .table
            .selected()
            .and_then(|index| app.rows().get(index).copied());

        assert_ne!(app.table.selected(), before, "{key}");
        assert_eq!(selected, Some(Row::Target(1, 0)), "{key}");
    }

    Ok(())
}

#[test]
fn a_rescan_keeps_the_order() -> TestResult {
    let Scanned { mut app, host, .. } = scanned("tui-sort-rescan")?;
    press(&mut app, "sS");

    let mut app = tui::rescan(&host, &app, &mut |_| Ok(()));

    let screen = screen_at(&mut app, 140, 20)?;
    assert!(screen.contains("Risk ▲"), "{screen}");

    Ok(())
}

#[test]
fn the_details_draw_a_code_span_in_cyan_without_its_backticks() -> TestResult {
    let home = home("tui-code-spans")?;
    for name in ["safe", "risky", "unsafe"] {
        write(&home.join(format!(".cache/{name}/blob")), "0123456789")?;
    }

    let host = FakeHost::new(&home);
    let described = |description: &str| {
        let yaml = THREE_RISKS.replace(
            "description: Files the sample tool downloads again.",
            &format!("description: \"{description}\""),
        );

        let mut app = App::new(
            detect::scan(&catalog(&yaml), &host, &Validator::for_host(&host)),
            Vec::new(),
        );

        press(&mut app, "j");

        app
    };

    let mut app = described("Kept under `~/.var/app`. Run `flatpak uninstall` first.");
    let shown = screen_text(&mut app)?;
    assert!(
        shown.contains("Kept under ~/.var/app. Run flatpak uninstall first."),
        "{shown}"
    );

    assert_eq!(
        style_of(&mut app, "Kept under", "~/.var/app")?,
        Some(Style::new().fg(Color::Cyan))
    );

    assert_eq!(
        style_of(&mut app, "Kept under", "Kept under")?,
        Some(Style::new().fg(Color::Reset))
    );

    assert_eq!(
        style_of(&mut app, "Kept under", ". Run")?,
        Some(Style::new().fg(Color::Reset))
    );

    assert_eq!(
        style_of(&mut app, "Kept under", " first.")?,
        Some(Style::new().fg(Color::Reset))
    );

    let mut app = described("A lone ` stays.");
    let shown = screen_text(&mut app)?;
    assert!(shown.contains("A lone ` stays."), "{shown}");

    let mut app = described("Use `cache`, a lone ` stays.");
    let shown = screen_text(&mut app)?;
    assert!(shown.contains("Use cache, a lone ` stays."), "{shown}");

    assert_eq!(
        style_of(&mut app, "Use cache", "cache")?,
        Some(Style::new().fg(Color::Cyan))
    );

    let mut app = described("Run `flatpak\\nuninstall` first.");
    let shown = screen_text(&mut app)?;
    assert!(shown.contains("│Run flatpak "), "{shown}");
    assert!(shown.contains("│uninstall first."), "{shown}");

    assert_eq!(
        style_of(&mut app, "Run flatpak", "flatpak")?,
        Some(Style::new().fg(Color::Cyan))
    );

    assert_eq!(
        style_of(&mut app, "uninstall first.", "uninstall")?,
        Some(Style::new().fg(Color::Cyan))
    );

    let mut app = described("Keep `a``b` here.");
    let shown = screen_text(&mut app)?;
    assert!(shown.contains("Keep a``b here."), "{shown}");

    let mut app = described("Keep ``x` here.");
    let shown = screen_text(&mut app)?;
    assert!(shown.contains("Keep ``x` here."), "{shown}");

    let mut app = described("Keep ``a`b`` here.");
    let shown = screen_text(&mut app)?;
    assert!(shown.contains("Keep a`b here."), "{shown}");

    assert_eq!(
        style_of(&mut app, "Keep a`b", "a`b")?,
        Some(Style::new().fg(Color::Cyan))
    );

    let ended = screen_at(&mut described("Files.\\n"), 100, 20)?;
    assert_eq!(ended, screen_at(&mut described("Files."), 100, 20)?);

    let spanned = screen_at(&mut described("Run `cargo`"), 100, 20)?;
    for trailing in ["Run `cargo\\n`", "Run `cargo\\n `"] {
        assert_eq!(
            screen_at(&mut described(trailing), 100, 20)?,
            spanned,
            "{trailing}"
        );
    }

    for trailing in ["Files.\\n\\n", "Files.\\n ", "Files.\\r\\n"] {
        assert_eq!(
            screen_at(&mut described(trailing), 100, 20)?,
            ended,
            "{trailing}"
        );
    }

    Ok(())
}

#[test]
fn space_on_a_partly_checked_entity_checks_the_rest() -> TestResult {
    let home = home("tui-partly")?;
    for name in ["safe", "risky", "unsafe"] {
        write(&home.join(format!(".cache/{name}/blob")), "0123456789")?;
    }

    let host = FakeHost::new(&home);
    let report = detect::scan(&catalog(THREE_RISKS), &host, &Validator::for_host(&host));
    let mut app = App::new(report, Vec::new());

    press(&mut app, "j k y");

    assert_eq!(app.check(Row::Entity(0)), Check::Checked);

    Ok(())
}

#[test]
fn space_on_an_entity_asks_before_it_checks_an_unsafe_target() -> TestResult {
    let home = home("tui-entity-unsafe")?;
    for name in ["safe", "risky", "unsafe"] {
        write(&home.join(format!(".cache/{name}/blob")), "0123456789")?;
    }

    let host = FakeHost::new(&home);
    let report = detect::scan(&catalog(THREE_RISKS), &host, &Validator::for_host(&host));
    let mut app = App::new(report, Vec::new());

    press(&mut app, "jjj kkk ");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Entity(0)), Check::Checked);

    press(&mut app, " ");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Entity(0)), Check::Unchecked);

    press(&mut app, " ");
    assert_eq!(app.screen, Screen::ConfirmUnsafe { entity: 0 });
    assert_eq!(app.check(Row::Entity(0)), Check::Unchecked);

    let asked = screen_text(&mut app)?;
    for line in [
        "Check \"Sample\"?",
        "Warning, these may hold data you want:",
        "Sample: Sample notes",
        "y checks it, Esc goes back",
    ] {
        assert!(asked.contains(line), "{asked}");
    }

    assert!(!asked.contains("Sample: Sample builds"), "{asked}");

    press(&mut app, "n");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Entity(0)), Check::Unchecked);

    press(&mut app, " y");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Entity(0)), Check::Checked);

    press(&mut app, "  н");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Entity(0)), Check::Checked);

    Ok(())
}

#[test]
fn a_click_opens_the_unsafe_question_at_its_top() -> TestResult {
    let home = home("tui-unsafe-click")?;
    for name in ["safe", "risky", "unsafe"] {
        write(&home.join(format!(".cache/{name}/blob")), "0123456789")?;
    }

    let host = FakeHost::new(&home);
    let report = detect::scan(&catalog(THREE_RISKS), &host, &Validator::for_host(&host));
    let mut app = App::new(report, Vec::new());

    screen_at(&mut app, 60, 7)?;
    press(&mut app, "A");

    screen_at(&mut app, 60, 7)?;
    press(&mut app, "j");
    app.handle(KeyEvent::from(KeyCode::Esc));
    assert_eq!(app.box_scroll, 1);

    screen_at(&mut app, 60, 7)?;
    mouse(&mut app, LEFT, 1, 2);
    assert_eq!(app.screen, Screen::ConfirmUnsafe { entity: 0 });
    assert_eq!(app.box_scroll, 0);

    Ok(())
}

#[test]
fn a_target_of_unknown_size_comes_after_an_empty_one() -> TestResult {
    let home = home("tui-unknown-last")?;
    write(&home.join(".cache/sample"), "")?;

    let host = FakeHost::new(&home).with_program("apt-get");
    let report = detect::scan(
        &catalog(UNKNOWN_THEN_EMPTY),
        &host,
        &Validator::for_host(&host),
    );

    assert_eq!(
        App::new(report, Vec::new()).rows(),
        [Row::Entity(0), Row::Target(0, 1), Row::Target(0, 0)]
    );

    Ok(())
}

#[test]
fn the_largest_target_comes_first() -> TestResult {
    let cache_first = [Row::Entity(0), Row::Target(0, 0), Row::Target(0, 1)];
    let keep_first = [Row::Entity(0), Row::Target(0, 1), Row::Target(0, 0)];

    for (test, cache, keep, order) in [
        ("tui-cache-first", 64 * 1024, 1, cache_first),
        ("tui-keep-first", 1, 64 * 1024, keep_first),
    ] {
        let home = home(test)?;
        write(&home.join(".cache/sample/blob"), &"x".repeat(cache))?;
        write(&home.join(".cache/keep/blob"), &"x".repeat(keep))?;

        let host = FakeHost::new(&home);
        let report = detect::scan(&catalog(TWO_TARGETS), &host, &Validator::for_host(&host));

        assert_eq!(App::new(report, Vec::new()).rows(), order, "{test}");
    }

    Ok(())
}

#[test]
fn space_unchecks_an_entity_whose_protected_target_stays_unchecked() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-entity-uncheck")?;

    press(&mut app, " ");
    assert_eq!(app.check(Row::Entity(0)), Check::Partly);

    press(&mut app, " ");
    assert_eq!(app.check(Row::Entity(0)), Check::Unchecked);
    assert_eq!(app.checked_targets(), []);

    Ok(())
}

#[test]
fn skipped_definition_files_show_in_yellow() -> TestResult {
    let Scanned { app, .. } = scanned("tui-skipped-definitions")?;
    let mut app = App::new(app.report, vec![String::from("broken.yaml: bad key")]);

    assert!(screen_text(&mut app)?.contains("1 definition file"));

    assert_eq!(
        style_of(&mut app, "skipped, purga lint", "1 definition file")?,
        Some(Style::new().fg(Color::Yellow))
    );

    Ok(())
}

/// A target with a known size beside one a tool cleans, whose size is unknown.
const KNOWN_AND_UNKNOWN: &str = "\
schema: 1
id: sample
kind: toolchain
name: Sample
detect: always
targets:
  - id: cache
    label: Sample cache
    description: Files the sample tool downloads again.
    risk: safe
    os: [linux]
    select:
      path: \"{cache}/sample\"
    clean: delete
  - id: store
    label: Sample store
    description: Files the sample tool prunes itself.
    risk: safe
    os: [linux]
    select: none
    clean:
      run_tool: [nix-collect-garbage]
";

#[test]
fn a_narrow_tree_shortens_the_size_words() -> TestResult {
    let home = home("tui-compact-size")?;
    write(&home.join(".cache/sample/blob"), "0123456789")?;

    let host = FakeHost::new(&home).with_program("nix-collect-garbage");
    let report = detect::scan(
        &catalog(KNOWN_AND_UNKNOWN),
        &host,
        &Validator::for_host(&host),
    );

    let mut app = App::new(report, Vec::new());

    let wide = screen_at(&mut app, 100, 20)?;
    assert!(has_line(&wide, &["▾ Sample", "at least "]), "{wide}");
    assert!(wide.contains("size unknown"), "{wide}");

    let narrow = screen_at(&mut app, 30, 20)?;
    assert!(has_line(&narrow, &["▾ Sample", "≥"]), "{narrow}");
    assert!(
        narrow
            .lines()
            .filter(|line| line.contains("▾ Sample"))
            .all(|line| !line.contains("at least")),
        "{narrow}"
    );

    assert!(narrow.contains("unknown"), "{narrow}");
    assert!(!narrow.contains("size unknown"), "{narrow}");

    Ok(())
}

#[test]
fn a_target_with_two_checked_items_counts_once() -> TestResult {
    let home = home("tui-two-items")?;
    write(&home.join(".cache/sample/one/blob"), "1")?;
    write(&home.join(".cache/sample/two/blob"), "2")?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: r#"{ children: { dir: "{cache}/sample" } }"#,
        ..Sample::default()
    }
    .yaml();

    let report = detect::scan(&catalog(&yaml), &host, &Validator::for_host(&host));
    let mut app = App::new(report, Vec::new());

    press(&mut app, " ");
    assert_eq!(app.checked_items().len(), 2);
    assert_eq!(app.checked_targets(), [(0, 0)]);

    press(&mut app, "d");
    let review = screen_text(&mut app)?;
    assert!(review.contains("delete: 2 items"), "{review}");

    Ok(())
}

#[test]
fn a_long_clean_shows_its_last_items_and_its_problems() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-clean-tail")?;
    let finished = (0..30)
        .map(|number| ItemOutcome {
            entity_id: String::from("sample"),
            target_id: format!("target{number}"),
            action: Action::RunTool {
                argv: vec![String::from("tool"), String::from("prune")],
            },
            outcome: if number == 0 {
                Outcome::Refused {
                    refusal: Refusal::NotOffered,
                }
            } else {
                Outcome::Cleaned { size_bytes: None }
            },
        })
        .collect();

    app.screen = ended(30, finished, None);
    let screen = screen_text(&mut app)?;

    assert!(screen.contains("sample/target29 "), "{screen}");
    assert!(!screen.contains("sample/target1 "), "{screen}");
    assert!(
        has_line(&screen, &["sample/target0 ", "refused"]),
        "{screen}"
    );

    Ok(())
}

/// A target cleaned by `apt-get clean` under `sudo`.
fn elevated_yaml() -> String {
    Sample {
        elevate: true,
        select: "none",
        clean: "{ run_tool: [apt-get, clean] }",
        ..Sample::default()
    }
    .yaml()
}

/// The one item of [`elevated_yaml`].
fn elevated_selection() -> Selection {
    Selection {
        schema: 1,
        items: vec![SelectedItem {
            entity_id: String::from("sample"),
            target_id: String::from("cache"),
            action: Action::RunTool {
                argv: vec![String::from("apt-get"), String::from("clean")],
            },
        }],
        protected_overrides: Vec::new(),
    }
}

#[test]
fn a_target_cleaned_under_sudo_says_so() -> TestResult {
    let home = home("tui-elevated-details")?;
    let host = FakeHost::new(&home);
    let report = detect::scan(
        &catalog(&elevated_yaml()),
        &host,
        &Validator::for_host(&host),
    );

    let mut app = App::new(report, Vec::new());

    press(&mut app, "j");
    let text = screen_at(&mut app, 300, 20)?;

    assert!(text.contains(", needs sudo"), "{text}");

    Ok(())
}

#[test]
fn a_cancelled_or_missing_sudo_cleans_nothing_and_says_so_plainly() -> TestResult {
    let home = home("tui-no-sudo")?;
    let mut host = FakeHost::new(&home);
    host.sudo = Err(ToolError::Status(String::from("exit status: 1")));

    write(&definitions(&home).join("sample.yaml"), &elevated_yaml())?;

    let run = tui::clean(
        &elevated_selection(),
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |_| Ok(ControlFlow::Continue(())),
    )?;

    assert_eq!(run.finished, []);
    assert_eq!(
        run.stopped.as_deref(),
        Some("sudo did not give permission, so nothing was cleaned.")
    );

    assert_eq!(host.sudo_prompts.get(), 1);
    assert_eq!(host.runs.borrow().len(), 0);

    host.sudo = Err(ToolError::Start(String::from("No such file or directory")));
    let run = tui::clean(
        &elevated_selection(),
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |_| Ok(ControlFlow::Continue(())),
    )?;

    assert_eq!(
        run.stopped.as_deref(),
        Some("sudo could not run, so nothing was cleaned: cannot start: No such file or directory")
    );

    assert_eq!(host.runs.borrow().len(), 0);

    Ok(())
}

#[test]
fn a_real_clean_shows_what_it_freed() -> TestResult {
    let Scanned { mut app, host, .. } = scanned("tui-freed")?;

    let selection = applied(press(&mut app, "ady"))?;
    app.screen = Screen::Clean(tui::clean(
        &selection,
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |_| Ok(ControlFlow::Continue(())),
    )?);

    let text = screen_text(&mut app)?;

    assert!(text.contains("Finished, 1 of 1 cleaned, "), "{text}");
    assert!(text.contains(" freed"), "{text}");
    assert!(!text.contains(" 0 B freed"), "{text}");
    assert!(!text.contains("size unknown"), "{text}");

    Ok(())
}

#[test]
fn open_on_an_item_does_nothing_so_close_goes_to_its_target() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-open-item")?;

    press(&mut app, "jljlh");

    assert_eq!(app.table.selected(), Some(1));

    Ok(())
}

#[test]
fn a_clean_needing_no_sudo_never_asks_for_it() -> TestResult {
    let Scanned { mut app, host, .. } = scanned("tui-no-sudo-needed")?;

    let selection = applied(press(&mut app, "ady"))?;
    let run = tui::clean(
        &selection,
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |_| Ok(ControlFlow::Continue(())),
    )?;

    assert_eq!(run.finished.len(), 1);
    assert_eq!(run.stopped, None);
    assert_eq!(host.sudo_prompts.get(), 0);

    Ok(())
}

// `/dev/full` opens, then fails every write with `ENOSPC`.
//  https://github.com/torvalds/linux/blob/7d0a66e4bb9081d75c82ec4957c50034cb0ea449/drivers/char/mem.c#L550-L554
#[cfg(target_os = "linux")]
#[test]
fn a_clean_that_cannot_write_its_log_keeps_what_finished() -> TestResult {
    let home = home("tui-log-full")?;
    write(&home.join(".cache/sample/one/blob"), "1")?;
    write(&home.join(".cache/sample/two/blob"), "2")?;

    let state = home.join(".local/state/purga");
    std::fs::create_dir_all(&state)?;
    std::os::unix::fs::symlink("/dev/full", state.join("operations.log"))?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: r#"{ children: { dir: "{cache}/sample" } }"#,
        ..Sample::default()
    }
    .yaml();

    let item = |name: &str| SelectedItem {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: Action::Delete {
            path: home.join(".cache/sample").join(name),
        },
    };

    let selection = Selection {
        schema: 1,
        items: vec![item("one"), item("two")],
        protected_overrides: Vec::new(),
    };

    write(&definitions(&home).join("sample.yaml"), &yaml)?;

    let run = tui::clean(
        &selection,
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |_| Ok(ControlFlow::Continue(())),
    )?;

    assert_eq!(run.finished.len(), 1);
    assert_eq!(run.total, 2);
    assert!(
        run.stopped
            .as_deref()
            .is_some_and(|message| message.starts_with("the run stopped: ")),
        "{run:?}"
    );

    Ok(())
}

#[test]
fn the_clean_shows_the_run_before_each_item() -> TestResult {
    let home = home("tui-clean-shown")?;
    write(&home.join(".cache/sample/one/blob"), "1")?;
    write(&home.join(".cache/sample/two/blob"), "2")?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: r#"{ children: { dir: "{cache}/sample" } }"#,
        ..Sample::default()
    }
    .yaml();

    write(&definitions(&home).join("sample.yaml"), &yaml)?;

    let item = |name: &str| SelectedItem {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: Action::Delete {
            path: home.join(".cache/sample").join(name),
        },
    };

    let selection = Selection {
        schema: 1,
        items: vec![item("one"), item("two")],
        protected_overrides: Vec::new(),
    };

    let mut shown = Vec::new();
    let run = tui::clean(
        &selection,
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |run| {
            shown.push(run.clone());

            Ok(ControlFlow::Continue(()))
        },
    )?;

    let first = run.finished.first().cloned().ok_or("no outcome")?;
    let running = |finished: Vec<ItemOutcome>, name: &str| CleanRun {
        finished,
        now: Some(item(name)),
        stopped: None,
        total: 2,
    };

    assert_eq!(
        shown,
        [running(Vec::new(), "one"), running(vec![first], "two")]
    );

    assert_eq!(run.now, None);

    Ok(())
}

#[test]
fn a_clean_stopped_halfway_leaves_the_rest_untouched_and_says_so() -> TestResult {
    let home = home("tui-clean-stopped")?;
    for name in ["one", "two", "three"] {
        write(&home.join(".cache/sample").join(name).join("blob"), name)?;
    }

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: r#"{ children: { dir: "{cache}/sample" } }"#,
        ..Sample::default()
    }
    .yaml();

    write(&definitions(&home).join("sample.yaml"), &yaml)?;

    let item = |name: &str| SelectedItem {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: Action::Delete {
            path: home.join(".cache/sample").join(name),
        },
    };

    let selection = Selection {
        schema: 1,
        items: vec![item("one"), item("two"), item("three")],
        protected_overrides: Vec::new(),
    };

    let run = tui::clean(
        &selection,
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |run| {
            Ok(if run.finished.is_empty() {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            })
        },
    )?;

    let outcomes: Vec<&Outcome> = run.finished.iter().map(|item| &item.outcome).collect();

    assert!(
        matches!(
            outcomes[..],
            [
                Outcome::Cleaned { .. },
                Outcome::Untouched,
                Outcome::Untouched
            ]
        ),
        "{outcomes:?}"
    );

    assert_eq!(
        run.stopped.as_deref(),
        Some("you stopped the run: 2 items untouched")
    );

    assert!(home.join(".cache/sample/two/blob").exists());
    assert!(home.join(".cache/sample/three/blob").exists());

    Ok(())
}

#[test]
fn the_keys_that_quit_stop_a_running_clean_and_others_do_not() -> TestResult {
    let Scanned { app, .. } = scanned("tui-clean-stop-keys")?;
    let key = |code: KeyCode, modifiers: KeyModifiers| KeyEvent::new(code, modifiers);

    assert!(app.stops(key(KeyCode::Char('q'), KeyModifiers::NONE)));
    assert!(app.stops(key(KeyCode::Esc, KeyModifiers::NONE)));
    assert!(app.stops(key(KeyCode::Char('c'), KeyModifiers::CONTROL)));

    assert!(!app.stops(key(KeyCode::Char('q'), KeyModifiers::CONTROL)));
    assert!(!app.stops(key(KeyCode::Char('j'), KeyModifiers::NONE)));

    Ok(())
}

#[test]
fn a_clean_whose_progress_cannot_be_drawn_still_returns_what_it_did() -> TestResult {
    let home = home("tui-clean-draw-fails")?;
    write(&home.join(".cache/sample/one/blob"), "1")?;
    write(&home.join(".cache/sample/two/blob"), "2")?;

    let host = FakeHost::new(&home);
    let yaml = Sample {
        select: r#"{ children: { dir: "{cache}/sample" } }"#,
        ..Sample::default()
    }
    .yaml();

    write(&definitions(&home).join("sample.yaml"), &yaml)?;

    let item = |name: &str| SelectedItem {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: Action::Delete {
            path: home.join(".cache/sample").join(name),
        },
    };

    let selection = Selection {
        schema: 1,
        items: vec![item("one"), item("two")],
        protected_overrides: Vec::new(),
    };

    let mut draws = 0;
    let run = tui::clean(
        &selection,
        &host,
        &mut || Ok(host.validate_sudo()),
        &mut |_| {
            draws += 1;

            Err(std::io::Error::other("the terminal is gone"))
        },
    )?;

    // The run goes on without a screen, and what it did comes back.
    assert_eq!(draws, 1);
    assert_eq!(run.finished.len(), 2);
    assert_eq!(run.stopped, None);
    assert!(!home.join(".cache/sample/two").exists());

    Ok(())
}

#[test]
fn a_running_clean_shows_its_progress_the_item_and_the_key_that_stops_it() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-clean-running")?;
    let item = |name: &str| SelectedItem {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: Action::Delete {
            path: PathBuf::from(format!("/home/alice/.cache/sample/{name}")),
        },
    };

    let cleaned = ItemOutcome {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: item("one").action,
        outcome: Outcome::Cleaned {
            size_bytes: Some(10),
        },
    };

    app.screen = Screen::Clean(CleanRun {
        finished: vec![cleaned],
        now: Some(item("two")),
        stopped: None,
        total: 2,
    });

    let screen = screen_text(&mut app)?;

    for text in [
        "purga, Progress",
        "Cleaning, 1 of 2 cleaned, 10 B freed",
        "sample/cache  delete /home/alice/.cache/sample/two",
        "q stops the run after this item",
    ] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }

    // Half of the 98 cells inside the border are filled, less the label's.
    let bar = screen
        .lines()
        .find(|line| line.contains('█'))
        .ok_or("no bar")?;

    assert!(bar.contains("1 of 2 done"), "{screen}");
    assert_eq!(bar.matches('█').count(), 43, "{screen}");

    app.screen = Screen::Clean(CleanRun {
        finished: Vec::new(),
        now: Some(item("one")),
        stopped: None,
        total: 2,
    });

    let screen = screen_text(&mut app)?;

    assert!(screen.contains("Nothing has finished yet."), "{screen}");

    // A path wider than the screen wraps, so its end, the item's name, shows:
    //  this one is 100 characters, so 2 of them go past the 98 inside the border.
    let long = "Code/Work/client-dashboard/packages/web-frontend/packages/web/node_modules";

    app.screen = Screen::Clean(CleanRun {
        finished: Vec::new(),
        now: Some(item(long)),
        stopped: None,
        total: 2,
    });

    let screen = screen_text(&mut app)?;

    assert!(
        screen.lines().any(|line| line.starts_with("│es ")),
        "{screen}"
    );

    // On a short terminal the panel shows the path's last rows.
    let deep = format!(
        "{}/tail",
        ["a", "b", "c", "d"].map(|name| name.repeat(120)).join("/")
    );

    app.screen = Screen::Clean(CleanRun {
        finished: Vec::new(),
        now: Some(item(&deep)),
        stopped: None,
        total: 2,
    });

    let short = screen_at(&mut app, 40, 9)?;

    assert!(short.contains("/tail"), "{short}");

    Ok(())
}

#[test]
fn a_stopped_clean_lists_what_it_left_and_what_went_wrong() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-clean-stopped-screen")?;
    let item = |name: &str| SelectedItem {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: Action::Delete {
            path: PathBuf::from(format!("/home/alice/.cache/sample/{name}")),
        },
    };

    let cleaned = ItemOutcome {
        entity_id: String::from("sample"),
        target_id: String::from("cache"),
        action: item("one").action,
        outcome: Outcome::Cleaned {
            size_bytes: Some(10),
        },
    };

    // A stopped run counts only what it cleaned, and lists the rest.
    let untouched = ItemOutcome {
        action: item("two").action,
        outcome: Outcome::Untouched,
        ..cleaned.clone()
    };

    app.screen = Screen::Clean(CleanRun {
        finished: vec![cleaned.clone(), untouched],
        now: None,
        stopped: Some(String::from("you stopped the run: 1 item untouched")),
        total: 2,
    });

    let screen = screen_text(&mut app)?;

    for text in [
        "Stopped, 1 of 2 cleaned, 10 B freed",
        "you stopped the run: 1 item untouched",
        "untouched  delete /home/alice/.cache/sample/two",
    ] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }

    assert_eq!(
        style_of(&mut app, "untouched  delete", "untouched")?,
        Some(
            Style::new()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD)
        )
    );

    // A stop after a failure says both, and a list longer than the screen
    //  gives its rows to what failed and what was cleaned before the rest.
    let failed = ItemOutcome {
        action: item("two").action,
        outcome: Outcome::Failed {
            message: String::from("Permission denied (os error 13)"),
        },
        ..cleaned.clone()
    };

    let rest = (0..30).map(|index| ItemOutcome {
        action: item(&format!("later-{index}")).action,
        outcome: Outcome::Untouched,
        ..cleaned.clone()
    });

    app.screen = Screen::Clean(CleanRun {
        finished: [cleaned.clone(), failed].into_iter().chain(rest).collect(),
        now: None,
        stopped: Some(String::from("you stopped the run: 30 items untouched")),
        total: 32,
    });

    let screen = screen_text(&mut app)?;

    for text in [
        "you stopped the run: 30 items untouched",
        "1 item refused or failed",
        "cleaned    delete /home/alice/.cache/sample/one",
        "failed     Permission denied",
    ] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }

    Ok(())
}

#[test]
fn an_item_of_a_protected_target_asks_first_too() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-protected-item")?;

    press(&mut app, "jjlj ");
    assert_eq!(
        app.screen,
        Screen::ConfirmProtected {
            entity: 0,
            target: 1
        }
    );

    assert_eq!(app.checked_items().len(), 0);

    Ok(())
}

#[test]
fn the_review_warns_about_an_unsafe_target_and_not_a_risky_one() -> TestResult {
    for (risk, warns) in [("unsafe", true), ("risky", false)] {
        let home = home(&format!("tui-{risk}-review"))?;
        write(&home.join(".cache/sample/blob"), "0123456789")?;

        let host = FakeHost::new(&home);
        let yaml = Sample {
            risk,
            ..Sample::default()
        }
        .yaml();

        let report = detect::scan(&catalog(&yaml), &host, &Validator::for_host(&host));
        let mut app = App::new(report, Vec::new());

        press(&mut app, "j d");
        let review = screen_text(&mut app)?;

        assert_eq!(
            review.contains("Warning, these may hold data you want:"),
            warns,
            "{risk}\n{review}"
        );

        assert_eq!(
            review.contains("  Sample: Sample cache"),
            warns,
            "{risk}\n{review}"
        );
    }

    Ok(())
}

#[test]
fn question_mark_lists_the_keys_until_a_key_other_than_up_or_down() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-help")?;

    press(&mut app, "?");
    assert_eq!(app.screen, Screen::Help);

    let help = screen_at(&mut app, 100, 40)?;

    assert!(help.contains("show the keys"));
    assert!(help.contains("collapse every row"), "{help}");
    assert!(help.contains("expand every row"), "{help}");
    assert!(help.contains("q, Esc, ctrl-c  quit"), "{help}");

    press(&mut app, "x");
    assert_eq!(app.screen, Screen::Browse);

    Ok(())
}

#[test]
fn a_symbol_typed_with_altgr_runs_its_rebound_key() -> TestResult {
    let Scanned { host, .. } = scanned("tui-altgr")?;
    write(&config_file(&host), "keys:\n  help: ['#']\n")?;

    let mut app = tui::scan(&host, &mut |_| Ok(()));
    let ctrl_alt = KeyModifiers::CONTROL | KeyModifiers::ALT;

    press(&mut app, "a");
    press(&mut app, "d");
    for letter in ['y', 'н'] {
        let request = app.handle(KeyEvent::new(KeyCode::Char(letter), ctrl_alt));
        assert_eq!(
            (request, &app.screen),
            (Request::Nothing, &Screen::ConfirmApply)
        );
    }

    press(&mut app, "n");
    app.handle(KeyEvent::new(KeyCode::Char('#'), ctrl_alt));
    assert_eq!(app.screen, Screen::Help);

    Ok(())
}

#[test]
fn a_rebound_key_runs_its_action_and_is_listed() -> TestResult {
    let Scanned { host, .. } = scanned("tui-rebound")?;
    write(
        &config_file(&host),
        "keys:\n  down: [n]\n  check: [c]\n  check_safe: [v]\n  quit: [x]\n",
    )?;

    let mut app = tui::scan(&host, &mut |_| Ok(()));

    press(&mut app, "d");
    let notice = screen_text(&mut app)?;
    assert!(
        notice.contains("Nothing is checked: c checks the row, v every safe target"),
        "{notice}"
    );

    press(&mut app, "j");
    assert_eq!(app.table.selected(), Some(0));

    press(&mut app, "n");
    assert_eq!(app.table.selected(), Some(1));

    let browse = screen_text(&mut app)?;
    assert!(browse.contains("n/Up move"), "{browse}");

    press(&mut app, "?");
    let help = screen_at(&mut app, 100, 40)?;
    assert!(help.contains("n               move down"), "{help}");
    assert!(help.contains("x               quit"), "{help}");

    app.screen = ended(1, Vec::new(), None);
    let done = screen_text(&mut app)?;
    assert!(done.contains("any key scans again, x quits"), "{done}");
    assert_eq!(press(&mut app, "q"), Request::Rescan);

    app.screen = ended(1, Vec::new(), None);
    assert_eq!(press(&mut app, "x"), Request::Quit);

    Ok(())
}

#[test]
fn a_rescan_reads_config_yaml_again() -> TestResult {
    let Scanned { host, .. } = scanned("tui-keys-file")?;
    let mut first = tui::scan(&host, &mut |_| Ok(()));
    assert_eq!(press(&mut first, "q"), Request::Quit);

    write(&config_file(&host), "keys:\n  quit: [x]\n")?;
    let mut app = tui::rescan(&host, &first, &mut |_| Ok(()));

    assert!(matches!(press(&mut app, "q"), Request::Nothing));
    assert!(matches!(press(&mut app, "x"), Request::Quit));

    Ok(())
}

/// The Bulgarian layout of `docs/tui/keys.md` puts `щ` on `y` and `н` on `k`, so a
/// refused file must not hand `н` back its built-in yes.
#[test]
fn a_rescan_with_a_refused_config_file_keeps_the_last_keys() -> TestResult {
    let Scanned { host, .. } = scanned("tui-keys-kept")?;
    write(
        &config_file(&host),
        "layouts:\n  - letters: \"нНкКщЩ\"\n    keys: \"kKuUyY\"\n",
    )?;

    let read = tui::scan(&host, &mut |_| Ok(()));
    write(&config_file(&host), "keys:\n  jump: [x]\n")?;

    let mut refused = tui::rescan(&host, &read, &mut |_| Ok(()));
    assert!(!matches!(press(&mut refused, "adн"), Request::Apply(_)));

    let mut refused = tui::rescan(&host, &read, &mut |_| Ok(()));
    assert!(matches!(press(&mut refused, "adщ"), Request::Apply(_)));

    let mut refused = tui::rescan(&host, &read, &mut |_| Ok(()));
    press(&mut refused, "?");
    let help = screen_text(&mut refused)?;
    assert!(
        help.contains(
            "config.yaml not used, its last good keys or the defaults hold: \"jump\" is not an action"
        ),
        "{help}"
    );

    Ok(())
}

#[test]
fn a_refused_reload_names_the_help_key_it_kept() -> TestResult {
    let Scanned { host, .. } = scanned("tui-keys-refused-help")?;
    write(&config_file(&host), "keys:\n  help: [h]\n")?;
    let read = tui::scan(&host, &mut |_| Ok(()));

    write(&config_file(&host), "keys:\n  jump: [x]\n")?;
    let mut refused = tui::rescan(&host, &read, &mut |_| Ok(()));

    let browse = screen_text(&mut refused)?;
    assert!(
        browse.contains("config.yaml not used, h says why"),
        "{browse}"
    );

    Ok(())
}

#[test]
fn a_refused_config_file_is_named_in_the_header_and_explained_in_the_help() -> TestResult {
    let Scanned { host, .. } = scanned("tui-keys-refused")?;
    write(&config_file(&host), "keys:\n  jump: [x]\n")?;
    let mut app = tui::scan(&host, &mut |_| Ok(()));

    let browse = screen_text(&mut app)?;
    assert!(
        browse.contains("config.yaml not used, ? says why"),
        "{browse}"
    );

    press(&mut app, "?");
    let help = screen_text(&mut app)?;
    assert!(
        help.contains(
            "config.yaml not used, its last good keys or the defaults hold: \"jump\" is not an action"
        ),
        "{help}"
    );

    assert!(!help.contains('`'), "{help}");

    Ok(())
}

#[test]
fn a_cyrillic_y_answers_both_questions() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-cyrillic-y")?;

    press(&mut app, "jj н");
    assert_eq!(app.check(Row::Target(0, 1)), Check::Checked);

    assert!(matches!(press(&mut app, "dн"), Request::Apply(_)));

    Ok(())
}

#[test]
fn a_long_key_list_keeps_a_gap_before_its_action() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-long-label")?;
    app = app.with_keys(Keymap::parse("keys:\n  clean: [enter, d, backspace, ж]\n"));

    press(&mut app, "?");
    let help = screen_at(&mut app, 100, 40)?;
    assert!(
        help.contains("Enter, d, Backspace, ж  review the checked items"),
        "{help}"
    );

    let safe = format!("{:<24}routine cleanup by clean --yes", "safe");
    assert!(help.contains(&safe), "{help}");
    assert!(help.contains("hard to recover"), "{help}");

    Ok(())
}

#[test]
fn help_taller_than_the_screen_scrolls_with_the_move_keys() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-help-scroll")?;
    let tail = "Nothing is cleaned until you press y on the review screen.";

    press(&mut app, "?k");
    let tall = screen_at(&mut app, 100, 40)?;
    assert!(tall.contains(" Help "), "{tall}");
    assert!(tall.contains(tail), "{tall}");

    let top = screen_at(&mut app, 100, 20)?;
    assert!(top.contains(" Help, Down shows more "), "{top}");
    assert!(top.contains("Down, j"), "{top}");
    assert!(!top.contains(tail), "{top}");

    press(&mut app, &"j".repeat(30));
    let bottom = screen_at(&mut app, 100, 20)?;

    assert!(bottom.contains(" Help "), "{bottom}");
    assert!(!bottom.contains("shows more"), "{bottom}");
    assert!(bottom.contains(tail), "{bottom}");

    press(&mut app, "k");
    let scrolled_up = screen_at(&mut app, 100, 20)?;
    assert!(scrolled_up.contains("shows more"), "{scrolled_up}");
    assert_eq!(app.screen, Screen::Help);

    press(&mut app, "x");
    assert_eq!(app.screen, Screen::Browse);

    press(&mut app, "?");
    let again = screen_at(&mut app, 100, 20)?;
    assert!(again.contains("Down, j"), "{again}");

    app = app.with_keys(Keymap::parse("keys:\n  down: [n]\n"));
    let rebound = screen_at(&mut app, 100, 20)?;
    assert!(rebound.contains(" Help, n shows more "), "{rebound}");

    press(&mut app, "n");
    let one_line = screen_at(&mut app, 100, 20)?;
    assert!(!one_line.contains("move down"), "{one_line}");
    assert!(one_line.contains("move up"), "{one_line}");

    Ok(())
}

#[test]
fn ctrl_c_quits_the_list_and_closes_an_open_box() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-ctrl-c")?;
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);

    for screen in [Screen::Browse, ended(1, Vec::new(), None)] {
        app.screen = screen.clone();
        assert_eq!(app.handle(ctrl_c), Request::Quit, "{screen:?}");
    }

    for screen in [
        Screen::ConfirmProtected {
            entity: 0,
            target: 1,
        },
        Screen::ConfirmApply,
        Screen::Help,
    ] {
        app.screen = screen.clone();
        assert_eq!(app.handle(ctrl_c), Request::Nothing, "{screen:?}");
        assert_eq!(app.screen, Screen::Browse, "{screen:?}");
    }

    app.screen = Screen::Browse;
    assert_eq!(press(&mut app, "c"), Request::Nothing);

    Ok(())
}

#[test]
fn a_plan_the_engine_refuses_cleans_nothing_and_says_why() -> TestResult {
    let Scanned { mut app, host, .. } = scanned("tui-refused-plan")?;

    let selection = applied(press(&mut app, "ady"))?;
    let gone = FakeHost::new(&host.home.join("missing"));

    let run = tui::clean(
        &selection,
        &gone,
        &mut || Ok(gone.validate_sudo()),
        &mut |_| Ok(ControlFlow::Continue(())),
    )?;

    assert_eq!(run.finished, []);
    assert!(
        run.stopped
            .as_deref()
            .is_some_and(|message| message.starts_with("nothing was changed: ")),
        "{run:?}"
    );

    assert!(host.home.join(".cache/sample/blob").exists());

    Ok(())
}

const LEFT: MouseEventKind = MouseEventKind::Down(MouseButton::Left);

/// Seconds apart, so no two calls make a double click.
fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) -> Request {
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    let time = Instant::now() + Duration::from_secs(CLOCK.fetch_add(10, Ordering::Relaxed));

    app.mouse(mouse_event(kind, column, row), time)
}

/// A left click at `time`, to make or miss a double click.
fn click(app: &mut App, column: u16, row: u16, time: Instant) {
    app.mouse(mouse_event(LEFT, column, row), time);
}

fn mouse_event(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn a_resize_draws_again_and_an_event_that_changes_nothing_does_not() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-events")?;
    let now = Instant::now();
    let mut release = KeyEvent::from(KeyCode::Char('j'));
    release.kind = KeyEventKind::Release;

    assert_eq!(app.event(Event::Resize(80, 24), now), Request::Nothing);
    assert_eq!(app.event(Event::FocusGained, now), Request::Unchanged);
    assert_eq!(app.event(Event::Key(release), now), Request::Unchanged);
    assert_eq!(app.table.selected(), Some(0));

    Ok(())
}

#[test]
fn the_wheel_moves_and_a_click_on_the_row_or_its_box_checks_it() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;

    press(&mut app, "d");
    assert!(app.nothing_checked);

    assert_eq!(
        mouse(&mut app, MouseEventKind::Moved, 20, top + 1),
        Request::Unchanged
    );

    assert_eq!(
        mouse(
            &mut app,
            MouseEventKind::Down(MouseButton::Right),
            20,
            top + 1,
        ),
        Request::Unchanged
    );

    assert!(app.nothing_checked);
    assert_eq!(app.table.selected(), Some(0));

    mouse(&mut app, MouseEventKind::ScrollDown, 0, top);
    assert_eq!(app.table.selected(), Some(1));
    assert!(!app.nothing_checked);

    mouse(&mut app, MouseEventKind::ScrollUp, 0, top);
    mouse(&mut app, MouseEventKind::ScrollUp, 0, top);
    assert_eq!(app.table.selected(), Some(0));

    let last = app.rows().len() - 1;
    for _ in 0..=last + 1 {
        mouse(&mut app, MouseEventKind::ScrollDown, 0, top);
    }

    assert_eq!(app.table.selected(), Some(last));
    mouse(&mut app, MouseEventKind::ScrollUp, 0, top);
    assert_eq!(app.table.selected(), Some(last - 1));

    mouse(&mut app, LEFT, 20, top + 1);
    assert_eq!(app.table.selected(), Some(1));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    mouse(&mut app, LEFT, 3, top + 1);
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);

    mouse(&mut app, LEFT, 3, top - 1);
    assert_eq!(app.table.selected(), Some(1));

    press(&mut app, "?");
    mouse(&mut app, LEFT, 3, top + 2);
    assert_eq!(app.table.selected(), Some(1));

    Ok(())
}

#[test]
fn a_click_on_the_fold_mark_opens_and_closes_the_row() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-fold")?;

    // Where `mark` is on the drawn screen, so the clicks follow what is
    //  drawn and not the columns `App::click` assumes.
    let drawn = |app: &mut App, mark: &str| -> Result<Position, Box<dyn std::error::Error>> {
        let text = screen_text(app)?;
        let (line, content) = text
            .lines()
            .enumerate()
            .find(|(_, content)| content.contains(mark))
            .ok_or(format!("no `{mark}` in\n{text}"))?;

        let column = content
            .find(mark)
            .map_or(0, |byte| content[..byte].chars().count());

        Ok(Position::new(u16::try_from(column)?, u16::try_from(line)?))
    };

    let target = drawn(&mut app, "▸ Sample cache")?;
    mouse(&mut app, LEFT, target.x, target.y);

    assert!(app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);
    assert_eq!(app.table.selected(), Some(1));

    let entity = drawn(&mut app, "▾ Sample ")?;
    mouse(&mut app, LEFT, entity.x, entity.y);

    assert!(!app.is_open(Row::Entity(0)));
    assert_eq!(app.rows(), [Row::Entity(0)]);
    assert_eq!(app.table.selected(), Some(0));

    Ok(())
}

#[test]
fn the_space_after_a_box_or_an_arrow_is_the_row() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-gaps")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;

    mouse(&mut app, LEFT, 7, top + 1);
    assert!(!app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    let first = Instant::now() + Duration::from_secs(3600);

    click(&mut app, 5, top + 1, first);
    click(&mut app, 5, top + 1, first + Duration::from_millis(100));
    assert!(app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    Ok(())
}

#[test]
fn a_double_click_opens_the_row_and_keeps_its_checks() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-double-click")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    let first = Instant::now();

    click(&mut app, 20, top + 1, first);
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    click(&mut app, 20, top + 1, first + Duration::from_millis(300));
    assert!(app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);

    click(&mut app, 20, top + 1, first + Duration::from_secs(5));
    click(&mut app, 20, top + 1, first + Duration::from_secs(6));
    assert!(app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);

    Ok(())
}

#[test]
fn a_third_quick_click_or_a_click_on_another_arrow_starts_over() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-third-click")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    let first = Instant::now();

    click(&mut app, 20, top + 1, first);
    click(&mut app, 20, top + 1, first + Duration::from_millis(150));
    click(&mut app, 20, top + 1, first + Duration::from_millis(300));

    assert!(app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    let Scanned { mut app, .. } = scanned("tui-click-between")?;
    screen_text(&mut app)?;

    click(&mut app, 20, top + 1, first);
    click(&mut app, 6, top + 2, first + Duration::from_millis(100));
    click(&mut app, 20, top + 1, first + Duration::from_millis(200));

    assert!(!app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);

    Ok(())
}

#[test]
fn a_double_click_on_a_protected_target_opens_it_without_asking() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-double-click-protected")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    let first = Instant::now();

    click(&mut app, 3, top + 1, first);
    click(&mut app, 20, top + 2, first + Duration::from_secs(5));
    assert_eq!(
        app.screen,
        Screen::ConfirmProtected {
            entity: 0,
            target: 1
        }
    );

    click(&mut app, 20, top + 2, first + Duration::from_millis(5300));
    assert_eq!(app.screen, Screen::Browse);
    assert!(app.is_open(Row::Target(0, 1)));

    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);
    assert_eq!(app.check(Row::Target(0, 1)), Check::Unchecked);

    Ok(())
}

#[test]
fn a_click_after_a_key_is_never_a_double_click() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-after-key")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    let first = Instant::now();

    click(&mut app, 20, top + 1, first);
    press(&mut app, "d");
    assert_eq!(app.screen, Screen::ConfirmApply);

    click(&mut app, 20, top + 1, first + Duration::from_millis(300));
    assert_eq!(app.screen, Screen::ConfirmApply);
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    Ok(())
}

#[test]
fn a_click_then_its_release_or_the_wheel_checks_the_row_once() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-release")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    let first = Instant::now();

    click(&mut app, 20, top + 1, first);

    let release = mouse_event(MouseEventKind::Up(MouseButton::Left), 20, top + 1);
    app.mouse(release, first + Duration::from_millis(80));

    let scroll = mouse_event(MouseEventKind::ScrollDown, 20, top + 1);
    app.mouse(scroll, first + Duration::from_millis(160));

    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);
    assert!(!app.is_open(Row::Target(0, 0)));
    assert_eq!(app.table.selected(), Some(2));

    Ok(())
}

#[test]
fn an_item_takes_a_click_anywhere_on_it_and_never_opens() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-item")?;
    press(&mut app, "jl");
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;

    assert_eq!(app.rows().get(2), Some(&Row::Item(0, 0, 0)));

    mouse(&mut app, LEFT, 8, top + 2);
    assert_eq!(app.table.selected(), Some(2));
    assert_eq!(app.check(Row::Item(0, 0, 0)), Check::Checked);

    let first = Instant::now();
    click(&mut app, 10, top + 2, first);
    assert_eq!(app.check(Row::Item(0, 0, 0)), Check::Unchecked);

    click(&mut app, 10, top + 2, first + Duration::from_millis(300));
    assert_eq!(app.check(Row::Item(0, 0, 0)), Check::Checked);
    assert!(!app.is_open(Row::Item(0, 0, 0)));

    Ok(())
}

#[test]
fn two_quick_clicks_on_a_box_check_and_uncheck_it() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-box-twice")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    let first = Instant::now();

    click(&mut app, 4, top + 1, first);
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    click(&mut app, 4, top + 1, first + Duration::from_millis(300));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);
    assert!(!app.is_open(Row::Target(0, 0)));

    let later = first + Duration::from_secs(10);
    click(&mut app, 0, top, later);
    assert_eq!(app.check(Row::Entity(0)), Check::Partly);

    click(&mut app, 0, top, later + Duration::from_millis(300));
    assert_eq!(app.check(Row::Entity(0)), Check::Unchecked);
    assert!(app.is_open(Row::Entity(0)));

    mouse(&mut app, LEFT, 6, top + 2);
    let screen = screen_text(&mut app)?;
    assert_eq!(app.rows().get(3), Some(&Row::Item(0, 1, 0)));

    // Both edges of the drawn box, so the click columns can't drift from the drawing.
    let item_line = screen.lines().nth(usize::from(top + 3)).unwrap_or_default();
    let box_start = item_line.find("[ ]").ok_or("no box on the item line")?;
    let first_column = u16::try_from(item_line[..box_start].chars().count())?;

    let asking = Screen::ConfirmProtected {
        entity: 0,
        target: 1,
    };

    for (seconds, column) in [(10, first_column), (20, first_column + 2)] {
        let time = later + Duration::from_secs(seconds);
        click(&mut app, column, top + 3, time);
        click(&mut app, column, top + 3, time + Duration::from_millis(300));
        assert_eq!(app.screen, asking, "column {column}");

        press(&mut app, "n");
    }

    Ok(())
}

#[test]
fn a_click_counts_columns_from_the_left_edge_of_the_tree() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-columns")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    app.table_area = Rect {
        x: 2,
        width: 40,
        ..app.table_area
    };

    mouse(&mut app, LEFT, 1, top + 1);
    mouse(&mut app, LEFT, 42, top + 1);
    assert_eq!(app.table.selected(), Some(0));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);

    mouse(&mut app, LEFT, 8, top + 1);
    assert!(app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);

    Ok(())
}

#[test]
fn the_mouse_outside_the_tree_changes_nothing() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-outside")?;
    screen_text(&mut app)?;
    let area = app.table_area;

    let below_rows = area.y + 1 + u16::try_from(app.rows().len())?;
    assert!(below_rows < area.bottom());

    press(&mut app, "d");
    for line in [area.y, below_rows, area.bottom()] {
        mouse(&mut app, LEFT, 20, line);
    }

    assert!(app.nothing_checked);
    assert!(app.checked_targets().is_empty());

    for (column, line) in [
        (0, area.y - 1),
        (20, area.bottom()),
        (area.right(), area.y + 1),
    ] {
        mouse(&mut app, MouseEventKind::ScrollDown, column, line);
    }

    assert_eq!(app.table.selected(), Some(0));
    assert!(app.nothing_checked);

    mouse(&mut app, LEFT, 20, area.y + 1);
    assert!(!app.nothing_checked);

    Ok(())
}

#[test]
fn a_double_click_holds_when_the_tree_scrolls_between_the_clicks() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-double-scrolled")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;
    let start = Instant::now();

    click(&mut app, 20, top + 1, start);
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    *app.table.offset_mut() = 1;
    click(&mut app, 20, top + 1, start + Duration::from_millis(100));
    assert!(app.is_open(Row::Target(0, 0)));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Unchecked);

    Ok(())
}

#[test]
fn a_click_finds_its_row_in_a_scrolled_tree_and_not_below_it() -> TestResult {
    let Scanned { mut app, .. } = scanned("tui-mouse-scrolled")?;
    screen_text(&mut app)?;
    let top = app.table_area.y + 1;

    mouse(&mut app, LEFT, 20, top + 3);
    assert_eq!(app.table.selected(), Some(0));
    assert_eq!(app.check(Row::Entity(0)), Check::Unchecked);

    *app.table.offset_mut() = 1;
    mouse(&mut app, LEFT, 20, top);
    assert_eq!(app.table.selected(), Some(1));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    *app.table.offset_mut() = 0;
    app.table_area.height = 2;

    mouse(&mut app, LEFT, 20, top + 1);
    assert_eq!(app.table.selected(), Some(1));
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    Ok(())
}

#[test]
fn capital_a_checks_every_target_but_an_unconfirmed_protected_one_after_a_warning() -> TestResult {
    let mut app = sortable("tui-check-all")?;

    press(&mut app, "?");
    let help = screen_at(&mut app, 80, 24)?;
    assert!(
        help.contains("check all but unconfirmed protected targets, asks first"),
        "{help}"
    );

    press(&mut app, "?A");
    let asked = screen_at(&mut app, 140, 20)?;
    assert_eq!(app.screen, Screen::ConfirmCheckAll);
    assert!(app.checked_targets().is_empty());

    for line in [
        "Check 3 targets, 60 B in 3 items?",
        "Warning, these may hold data you want:",
        "Sample: Sample notes",
        "A all",
    ] {
        assert!(asked.contains(line), "{asked}");
    }

    press(&mut app, "x");
    assert_eq!(app.screen, Screen::Browse);
    assert!(app.checked_targets().is_empty());

    press(&mut app, "Aн");
    for target in 0..3 {
        assert_eq!(app.check(Row::Target(0, target)), Check::Checked);
    }

    assert_eq!(app.check(Row::Target(1, 0)), Check::Unchecked);
    assert_eq!(app.screen, Screen::Browse);

    press(&mut app, "u");
    let protected = app.rows().iter().position(|row| *row == Row::Target(1, 0));
    app.table.select(protected);

    press(&mut app, " y u");
    assert_eq!(app.check(Row::Entity(1)), Check::Unchecked);

    press(&mut app, "A");
    let confirmed = screen_at(&mut app, 140, 20)?;
    assert!(
        confirmed.contains("Check 4 targets, 135 B in 5 items?"),
        "{confirmed}"
    );

    press(&mut app, "y");
    assert_eq!(app.check(Row::Target(1, 0)), Check::Checked);

    Ok(())
}

#[test]
fn a_confirmation_taller_than_the_screen_scrolls_and_keeps_its_question() -> TestResult {
    let app = sortable("tui-tall-confirmation")?;
    let mut report = app.report;
    let sample = report.entities.first_mut().ok_or("no entity")?;
    let notes = sample.targets.get(2).ok_or("no target")?.clone();
    for number in 1..=20 {
        let mut copy = notes.clone();
        copy.label = format!("notes copy {number}");
        sample.targets.push(copy);
    }

    let mut app = App::new(report, Vec::new());
    let last = "Sample: notes copy 20";

    for (keys, title, question) in [
        ("A", "Check all", "y checks them, Esc goes back"),
        ("yd", "Clean", "y clean, Esc goes back"),
    ] {
        press(&mut app, keys);
        let top = screen_at(&mut app, 80, 16)?;

        assert!(
            top.contains(&format!(" {title}, Down shows more ")),
            "{top}"
        );

        assert!(top.contains(question), "{top}");
        assert!(!top.contains(last), "{top}");

        let screen = app.screen.clone();
        press(&mut app, &"j".repeat(40));
        let bottom = screen_at(&mut app, 80, 16)?;

        assert_eq!(app.screen, screen);
        assert!(bottom.contains(&format!(" {title} ")), "{bottom}");
        assert!(bottom.contains(question), "{bottom}");
        assert!(bottom.contains(last), "{bottom}");

        let scrolled = app.box_scroll;
        press(&mut app, "k");
        mouse(&mut app, MouseEventKind::ScrollUp, 0, 0);
        let wheeled = screen_at(&mut app, 80, 16)?;

        assert!(wheeled.contains("shows more"), "{wheeled}");
        assert_eq!(app.box_scroll, scrolled - 2);

        let short = screen_at(&mut app, 80, 3)?;
        assert!(short.contains(question), "{short}");
        assert!(!short.contains("shows more"), "{short}");

        let four = screen_at(&mut app, 80, 4)?;
        let lines: Vec<&str> = four.lines().collect();

        let asked = lines.iter().position(|line| line.contains(question));
        let above = asked.and_then(|index| lines.get(index.checked_sub(1)?));
        assert!(above.is_some_and(|line| line.contains("Sample")), "{four}");

        mouse(&mut app, MouseEventKind::ScrollDown, 0, 0);
        assert_eq!(app.box_scroll, scrolled - 1);
    }

    let request = press(&mut app, "y");
    assert_eq!(applied(request)?.items.len(), 23);

    Ok(())
}

#[test]
fn y_and_esc_bound_to_a_move_still_answer_a_confirmation() -> TestResult {
    let mut app =
        sortable("tui-y-bound-to-down")?.with_keys(Keymap::parse("keys:\n  down: [y, esc, j]\n"));

    press(&mut app, "?y");
    screen_at(&mut app, 100, 20)?;
    assert_eq!((&app.screen, app.box_scroll), (&Screen::Help, 1));

    press(&mut app, "xA");
    app.handle(KeyEvent::from(KeyCode::Esc));
    assert_eq!(app.screen, Screen::Browse);

    press(&mut app, "A");
    let asked = screen_at(&mut app, 80, 7)?;
    assert!(asked.contains("y checks them, Esc goes back"), "{asked}");
    assert!(asked.contains(" Check all, j shows more "), "{asked}");

    app = app.with_keys(Keymap::parse("keys:\n  down: [y, esc]\n"));
    let unscrollable = screen_at(&mut app, 80, 7)?;
    assert!(unscrollable.contains(" Check all "), "{unscrollable}");
    assert!(!unscrollable.contains("shows more"), "{unscrollable}");

    press(&mut app, "y");
    assert_eq!(app.screen, Screen::Browse);
    assert_eq!(app.check(Row::Target(0, 0)), Check::Checked);

    Ok(())
}

/// The test backend, whose next `draw` reaches the screen and then fails
/// once `fail` is set, as a write cut off on its way.
struct FailingBackend {
    inner: TestBackend,
    fail: bool,
}

/// `TestBackend` never fails, so its error has no value to convert.
fn never(error: std::convert::Infallible) -> std::io::Error {
    match error {}
}

impl ratatui::backend::Backend for FailingBackend {
    type Error = std::io::Error;

    fn draw<'cell, Cells>(&mut self, content: Cells) -> std::io::Result<()>
    where
        Cells: Iterator<Item = (u16, u16, &'cell ratatui::buffer::Cell)>,
    {
        self.inner.draw(content).map_err(never)?;

        if std::mem::take(&mut self.fail) {
            return Err(std::io::Error::other("the write was cut off"));
        }

        Ok(())
    }

    fn hide_cursor(&mut self) -> std::io::Result<()> {
        self.inner.hide_cursor().map_err(never)
    }

    fn show_cursor(&mut self) -> std::io::Result<()> {
        self.inner.show_cursor().map_err(never)
    }

    fn get_cursor_position(&mut self) -> std::io::Result<Position> {
        self.inner.get_cursor_position().map_err(never)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> std::io::Result<()> {
        self.inner.set_cursor_position(position).map_err(never)
    }

    fn clear(&mut self) -> std::io::Result<()> {
        self.inner.clear().map_err(never)
    }

    fn clear_region(&mut self, clear_type: ratatui::backend::ClearType) -> std::io::Result<()> {
        self.inner.clear_region(clear_type).map_err(never)
    }

    fn size(&self) -> std::io::Result<ratatui::layout::Size> {
        self.inner.size().map_err(never)
    }

    fn window_size(&mut self) -> std::io::Result<ratatui::backend::WindowSize> {
        self.inner.window_size().map_err(never)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush().map_err(never)
    }
}

#[test]
fn a_draw_after_a_failed_one_shows_nothing_of_the_failed_frame() -> TestResult {
    let mut terminal = Terminal::new(FailingBackend {
        inner: TestBackend::new(40, 3),
        fail: true,
    })?;

    let failed = tui::draw_or_clear(&mut terminal, |frame| {
        frame.render_widget("keys do nothing until the run ends", frame.area());
    });

    assert!(failed.is_err());

    tui::draw_or_clear(&mut terminal, |frame| {
        frame.render_widget("q quits", frame.area());
    })?;

    let screen = terminal.backend().inner.buffer();
    let first_row: String = (0..40).map(|column| screen[(column, 0)].symbol()).collect();
    assert_eq!(first_row.trim_end(), "q quits");

    Ok(())
}

#[test]
fn a_stop_typed_stops_the_run_whether_or_not_its_draw_failed() {
    let failed = || Err(std::io::Error::other("the write was cut off"));

    let stopped = tui::stop_or_drawn(Ok(()), || Ok(true));
    let stopped_after_failure = tui::stop_or_drawn(failed(), || Ok(true));
    let broken = tui::stop_or_drawn(failed(), || Ok(false));
    let unread = tui::stop_or_drawn(Ok(()), || Err(std::io::Error::other("the key read failed")));
    let drawn = tui::stop_or_drawn(Ok(()), || Ok(false));

    assert!(matches!(stopped, Ok(ControlFlow::Break(()))));
    assert!(matches!(stopped_after_failure, Ok(ControlFlow::Break(()))));
    assert!(broken.is_err());
    assert!(unread.is_err());
    assert!(matches!(drawn, Ok(ControlFlow::Continue(()))));
}

/// A cache its running owner holds back, a new one its age gate holds back,
/// and one whose new item is held back while its old item stays.
const HELD_BACK: &str = "\
schema: 1
id: sample
kind: toolchain
name: Sample
detect: always
targets:
  - id: cache
    label: Sample cache
    description: Files the sample tool downloads again.
    risk: safe
    os: [linux]
    owners:
      - process: sample
    select:
      path: \"{cache}/sample\"
    clean: delete
  - id: fresh
    label: Sample fresh
    description: Files the sample tool wrote today.
    risk: safe
    os: [linux]
    age_days: 7
    select:
      path: \"{cache}/fresh\"
    clean: delete
  - id: mixed
    label: Sample mixed
    description: Files the sample tool wrote over a month.
    risk: safe
    os: [linux]
    age_days: 7
    select:
      children: { dir: \"{cache}/mixed\" }
    clean: delete
";

/// A cache that finds nothing, and a cache that points into `~/.ssh`.
const OTHER: &str = "\
schema: 1
id: other
kind: toolchain
name: Other
detect: always
targets:
  - id: cache
    label: Other cache
    description: Files the other tool downloads again.
    risk: safe
    os: [linux]
    select:
      path: \"{cache}/none\"
    clean: delete
  - id: secret
    label: Other secret
    description: Files the other tool keeps where `OTHER_CACHE` points.
    risk: safe
    os: [linux]
    select:
      path: { env: OTHER_CACHE, default: \"{cache}/other\", markers: [id_sample] }
    clean: delete
";

/// The tree of `OTHER` and `HELD_BACK`; when `running`, the `sample` process
/// runs and `OTHER_CACHE` points into `~/.ssh`.
fn held_back(test: &str, running: bool) -> Result<App, Box<dyn std::error::Error>> {
    let home = home(test)?;
    write(&home.join(".cache/sample/blob"), "x")?;
    write(&home.join(".cache/fresh/blob"), "x")?;

    write(&home.join(".cache/mixed/old"), "x")?;
    for new in 0..40 {
        write(&home.join(format!(".cache/mixed/new{new}")), "x")?;
    }

    std::fs::File::options()
        .write(true)
        .open(home.join(".cache/mixed/old"))?
        .set_modified(SystemTime::now() - Duration::from_secs(30 * 86_400))?;

    let mut host = FakeHost::new(&home);
    host.now = SystemTime::now();
    if running {
        write(&home.join(".ssh/id_sample"), "secret")?;
        host.env.insert(
            String::from("OTHER_CACHE"),
            home.join(".ssh").display().to_string(),
        );

        host.processes = Some(vec![Process {
            name: String::from("sample"),
            command_line: String::from("sample serve"),
        }]);
    }

    let mut catalog = catalog(OTHER);
    catalog
        .definitions
        .extend(common::catalog(HELD_BACK).definitions);

    let report = detect::scan(&catalog, &host, &Validator::for_host(&host));

    Ok(App::new(report, Vec::new()))
}

#[test]
fn the_header_counts_the_targets_the_scan_left_out_and_the_help_says_why() -> TestResult {
    let mut app = held_back("tui-held-back", true)?;

    let browse = screen_at(&mut app, 120, 20)?;
    assert!(
        browse.contains("3 targets held back, ? says why"),
        "{browse}"
    );

    assert!(browse.contains("Sample mixed"), "{browse}");
    assert_eq!(
        style_of(&mut app, "held back", "3 targets")?,
        Some(Style::new().fg(Color::Yellow)),
    );

    let narrow = screen_at(&mut app, 80, 24)?;
    let header: Vec<&str> = narrow.lines().take(2).map(str::trim_end).collect();
    assert!(
        header.join(" ").contains("3 targets held back, ? says why"),
        "{narrow}"
    );

    press(&mut app, "?");
    let help = screen_at(&mut app, 120, 40)?;

    assert!(help.contains("┌ Help"), "{help}");
    assert!(help.contains("What the scan held back:"), "{help}");
    assert!(
        help.contains("Sample, Sample cache: `sample` is running"),
        "{help}"
    );

    assert!(
        help.contains("Sample, Sample fresh: 1 item changed in the last 7 days"),
        "{help}"
    );

    assert!(
        help.contains("Sample, Sample mixed: 40 items changed in the last 7 days"),
        "{help}"
    );

    assert_eq!(help.matches("Sample, Sample mixed").count(), 1, "{help}");
    assert!(
        help.contains("Other, Other secret, ") && help.contains("refused:"),
        "{help}"
    );

    assert!(
        help.find("Sample, Sample cache") < help.find("Other, Other secret"),
        "{help}"
    );

    assert!(
        help.find("Sample, Sample cache") < help.find("Sample, Sample fresh"),
        "{help}"
    );

    let keys = screen_at(&mut app, 100, 40)?;
    assert!(keys.contains("Down, j"), "{keys}");

    let mut idle =
        held_back("tui-held-back-idle", false)?.with_keys(Keymap::parse("keys:\n  help: [h]\n"));
    let idle = screen_at(&mut idle, 120, 20)?;
    assert!(idle.contains("1 target held back, h says why"), "{idle}");

    Ok(())
}
