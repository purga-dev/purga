//! Drawing [`App`] into a frame.

use std::collections::HashMap;
use std::path::Path;

use purga_core::apply::{ItemOutcome, Outcome};
use purga_core::definitions::{Layer, Origin};
use purga_core::detect::{NotCleaned, Reason, ScanProgress, ScanReport};
use purga_core::model::Risk;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Cell, Clear, Gauge, Paragraph, Row as TableRow, Table, Wrap};

use super::app::{App, Check, CleanRun, Row, Screen, SortKey};
use super::keys::{Action, Keymap};
use crate::format::{count, format_size, is_problem, total_size};

/// The footer's entries: the actions whose first keys it shows, and what
/// it calls them.
const FOOTER: [(&[Action], &str); 13] = [
    (&[Action::Down, Action::Up], "move"),
    (&[Action::Close, Action::Open], "close/open"),
    (&[Action::Check], "check"),
    (&[Action::CheckSafe], "all safe"),
    (&[Action::UncheckAll], "none"),
    (
        &[Action::CollapseAll, Action::ExpandAll],
        "collapse/expand all",
    ),
    (&[Action::Sort], "sort"),
    (&[Action::Reverse], "reverse"),
    (&[Action::CheckAll], "all"),
    (&[Action::Rescan], "rescan"),
    (&[Action::Clean], "clean"),
    (&[Action::Help], "help"),
    (&[Action::Quit], "quit"),
];

const HELP_TAIL: &str = "\
Nothing is cleaned until you press y on the review screen.";

const RISKS: [Risk; 4] = [Risk::Safe, Risk::Risky, Risk::Unsafe, Risk::Protected];

/// The most text lines the details pane grows to.
const DETAILS_LINES: usize = 4;

/// The most lines the footer wraps to.
const FOOTER_LINES: usize = 3;

/// The most lines the header wraps to.
const HEADER_LINES: usize = 2;

/// The tree's columns by terminal width: `Items` goes below the first
/// width and `Risk` below the second, so names keep room.
const COLUMNS: [(u16, &[usize]); 2] = [(70, &[0, 1, 2, 3]), (50, &[0, 1, 2])];

/// The columns below the narrowest width in `COLUMNS`.
const NARROW_COLUMNS: &[usize] = &[0, 2];

pub fn draw(frame: &mut Frame, app: &mut App) {
    if let Screen::Clean(run) = &app.screen {
        draw_clean(frame, run, &app.keys);
        return;
    }

    let area = frame.area();
    let sixth = usize::from(area.height / 6).max(1);

    let details_pane = Paragraph::new(details_text(app)).wrap(Wrap { trim: true });
    let lines = details_pane
        .line_count(area.width.saturating_sub(2))
        .clamp(1, DETAILS_LINES.min(sixth));

    let details_height = u16::try_from(lines + 2).unwrap_or(u16::MAX);

    let footer_room = FOOTER_LINES.min(sixth);
    let footer_lines = if app.nothing_checked {
        vec![nothing_checked_text(&app.keys)]
    } else {
        footer_lines(&app.keys, area.width, footer_room)
    };

    let footer_height = u16::try_from(footer_lines.len().clamp(1, footer_room)).unwrap_or(1);

    let header_pane = Paragraph::new(header_line(app)).wrap(Wrap { trim: true });
    let header_lines = header_pane.line_count(area.width).clamp(1, HEADER_LINES);
    let header_height = u16::try_from(header_lines).unwrap_or(1);

    let [header, body, details, footer] = Layout::vertical([
        Constraint::Length(header_height),
        Constraint::Fill(1),
        Constraint::Length(details_height),
        Constraint::Length(footer_height),
    ])
    .areas(area);

    frame.render_widget(header_pane, header);
    draw_table(frame, app, body);
    frame.render_widget(
        details_pane.block(Block::bordered().title(" Details ")),
        details,
    );

    let footer_style = if app.nothing_checked {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::DarkGray)
    };

    frame.render_widget(
        Paragraph::new(footer_lines.join("\n"))
            .style(footer_style)
            .wrap(Wrap { trim: true }),
        footer,
    );

    let dialog = match &app.screen {
        Screen::Browse | Screen::Clean(_) => return,
        Screen::ConfirmProtected { entity, target } => {
            let label = app
                .target(*entity, *target)
                .map_or("", |report| report.label.as_str());

            Dialog {
                title: "Protected",
                body: format!(
                    "\"{label}\" is protected: it may hold data you want.\nA clean deletes it for good."
                ),
                question: Some("y check it, Esc cancels"),
            }
        }
        Screen::ConfirmUnsafe { entity } => {
            let name = app
                .report
                .entities
                .get(*entity)
                .map_or("", |report| report.name.as_str());

            Dialog {
                title: "Unsafe",
                body: format!(
                    "Check \"{name}\"?{}",
                    data_warning(app, &app.unchecked_unsafe(*entity))
                ),
                question: Some("y checks it, Esc goes back"),
            }
        }
        Screen::ConfirmCheckAll => Dialog {
            title: "Check all",
            body: check_all_summary(app),
            question: Some("y checks them, Esc goes back"),
        },
        Screen::ConfirmApply => Dialog {
            title: "Clean",
            body: apply_summary(app),
            question: Some("y clean, Esc goes back"),
        },
        Screen::Help => Dialog {
            title: "Help",
            body: help_text(app),
            question: None,
        },
    };

    draw_box(frame, app, &dialog);
}

/// One line in the middle of the screen, shown while the tree blocks
/// on the machine.
pub fn draw_message(frame: &mut Frame, message: &str) {
    let area = frame.area();

    let [line] = Layout::vertical([Constraint::Length(1)])
        .flex(Flex::Center)
        .areas(area);

    frame.render_widget(
        Paragraph::new(message.to_owned()).alignment(Alignment::Center),
        line,
    );
}

/// The definition the scan reads now, and a bar of how many it has read.
pub fn draw_scan(frame: &mut Frame, progress: ScanProgress<'_>) {
    let [column] = Layout::horizontal([Constraint::Length(60)])
        .flex(Flex::Center)
        .areas(frame.area());

    let [line, _, bar] = Layout::vertical([Constraint::Length(1); 3])
        .flex(Flex::Center)
        .areas(column);

    frame.render_widget(
        Paragraph::new(format!("Scanning {}", progress.name)).alignment(Alignment::Center),
        line,
    );

    frame.render_widget(progress_bar(progress.index, progress.total), bar);
}

fn header_line(app: &App) -> Line<'static> {
    let found: Vec<Option<u64>> = app
        .report
        .entities
        .iter()
        .flat_map(|entity| &entity.targets)
        .flat_map(|target| &target.items)
        .map(|item| item.size_bytes)
        .collect();

    let checked: Vec<Option<u64>> = app
        .checked_items()
        .iter()
        .map(|item| item.size_bytes)
        .collect();

    let mut spans = vec![
        Span::styled("purga  ", Style::new().add_modifier(Modifier::BOLD)),
        Span::raw(format!(
            "found {} in {}",
            total_size(&found),
            count(found.len(), "item")
        )),
        Span::raw(format!(
            "  checked {} in {}",
            total_size(&checked),
            count(checked.len(), "item")
        )),
    ];

    if !app.problems.is_empty() {
        spans.push(Span::styled(
            format!(
                "  {} skipped, purga lint says why",
                count(app.problems.len(), "definition file")
            ),
            Style::new().fg(Color::Yellow),
        ));
    }

    let held = left_out(&app.report);
    if held > 0 {
        spans.push(Span::styled(
            format!(
                "  {} held back, {} says why",
                count(held, "target"),
                first_label(&app.keys, Action::Help)
            ),
            Style::new().fg(Color::Yellow),
        ));
    }

    if app.keys_problem.is_some() {
        spans.push(Span::styled(
            format!(
                "  config.yaml not used, {} says why",
                first_label(&app.keys, Action::Help)
            ),
            Style::new().fg(Color::Yellow),
        ));
    }

    Line::from(spans)
}

fn first_label(keys: &Keymap, action: Action) -> String {
    keys.labels(action).into_iter().next().unwrap_or_default()
}

fn nothing_checked_text(keys: &Keymap) -> String {
    format!(
        "Nothing is checked: {} checks the row, {} every safe target",
        first_label(keys, Action::Check),
        first_label(keys, Action::CheckSafe)
    )
}

/// The footer's entries.
fn footer_entries(keys: &Keymap) -> Vec<String> {
    FOOTER
        .iter()
        .map(|(actions, name)| {
            let firsts: Vec<String> = actions
                .iter()
                .map(|action| first_label(keys, *action))
                .collect();

            format!("{} {name}", firsts.join("/"))
        })
        .collect()
}

/// The footer in at most `room` lines; when it does not fit, help, quit and
/// clean move to the front, in that order, so they stay on screen.
fn footer_lines(keys: &Keymap, width: u16, room: usize) -> Vec<String> {
    let mut entries = footer_entries(keys);
    let lines = packed(&entries, width);
    if lines.len() <= room {
        return lines;
    }

    let mut tail = entries.split_off(entries.len().saturating_sub(3));
    tail.rotate_left(1);

    packed(&[tail, entries].concat(), width)
}

/// `entries` two spaces apart, a new line where the next one would not
/// fit in `width`, so no entry is cut in half.
fn packed(entries: &[String], width: u16) -> Vec<String> {
    let width = usize::from(width);
    let mut lines: Vec<String> = Vec::new();

    for entry in entries {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 2 + entry.chars().count() <= width => {
                line.push_str("  ");
                line.push_str(entry);
            }
            _ => lines.push(entry.clone()),
        }
    }

    lines
}

/// "Sample, Sample cache" and then `tail`; every held target is in the
/// report, with no items when the hold is about the whole target.
fn held_back_line(report: &ScanReport, held: &NotCleaned, tail: &str) -> Option<String> {
    let entity = report
        .entities
        .iter()
        .find(|entity| entity.id == held.entity_id)?;

    let target = entity
        .targets
        .iter()
        .find(|target| target.id == held.target_id)?;

    Some(format!("{}, {}{tail}", entity.name, target.label))
}

/// What the scan held back, whole targets first; the too-new items of one
/// target share a line, since a used project holds dozens of them.
fn held_back_lines(report: &ScanReport) -> Vec<String> {
    let (too_young, mut others): (Vec<&NotCleaned>, Vec<&NotCleaned>) = report
        .not_cleaned
        .iter()
        .partition(|held| matches!(held.reason, Reason::TooYoung { .. }));

    others.sort_by_key(|held| held.item.is_some());

    let mut lines: Vec<String> = others
        .iter()
        .filter_map(|held| {
            let item = held
                .item
                .as_ref()
                .map_or_else(String::new, |item| format!(", {item}"));

            held_back_line(report, held, &format!("{item}: {}", held.reason))
        })
        .collect();

    for (index, held) in too_young.iter().enumerate() {
        let same_target = |other: &&NotCleaned| {
            other.entity_id == held.entity_id && other.target_id == held.target_id
        };

        let Reason::TooYoung { age_days, .. } = held.reason else {
            continue;
        };

        if too_young.iter().take(index).any(same_target) {
            continue;
        }

        let changed = count(
            too_young.iter().filter(|other| same_target(other)).count(),
            "item",
        );

        lines.extend(held_back_line(
            report,
            held,
            &format!(": {changed} changed in the last {age_days} days"),
        ));
    }

    lines
}

/// How many held-back targets the tree leaves out, since they offer no item.
fn left_out(report: &ScanReport) -> usize {
    report
        .entities
        .iter()
        .flat_map(|entity| entity.targets.iter().map(move |target| (entity, target)))
        .filter(|(entity, target)| {
            target.items.is_empty()
                && report
                    .not_cleaned
                    .iter()
                    .any(|held| held.entity_id == entity.id && held.target_id == target.id)
        })
        .count()
}

fn help_text(app: &App) -> String {
    let mut text = app
        .keys_problem
        .as_ref()
        .map_or_else(String::new, |problem| {
            format!("config.yaml not used, its last good keys or the defaults hold: {problem}\n\n")
        });

    let held = held_back_lines(&app.report);

    if !held.is_empty() {
        text.push_str(&format!(
            "What the scan held back:\n{}\n\n",
            held.join("\n")
        ));
    }

    let labels: Vec<String> = Action::ALL
        .into_iter()
        .map(|action| app.keys.labels(action).join(", "))
        .collect();

    let width = labels
        .iter()
        .map(|label| label.chars().count() + 2)
        .fold(16, usize::max);

    for (action, label) in Action::ALL.into_iter().zip(&labels) {
        text.push_str(&format!("{label:<width$}{}\n", action.describe()));
    }

    text.push_str("\nRisk, what cleaning costs:\n");
    for risk in RISKS {
        text.push_str(&format!("{:<width$}{}\n", risk.name(), risk_meaning(risk)));
    }

    text.push_str(&format!("\n{HELP_TAIL}"));

    text
}

fn draw_table(frame: &mut Frame, app: &mut App, area: Rect) {
    let rows = app.rows();
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(format!(
                "Nothing to clean was found. {} scans again, {} quits.",
                first_label(&app.keys, Action::Rescan),
                first_label(&app.keys, Action::Quit)
            )),
            area,
        );

        return;
    }

    app.table_area = area;

    // `Table` keeps an offset past the rows left after `z` collapses them, and draws
    //  blank lines under the last rows instead of the ones above; the test
    //  `collapsing_every_row_of_a_scrolled_tree_scrolls_back_to_the_top` shows it.
    let shown = usize::from(area.height.saturating_sub(1));
    let last_offset = rows.len().saturating_sub(shown);
    *app.table.offset_mut() = app.table.offset().min(last_offset);

    let title = |name: &'static str, key: SortKey| {
        if key != app.order.key {
            return Cell::from(name);
        }

        let arrow = if app.order.ascending { "▲" } else { "▼" };

        Cell::from(format!("{name} {arrow}"))
    };

    let titles = [
        title("Name", SortKey::Name),
        title("Risk", SortKey::Risk),
        title("Size", SortKey::Size),
        Cell::from("Items"),
    ];

    let columns = COLUMNS
        .iter()
        .find(|(width, _)| area.width >= *width)
        .map_or(NARROW_COLUMNS, |(_, columns)| columns);

    let header = TableRow::new(picked(titles, columns))
        .style(Style::new().add_modifier(Modifier::BOLD | Modifier::UNDERLINED));

    let table_rows: Vec<TableRow> = rows
        .iter()
        .map(|row| table_row(app, *row, columns))
        .collect();

    let widths = [
        Constraint::Fill(1),
        Constraint::Length(10),
        Constraint::Length(if compact(columns) { 10 } else { 18 }),
        Constraint::Length(10),
    ];

    let table = Table::new(table_rows, picked(widths, columns))
        .header(header)
        .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED));

    frame.render_stateful_widget(table, area, &mut app.table);
}

/// What the row under the cursor is and what its risk means.
fn details_text(app: &App) -> Text<'static> {
    let rows = app.rows();
    let Some(row) = app.table.selected().and_then(|cursor| rows.get(cursor)) else {
        return Text::default();
    };

    match *row {
        Row::Entity(entity) => app
            .report
            .entities
            .get(entity)
            .map_or_else(String::new, |report| {
                let risk = app.highest_risk(entity).map_or_else(String::new, |risk| {
                    format!(
                        "Highest risk inside: {} ({})\n",
                        risk.name(),
                        risk_meaning(risk)
                    )
                });

                format!(
                    "{risk}From: {}, tags: {}",
                    source(&report.origin),
                    report.tags.join(", ")
                )
            })
            .into(),
        Row::Target(entity, target) => {
            app.target(entity, target)
                .map_or_else(Text::default, |report| {
                    let elevate = if report.elevate { ", needs sudo" } else { "" };
                    let risk = format!(
                        "Risk: {} ({}){elevate}",
                        report.risk.name(),
                        risk_meaning(report.risk)
                    );

                    let description = report.description.replace("\r\n", "\n");
                    let mut lines = vec![Line::from(risk)];
                    lines.extend(code_spans(description.trim_end()));

                    Text::from(lines)
                })
        }
        Row::Item(entity, target, item) => app
            .item((entity, target, item))
            .map_or_else(String::new, |report| {
                format!(
                    "Risk: {} ({})\n{} {}",
                    report.risk.name(),
                    risk_meaning(report.risk),
                    report.action.verb(),
                    report.action.subject()
                )
            })
            .into(),
    }
}

/// The lines of a description, each `code` span drawn in cyan without its
/// backticks. As in Markdown, a span opens and closes with backtick runs of
/// one length, and a run with no closing match stays as written.
fn code_spans(description: &str) -> Vec<Line<'static>> {
    let runs = backtick_runs(description);
    let closers = next_runs_of_equal_length(&runs);

    let mut lines = vec![Line::default()];
    let mut written = 0;
    let mut index = 0;

    while let Some(opening) = runs.get(index) {
        let Some((close, closing)) = closers
            .get(index)
            .copied()
            .flatten()
            .and_then(|close| runs.get(close).map(|closing| (close, closing)))
        else {
            index += 1;
            continue;
        };

        push_text(
            &mut lines,
            &description[written..opening.start],
            Style::new(),
        );

        push_text(
            &mut lines,
            &description[opening.start + opening.length..closing.start],
            Style::new().fg(Color::Cyan),
        );

        written = closing.start + closing.length;
        index = close + 1;
    }

    push_text(&mut lines, &description[written..], Style::new());

    while lines
        .last()
        .is_some_and(|line| line.spans.iter().all(|span| span.content.trim().is_empty()))
    {
        lines.pop();
    }

    lines
}

/// A run of backticks in a description.
struct BacktickRun {
    start: usize,
    length: usize,
}

/// Every backtick run of `text`, found in one pass.
fn backtick_runs(text: &str) -> Vec<BacktickRun> {
    let mut runs = Vec::new();
    let mut offset = 0;

    while let Some(found) = text[offset..].find('`') {
        let start = offset + found;
        let length = backtick_run(&text[start..]);
        runs.push(BacktickRun { start, length });
        offset = start + length;
    }

    runs
}

/// For each run, the index of the next run of the same length, so pairing
/// never rescans the text after an unmatched run.
fn next_runs_of_equal_length(runs: &[BacktickRun]) -> Vec<Option<usize>> {
    let mut later = HashMap::new();
    let mut next: Vec<Option<usize>> = runs
        .iter()
        .enumerate()
        .rev()
        .map(|(index, run)| later.insert(run.length, index))
        .collect();

    next.reverse();

    next
}

/// How many backticks `text` starts with.
fn backtick_run(text: &str) -> usize {
    text.len() - text.trim_start_matches('`').len()
}

/// Adds `text` to the last line, starting a new line at each line break.
fn push_text(lines: &mut Vec<Line<'static>>, text: &str, style: Style) {
    for (index, part) in text.split('\n').enumerate() {
        if index > 0 {
            lines.push(Line::default());
        }

        if let Some(line) = lines.last_mut()
            && !part.is_empty()
        {
            line.push_span(Span::styled(part.to_owned(), style));
        }
    }
}

/// Where a definition comes from, as "built-in sample definition" or
/// "your own sample definition".
fn source(origin: &Origin) -> String {
    let layer = match origin.layer {
        Layer::BuiltIn => "built-in",
        Layer::User => "your own",
    };

    let name = Path::new(&origin.file)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();

    format!("{layer} {name} definition")
}

/// Whether the tree is down to its name and size columns.
fn compact(columns: &[usize]) -> bool {
    columns.len() <= 2
}

/// The size, shortened to fit ten columns when the tree is [`compact`].
fn size_text(sizes: &[Option<u64>], columns: &[usize]) -> String {
    let text = total_size(sizes);
    if !compact(columns) {
        return text;
    }

    text.replace("at least ", "≥")
        .replace("size unknown", "unknown")
}

/// The entries of `all` at `columns`, in that order.
fn picked<T: Clone>(all: [T; 4], columns: &[usize]) -> Vec<T> {
    columns
        .iter()
        .filter_map(|column| all.get(*column).cloned())
        .collect()
}

/// The row's cells at `columns`.
fn table_row(app: &App, row: Row, columns: &[usize]) -> TableRow<'static> {
    let mark = match app.check(row) {
        Check::Unchecked => "[ ] ",
        Check::Partly => "[-] ",
        Check::Checked => "[x] ",
    };

    let fold = if app.is_open(row) { "▾ " } else { "▸ " };

    match row {
        Row::Entity(entity) => {
            let Some(report) = app.report.entities.get(entity) else {
                return TableRow::default();
            };

            let sizes: Vec<Option<u64>> = report
                .targets
                .iter()
                .flat_map(|target| &target.items)
                .map(|item| item.size_bytes)
                .collect();

            let risk = app
                .highest_risk(entity)
                .map_or_else(Cell::default, risk_cell);

            TableRow::new(picked(
                [
                    Cell::from(format!("{mark}{fold}{}", report.name))
                        .style(Style::new().add_modifier(Modifier::BOLD)),
                    risk,
                    Cell::from(size_text(&sizes, columns)),
                    Cell::from(count(sizes.len(), "item")),
                ],
                columns,
            ))
        }
        Row::Target(entity, target) => {
            let Some(report) = app.target(entity, target) else {
                return TableRow::default();
            };

            let sizes: Vec<Option<u64>> = report.items.iter().map(|item| item.size_bytes).collect();

            TableRow::new(picked(
                [
                    Cell::from(format!("  {mark}{fold}{}", report.label)),
                    risk_cell(report.risk),
                    Cell::from(size_text(&sizes, columns)),
                    Cell::from(count(sizes.len(), "item")),
                ],
                columns,
            ))
        }
        Row::Item(entity, target, item) => {
            let Some(report) = app.item((entity, target, item)) else {
                return TableRow::default();
            };

            TableRow::new(picked(
                [
                    Cell::from(format!("      {mark}{}", report.action.subject())),
                    Cell::from(""),
                    Cell::from(size_text(&[report.size_bytes], columns)),
                    Cell::from(""),
                ],
                columns,
            ))
        }
    }
}

fn risk_cell(risk: Risk) -> Cell<'static> {
    Cell::from(risk.name()).style(risk_style(risk))
}

fn risk_meaning(risk: Risk) -> &'static str {
    match risk {
        Risk::Safe => "the tool rebuilds it by itself",
        Risk::Risky => "it comes back by downloading or building again",
        Risk::Unsafe => "it may hold data you want",
        Risk::Protected => "it may hold data you want, so purga asks before checking it",
    }
}

fn risk_style(risk: Risk) -> Style {
    match risk {
        Risk::Safe => Style::new().fg(Color::Green),
        Risk::Risky => Style::new().fg(Color::Yellow),
        Risk::Unsafe => Style::new().fg(Color::LightRed),
        Risk::Protected => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
    }
}

/// A warning block naming the `unsafe` and `protected` targets, or nothing.
fn data_warning(app: &App, targets: &[(usize, usize)]) -> String {
    let warned: Vec<String> = targets
        .iter()
        .filter_map(|(entity, target)| {
            let entity_name = &app.report.entities.get(*entity)?.name;
            let report = app.target(*entity, *target)?;

            (report.risk >= Risk::Unsafe).then(|| format!("  {entity_name}: {}", report.label))
        })
        .collect();

    if warned.is_empty() {
        return String::new();
    }

    format!(
        "\n\nWarning, these may hold data you want:\n{}",
        warned.join("\n")
    )
}

fn apply_summary(app: &App) -> String {
    let items = app.checked_items();
    let sizes: Vec<Option<u64>> = items.iter().map(|item| item.size_bytes).collect();

    let mut verbs: Vec<(&str, usize)> = Vec::new();
    for item in &items {
        let verb = item.action.verb();
        match verbs.iter_mut().find(|(name, _)| *name == verb) {
            Some((_, number)) => *number += 1,
            None => verbs.push((verb, 1)),
        }
    }

    let actions: Vec<String> = verbs
        .iter()
        .map(|(verb, number)| format!("{verb}: {}", count(*number, "item")))
        .collect();

    let targets = app.checked_targets();

    format!(
        "Clean {}, {}?\n\n{}{}",
        count(items.len(), "item"),
        total_size(&sizes),
        actions.join("\n"),
        data_warning(app, &targets)
    )
}

fn check_all_summary(app: &App) -> String {
    let targets = app.checkable_targets();
    let sizes: Vec<Option<u64>> = targets
        .iter()
        .filter_map(|(entity, target)| app.target(*entity, *target))
        .flat_map(|report| &report.items)
        .map(|item| item.size_bytes)
        .collect();

    format!(
        "Check {}, {} in {}?{}",
        count(targets.len(), "target"),
        total_size(&sizes),
        count(sizes.len(), "item"),
        data_warning(app, &targets)
    )
}

fn section(title: &str) -> Block<'_> {
    Block::bordered()
        .border_style(Style::new().fg(Color::DarkGray))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ))
}

/// The clean as it runs, while [`CleanRun::now`] names an item, then its result.
pub fn draw_clean(frame: &mut Frame, run: &CleanRun, keys: &Keymap) {
    let area = frame.area();

    // The bar and the "Now" panel show only while the run goes.
    let running = run.now.is_some();
    let bar_height = u16::from(running);

    // The reason a run stopped can be long, so the summary wraps, and half the
    //  screen at most leaves room for the items.
    let summary = Paragraph::new(clean_summary(run)).wrap(Wrap { trim: true });
    let height = u16::try_from(summary.line_count(area.width.saturating_sub(2)) + 2)
        .unwrap_or(u16::MAX)
        .saturating_add(bar_height)
        .min(area.height / 2);

    // A long path wraps, so the end of it, which names the item, stays.
    let now_text = run.now.as_ref().map(|next| {
        Paragraph::new(format!(
            "{}/{}  {} {}",
            next.entity_id,
            next.target_id,
            next.action.verb(),
            next.action.subject()
        ))
        .wrap(Wrap { trim: false })
        .block(section("Now"))
    });

    let now_height = now_text.as_ref().map_or(0, |text| {
        u16::try_from(text.line_count(area.width.saturating_sub(2))).unwrap_or(u16::MAX)
    });

    let [top, done, now, footer] = Layout::vertical([
        Constraint::Length(height),
        Constraint::Fill(1),
        Constraint::Length(now_height),
        Constraint::Length(1),
    ])
    .areas(area);

    let block = section(if running {
        "purga, Progress"
    } else {
        "purga, Result"
    });

    let [text, bar] = Layout::vertical([Constraint::Fill(1), Constraint::Length(bar_height)])
        .areas(block.inner(top));

    frame.render_widget(block, top);
    frame.render_widget(summary, text);
    frame.render_widget(progress_bar(run.finished.len(), run.total), bar);

    draw_finished(frame, run, done);

    // On a short terminal the panel gets fewer rows than it needs, so it
    //  scrolls to the last ones, which name the item.
    if let Some(text) = now_text {
        frame.render_widget(text.scroll((now_height.saturating_sub(now.height), 0)), now);
    }

    let footer_text = if running {
        format!(
            "{} stops the run after this item",
            first_label(keys, Action::Quit)
        )
    } else {
        format!(
            "any key scans again, {} quits",
            first_label(keys, Action::Quit)
        )
    };

    frame.render_widget(
        Paragraph::new(footer_text).style(Style::new().fg(Color::DarkGray)),
        footer,
    );
}

/// A bar filled `done` of `total`, which it also says.
fn progress_bar(done: usize, total: usize) -> Gauge<'static> {
    Gauge::default()
        .percent(percent(done, total))
        .label(format!("{done} of {total} done"))
        .gauge_style(Style::new().fg(Color::LightBlue).bg(Color::DarkGray))
}

/// `done` of `total` in whole percent; an empty run is full.
fn percent(done: usize, total: usize) -> u16 {
    let percent = (done * 100).checked_div(total).unwrap_or(100);

    u16::try_from(percent).unwrap_or(100)
}

/// How the run ended and what it freed, then why it stopped and how many
/// items went wrong, in red.
fn clean_summary(run: &CleanRun) -> Vec<Line<'static>> {
    let state = match (&run.now, &run.stopped) {
        (Some(_), _) => "Cleaning",
        (None, Some(_)) => "Stopped",
        (None, None) => "Finished",
    };

    let freed: Vec<Option<u64>> = run
        .finished
        .iter()
        .filter_map(|item| match item.outcome {
            Outcome::Cleaned { size_bytes } => Some(size_bytes),
            Outcome::Planned
            | Outcome::Refused { .. }
            | Outcome::Failed { .. }
            | Outcome::Untouched => None,
        })
        .collect();

    let mut lines = vec![Line::from(vec![
        Span::raw(format!(
            "{state}, {} of {} cleaned, ",
            freed.len(),
            run.total
        )),
        Span::styled(
            format!("{} freed", total_size(&freed)),
            Style::new()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD),
        ),
    ])];

    let problems = run.finished.iter().filter(|item| is_problem(item)).count();
    let warnings =
        run.stopped.iter().cloned().chain(
            (problems > 0).then(|| format!("{} refused or failed", count(problems, "item"))),
        );

    lines.extend(warnings.map(|text| {
        Line::styled(
            text,
            Style::new()
                .fg(Color::LightRed)
                .add_modifier(Modifier::BOLD),
        )
    }));

    lines
}

/// The last items that fit, untouched ones moved to the start and refused and
/// failed ones to the end, so the rows go to what went wrong, then to what
/// was cleaned.
fn draw_finished(frame: &mut Frame, run: &CleanRun, area: Rect) {
    let block = section("Done");

    if run.finished.is_empty() {
        frame.render_widget(
            Paragraph::new(if run.now.is_some() {
                "Nothing has finished yet."
            } else {
                "Nothing was cleaned."
            })
            .style(Style::new().fg(Color::DarkGray))
            .block(block),
            area,
        );

        return;
    }

    let room = usize::from(block.inner(area).height.saturating_sub(1));
    let mut ordered: Vec<&ItemOutcome> = run.finished.iter().collect();
    ordered.sort_by_key(|item| (item.outcome != Outcome::Untouched, is_problem(item)));

    let shown = ordered
        .get(ordered.len().saturating_sub(room)..)
        .unwrap_or_default();

    let cells: Vec<FinishedCells> = shown.iter().map(|item| finished_cells(item)).collect();
    let widest = |text: fn(&FinishedCells) -> &str, title: &str| {
        cells
            .iter()
            .map(|row| text(row).chars().count())
            .chain([title.chars().count()])
            .max()
            .map_or(0, |width| u16::try_from(width).unwrap_or(u16::MAX))
    };

    let widths = [
        Constraint::Length(widest(|row| &row.target, "Target").min(36)),
        Constraint::Length(widest(|row| &row.size, "Size")),
        Constraint::Length(widest(|row| row.word, "Result")),
        Constraint::Fill(1),
    ];

    let header = TableRow::new(["Target", "Size", "Result", "Action"])
        .style(Style::new().add_modifier(Modifier::BOLD | Modifier::UNDERLINED));

    frame.render_widget(
        Table::new(cells.into_iter().map(finished_row), widths)
            .header(header)
            .column_spacing(2)
            .block(block),
        area,
    );
}

/// One finished item as the clean table shows it.
struct FinishedCells {
    word: &'static str,
    color: Color,
    target: String,
    size: String,
    action: String,
    /// The action failed or was refused.
    problem: bool,
}

/// The result word and its color, the target, the size and what was done.
fn finished_cells(item: &ItemOutcome) -> FinishedCells {
    let (word, color, size, problem) = match &item.outcome {
        Outcome::Cleaned { size_bytes } => ("cleaned", Color::LightGreen, Some(*size_bytes), None),
        Outcome::Planned => ("would", Color::Yellow, None, None),
        Outcome::Refused { refusal } => {
            ("refused", Color::LightRed, None, Some(refusal.to_string()))
        }
        Outcome::Failed { message } => ("failed", Color::LightRed, None, Some(message.clone())),
        Outcome::Untouched => ("untouched", Color::DarkGray, None, None),
    };

    let action = format!("{} {}", item.action.verb(), item.action.subject());
    let size = match size {
        None => String::new(),
        Some(None) => String::from("unknown"),
        Some(Some(bytes)) => format_size(bytes),
    };

    FinishedCells {
        word,
        color,
        target: format!("{}/{}", item.entity_id, item.target_id),
        size,
        action: match &problem {
            Some(problem) => format!("{problem}: {action}"),
            None => action,
        },
        problem: problem.is_some(),
    }
}

/// The target, the size to the right, the result word in its color, then the
/// action, in red when it failed and dimmed when it was done.
fn finished_row(cells: FinishedCells) -> TableRow<'static> {
    let action_color = if cells.problem {
        Color::LightRed
    } else {
        Color::DarkGray
    };

    TableRow::new([
        Cell::from(cells.target),
        Cell::from(Line::from(cells.size).alignment(Alignment::Right)),
        Cell::from(cells.word).style(Style::new().fg(cells.color).add_modifier(Modifier::BOLD)),
        Cell::from(cells.action).style(Style::new().fg(action_color)),
    ])
}

/// What a box over the tree shows.
struct Dialog {
    title: &'static str,
    body: String,
    /// The line that stays on the box's last lines while the body scrolls.
    question: Option<&'static str>,
}

/// A centered box whose body scrolls with the move keys while its question
/// stays on its last lines, and whose title names the key that shows the rest.
fn draw_box(frame: &mut Frame, app: &mut App, dialog: &Dialog) {
    let text = match dialog.question {
        Some(question) => format!("{}\n\n{question}", dialog.body),
        None => dialog.body.clone(),
    };

    let area = modal_area(frame.area(), &text);
    let block = Block::bordered();
    let inner = block.inner(area);

    let question = dialog
        .question
        .map(|question| Paragraph::new(question).wrap(Wrap { trim: false }));

    let question_height = question.as_ref().map_or(0, |question| {
        u16::try_from(question.line_count(inner.width)).unwrap_or(u16::MAX)
    });

    // The blank line above the question goes first when the box is short.
    let gap = u16::from(question.is_some() && inner.height > question_height + 1);
    let [body_area, _, question_area] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(gap),
        Constraint::Length(question_height),
    ])
    .areas(inner);

    let body = Paragraph::new(dialog.body.as_str()).wrap(Wrap { trim: false });
    let hidden = u16::try_from(body.line_count(inner.width))
        .unwrap_or(u16::MAX)
        .saturating_sub(body_area.height);

    app.box_scroll = app.box_scroll.min(hidden);

    let title = match app.scroll_key() {
        Some(down) if body_area.height > 0 && app.box_scroll < hidden => {
            format!(" {}, {down} shows more ", dialog.title)
        }
        _ => format!(" {} ", dialog.title),
    };

    frame.render_widget(Clear, area);
    frame.render_widget(block.title(title), area);
    frame.render_widget(body.scroll((app.box_scroll, 0)), body_area);
    if let Some(question) = question {
        frame.render_widget(question, question_area);
    }
}

/// The centered area that fits `text`, as far as the screen allows.
fn modal_area(outer: Rect, text: &str) -> Rect {
    let widest = text
        .lines()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);

    let width = u16::try_from(widest + 4)
        .unwrap_or(u16::MAX)
        .min(outer.width);

    let paragraph = Paragraph::new(text.to_owned()).wrap(Wrap { trim: false });
    let height =
        u16::try_from(paragraph.line_count(width.saturating_sub(2)) + 2).unwrap_or(u16::MAX);

    let [row] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(outer);

    let [area] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(row);

    area
}
