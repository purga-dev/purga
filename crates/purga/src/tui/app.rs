//! The tree's state: which rows are open, which items are checked, and
//! what a key or the mouse does. Nothing here draws or touches the machine.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use purga_core::apply::ItemOutcome;
use purga_core::definitions::SCHEMA_VERSION;
use purga_core::detect::{ScanReport, TargetReport};
use purga_core::model::{CleanupItem, Risk, SelectedItem, Selection};
use ratatui::crossterm::event::{
    Event, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::widgets::TableState;

use crokey::{KeyCombination, key};

use super::keys::{self, Action, Keymap, KeysError};

/// A visible row, by its indices into the scan report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Row {
    Entity(usize),
    Target(usize, usize),
    Item(usize, usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Unchecked,
    Partly,
    Checked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Browse,
    /// `y` checks this protected target and records its override.
    ConfirmProtected {
        entity: usize,
        target: usize,
    },
    /// `y` checks every checkable target of this entity, unsafe ones
    /// included.
    ConfirmUnsafe {
        entity: usize,
    },
    /// `y` checks every target [`App::checkable_targets`] lists.
    ConfirmCheckAll,
    /// `y` applies the checked items.
    ConfirmApply,
    Help,
    Clean(CleanRun),
}

/// A clean as it runs, or once it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanRun {
    pub finished: Vec<ItemOutcome>,
    /// The item running now; `None` once the run ended.
    pub now: Option<SelectedItem>,
    /// Why the run stopped before its first item or halfway.
    pub stopped: Option<String>,
    pub total: usize,
}

/// What the event loop does after a key or a mouse event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Nothing,
    /// The event changes nothing on screen, so the loop skips the draw;
    /// mouse capture reports every move, and a draw for each backs the
    /// queue up behind the keys.
    Unchanged,
    Quit,
    Rescan,
    Apply(Selection),
}

/// What the tree is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Size,
    Risk,
    Name,
}

/// The sort key and its direction; changing the key keeps the direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    pub key: SortKey,
    /// Smallest, safest or A first.
    pub ascending: bool,
}

impl Order {
    fn next(self) -> Self {
        let key = match self.key {
            SortKey::Size => SortKey::Risk,
            SortKey::Risk => SortKey::Name,
            SortKey::Name => SortKey::Size,
        };

        Self { key, ..self }
    }
}

/// A row to order, by its index among its siblings.
struct Ranked {
    index: usize,
    size: Option<u64>,
    risk: Option<Risk>,
    /// The text the row shows, lowercased.
    name: String,
}

type ItemIndex = (usize, usize, usize);
type TargetIndex = (usize, usize);

/// A second click on a row this soon after the first opens it.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// The row under a click, and the click's column inside the tree.
struct Place {
    index: usize,
    row: Row,
    column: u16,
}

/// A click on a row that checked it, and the checks before it, so a second
/// click soon after opens the row instead.
struct RowClick {
    row: Row,
    line: u16,
    time: Instant,
    checked: BTreeSet<ItemIndex>,
}

pub struct App {
    pub report: ScanReport,
    /// Definition files that were skipped, one line each.
    pub problems: Vec<String>,
    pub screen: Screen,
    pub table: TableState,
    open: BTreeSet<Row>,
    checked: BTreeSet<ItemIndex>,
    confirmed: BTreeSet<(usize, usize)>,
    /// The last key asked to clean while nothing was checked.
    pub nothing_checked: bool,
    pub keys: Keymap,
    /// Why `config.yaml` was not used, when it was not.
    pub keys_problem: Option<String>,
    /// Where the last frame drew the tree, header row included, so a
    /// click finds its row.
    pub table_area: Rect,
    last_click: Option<RowClick>,
    /// How many lines of the open box are scrolled off its top.
    pub box_scroll: u16,
    pub order: Order,
}

impl App {
    /// Entities start open and targets closed, the cursor on the first row.
    pub fn new(report: ScanReport, problems: Vec<String>) -> Self {
        let open = (0..report.entities.len()).map(Row::Entity).collect();

        Self {
            report,
            problems,
            screen: Screen::Browse,
            table: TableState::default().with_selected(Some(0)),
            open,
            checked: BTreeSet::new(),
            confirmed: BTreeSet::new(),
            nothing_checked: false,
            keys: Keymap::default(),
            keys_problem: None,
            table_area: Rect::default(),
            last_click: None,
            box_scroll: 0,
            order: Order {
                key: SortKey::Size,
                ascending: false,
            },
        }
    }

    /// The keymap `config.yaml` gave, or the defaults and why the file was
    /// not used.
    pub fn with_keys(mut self, loaded: Result<Keymap, KeysError>) -> Self {
        match loaded {
            Ok(keys) => self.keys = keys,
            Err(error) => self.keys_problem = Some(error.to_string()),
        }

        self
    }

    /// The targets `check_all` checks: every offered one but an
    /// unconfirmed protected one.
    pub fn checkable_targets(&self) -> Vec<TargetIndex> {
        (0..self.report.entities.len())
            .flat_map(|entity| self.checkable(entity))
            .filter_map(|row| match row {
                Row::Target(entity, target) => Some((entity, target)),
                Row::Entity(_) | Row::Item(..) => None,
            })
            .collect()
    }

    /// The checked targets, each once, in report order.
    pub fn checked_targets(&self) -> Vec<TargetIndex> {
        let mut targets: Vec<TargetIndex> = self
            .checked
            .iter()
            .map(|(entity, target, _)| (*entity, *target))
            .collect();

        targets.dedup();

        targets
    }

    /// The highest risk among the targets `entity` offers.
    pub fn highest_risk(&self, entity: usize) -> Option<Risk> {
        self.offered_targets(entity)
            .into_iter()
            .filter_map(|row| match row {
                Row::Target(entity, target) => self.target(entity, target),
                Row::Entity(_) | Row::Item(..) => None,
            })
            .map(|report| report.risk)
            .max()
    }

    /// The visible rows, in [`Self::order`].
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();

        let entities = self.ordered(self.report.entities.iter().enumerate().map(
            |(index, entity)| {
                let sizes = entity.targets.iter().flat_map(|target| &target.items);

                Ranked {
                    index,
                    size: known_size(sizes.map(|item| item.size_bytes)),
                    risk: self.highest_risk(index),
                    name: entity.name.to_lowercase(),
                }
            },
        ));

        for entity_index in entities {
            let targets = self.offered_targets(entity_index);
            if targets.is_empty() {
                continue;
            }

            rows.push(Row::Entity(entity_index));
            if !self.is_open(Row::Entity(entity_index)) {
                continue;
            }

            for target in targets {
                self.push_target(&mut rows, target);
            }
        }

        rows
    }

    fn push_target(&self, rows: &mut Vec<Row>, target_row: Row) {
        rows.push(target_row);
        let Row::Target(entity, target) = target_row else {
            return;
        };

        if !self.is_open(target_row) {
            return;
        }

        let Some(report) = self.target(entity, target) else {
            return;
        };

        let items = self.ordered(report.items.iter().enumerate().map(|(index, item)| Ranked {
            index,
            size: item.size_bytes,
            risk: Some(item.risk),
            name: item.action.subject().to_lowercase(),
        }));

        rows.extend(
            items
                .into_iter()
                .map(|item| Row::Item(entity, target, item)),
        );
    }

    pub fn is_open(&self, row: Row) -> bool {
        self.open.contains(&row)
    }

    pub fn check(&self, row: Row) -> Check {
        let items = self.items_of(row);
        let checked = items
            .iter()
            .filter(|index| self.checked.contains(index))
            .count();

        if checked == 0 {
            return Check::Unchecked;
        }

        if checked == items.len() {
            return Check::Checked;
        }

        Check::Partly
    }

    pub fn target(&self, entity: usize, target: usize) -> Option<&TargetReport> {
        self.report.entities.get(entity)?.targets.get(target)
    }

    pub fn item(&self, (entity, target, item): ItemIndex) -> Option<&CleanupItem> {
        self.target(entity, target)?.items.get(item)
    }

    /// The checked items, in report order.
    pub fn checked_items(&self) -> Vec<&CleanupItem> {
        self.checked
            .iter()
            .filter_map(|index| self.item(*index))
            .collect()
    }

    /// Whether `key` stops a running clean: the keys that quit its result.
    pub fn stops(&self, key: KeyEvent) -> bool {
        self.keys.action(keys::combination(key)) == Some(Action::Quit)
    }

    /// What a terminal event asks for; a resize changes nothing in the
    /// tree but still needs a draw at the new size.
    pub fn event(&mut self, event: Event, now: Instant) -> Request {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.handle(key),
            Event::Mouse(mouse) => self.mouse(mouse, now),
            Event::Resize(..) => Request::Nothing,
            _ => Request::Unchanged,
        }
    }

    /// A key held with Ctrl or Alt that runs no action does nothing, so
    /// Ctrl+y never confirms.
    pub fn handle(&mut self, key: KeyEvent) -> Request {
        self.last_click = None;

        let key = keys::combination(key);
        let action = self.keys.action(key);
        if action.is_none()
            && key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Request::Nothing;
        }

        if !matches!(self.screen, Screen::Browse | Screen::Clean(_))
            && !self.answers(key)
            && self.scroll_box(action)
        {
            return Request::Nothing;
        }

        match self.screen {
            Screen::Browse => self.browse(action),
            Screen::ConfirmProtected { entity, target } if self.keys.typed(key, 'y') => {
                self.confirm(entity, target);
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::ConfirmProtected { .. } => {
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::ConfirmUnsafe { entity } if self.keys.typed(key, 'y') => {
                self.check_entity(entity);
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::ConfirmUnsafe { .. } => {
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::ConfirmCheckAll if self.keys.typed(key, 'y') => {
                self.check_all();
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::ConfirmCheckAll => {
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::ConfirmApply if self.keys.typed(key, 'y') => Request::Apply(self.selection()),
            Screen::ConfirmApply => {
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::Help => {
                self.screen = Screen::Browse;

                Request::Nothing
            }
            Screen::Clean(_) if action == Some(Action::Quit) => Request::Quit,
            Screen::Clean(_) => Request::Rescan,
        }
    }

    /// Whether `key` answers the open box rather than scrolling it, even
    /// when a move action is bound to it: Esc always, `y` in a box that asks.
    fn answers(&self, key: KeyCombination) -> bool {
        key == key!(esc) || (self.screen != Screen::Help && self.keys.typed(key, 'y'))
    }

    /// The label of the first key that scrolls the open box down.
    pub fn scroll_key(&self) -> Option<String> {
        self.keys
            .keys(Action::Down)
            .find(|key| !self.answers(*key))
            .map(keys::label)
    }

    /// Scrolls the open box one line for a move action, and says whether
    /// `action` was one.
    fn scroll_box(&mut self, action: Option<Action>) -> bool {
        match action {
            Some(Action::Down) => self.box_scroll = self.box_scroll.saturating_add(1),
            Some(Action::Up) => self.box_scroll = self.box_scroll.saturating_sub(1),
            _ => return false,
        }

        true
    }

    fn browse(&mut self, action: Option<Action>) -> Request {
        let rows = self.rows();
        let cursor = self.table.selected().unwrap_or(0);

        let current = rows.get(cursor).copied();
        self.nothing_checked = false;
        self.box_scroll = 0;

        match action {
            Some(Action::Quit) => return Request::Quit,
            Some(Action::Rescan) => return Request::Rescan,
            Some(Action::Help) => self.screen = Screen::Help,
            Some(Action::Down) => self.move_down(rows.len(), 1),
            Some(Action::Up) => self.move_up(1),
            Some(Action::First) => self.table.select(Some(0)),
            Some(Action::Last) => self.table.select(Some(rows.len().saturating_sub(1))),
            Some(Action::PageDown) => self.move_down(rows.len(), self.page()),
            Some(Action::PageUp) => self.move_up(self.page()),
            Some(Action::Open) => self.expand(current),
            Some(Action::Close) => self.close(current, &rows),
            Some(Action::CollapseAll) => self.collapse_all(current),
            Some(Action::ExpandAll) => {
                self.expand_all();
                self.select_row(current);
            }
            Some(Action::Check) => self.toggle(current),
            Some(Action::CheckSafe) => self.check_safe(),
            Some(Action::CheckAll) if !self.checkable_targets().is_empty() => {
                self.screen = Screen::ConfirmCheckAll;
            }
            Some(Action::UncheckAll) => self.checked.clear(),
            Some(Action::Sort) => {
                self.order = self.order.next();
                self.select_row(current);
            }
            Some(Action::Reverse) => {
                self.order.ascending = !self.order.ascending;
                self.select_row(current);
            }
            Some(Action::Clean) if self.checked.is_empty() => self.nothing_checked = true,
            Some(Action::Clean) => self.screen = Screen::ConfirmApply,
            Some(Action::CheckAll) | None => {}
        }

        Request::Nothing
    }

    /// The rows one page key moves: what the last frame showed of the tree.
    fn page(&self) -> usize {
        usize::from(self.table_area.height.saturating_sub(1))
    }

    /// The wheel moves the cursor a row; a left click selects and checks the
    /// row under it. Only the tree takes the mouse, and only these events.
    pub fn mouse(&mut self, event: MouseEvent, now: Instant) -> Request {
        if !matches!(
            event.kind,
            MouseEventKind::ScrollDown
                | MouseEventKind::ScrollUp
                | MouseEventKind::Down(MouseButton::Left)
        ) {
            return Request::Unchanged;
        }

        let rows = self.rows();
        if event.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(previous) = self.last_click.take()
            && now.saturating_duration_since(previous.time) < DOUBLE_CLICK
            && event.row == previous.line
        {
            self.checked = previous.checked;
            self.screen = Screen::Browse;
            self.fold(previous.row);

            return Request::Nothing;
        }

        if !matches!(self.screen, Screen::Browse | Screen::Clean(_)) {
            self.scroll_box(match event.kind {
                MouseEventKind::ScrollDown => Some(Action::Down),
                MouseEventKind::ScrollUp => Some(Action::Up),
                _ => None,
            });

            return Request::Nothing;
        }

        if self.screen != Screen::Browse
            || !self
                .table_area
                .contains(Position::new(event.column, event.row))
        {
            return Request::Nothing;
        }

        if event.kind == MouseEventKind::Down(MouseButton::Left) {
            self.click(&rows, event, now);
            return Request::Nothing;
        }

        self.nothing_checked = false;
        if event.kind == MouseEventKind::ScrollDown {
            self.move_down(rows.len(), 1);
        } else {
            self.move_up(1);
        }

        Request::Nothing
    }

    fn move_down(&mut self, rows: usize, by: usize) {
        let cursor = self.table.selected().unwrap_or(0);
        self.table
            .select(Some((cursor + by).min(rows.saturating_sub(1))));
    }

    fn move_up(&mut self, by: usize) {
        let cursor = self.table.selected().unwrap_or(0);
        self.table.select(Some(cursor.saturating_sub(by)));
    }

    /// The box checks, the arrow opens, and the rest of the row checks
    /// until a second click opens it.
    fn click(&mut self, rows: &[Row], event: MouseEvent, now: Instant) {
        let Some(Place { index, row, column }) = self.place(rows, event.column, event.row) else {
            return;
        };

        self.nothing_checked = false;
        self.table.select(Some(index));

        // The columns of the checkbox and the arrow in each kind of row `view::table_row` draws.
        let (box_start, arrow) = match row {
            Row::Entity(_) => (0, Some(4)),
            Row::Target(..) => (2, Some(6)),
            Row::Item(..) => (6, None),
        };

        if (box_start..box_start + 3).contains(&column) {
            self.toggle(Some(row));
            return;
        }

        if arrow == Some(column) {
            self.fold(row);
            return;
        }

        let checked = self.checked.clone();
        self.toggle(Some(row));

        self.last_click = Some(RowClick {
            row,
            line: event.row,
            time: now,
            checked,
        });
    }

    fn place(&self, rows: &[Row], column: u16, line: u16) -> Option<Place> {
        let area = self.table_area;
        let first_row = area.y.saturating_add(1);
        if line < first_row {
            return None;
        }

        let index = self.table.offset() + usize::from(line - first_row);
        let row = rows.get(index).copied()?;

        Some(Place {
            index,
            row,
            column: column - area.x,
        })
    }

    fn fold(&mut self, row: Row) {
        if !matches!(row, Row::Item(..)) && !self.open.remove(&row) {
            self.open.insert(row);
        }
    }

    fn confirm(&mut self, entity: usize, target: usize) {
        self.confirmed.insert((entity, target));
        self.set(Row::Target(entity, target), true);
    }

    fn expand(&mut self, row: Option<Row>) {
        let Some(row) = row.filter(|row| !matches!(row, Row::Item(..))) else {
            return;
        };

        self.open.insert(row);
    }

    /// Collapse every row and keep the cursor on the entity it was in.
    fn collapse_all(&mut self, current: Option<Row>) {
        self.open.clear();

        if let Some(Row::Entity(entity) | Row::Target(entity, _) | Row::Item(entity, _, _)) =
            current
        {
            self.select_row(Some(Row::Entity(entity)));
        }
    }

    /// The cursor stays on `row` when the rows around it move.
    fn select_row(&mut self, row: Option<Row>) {
        if let Some(index) = self.rows().iter().position(|shown| Some(*shown) == row) {
            self.table.select(Some(index));
        }
    }

    fn expand_all(&mut self) {
        for (entity, report) in self.report.entities.iter().enumerate() {
            self.open.insert(Row::Entity(entity));
            self.open
                .extend((0..report.targets.len()).map(|target| Row::Target(entity, target)));
        }
    }

    /// An open row closes; anything else moves the cursor to its parent.
    fn close(&mut self, row: Option<Row>, rows: &[Row]) {
        let Some(row) = row else {
            return;
        };

        if self.open.remove(&row) {
            return;
        }

        let parent = match row {
            Row::Entity(_) => return,
            Row::Target(entity, _) => Row::Entity(entity),
            Row::Item(entity, target, _) => Row::Target(entity, target),
        };

        self.table
            .select(rows.iter().position(|candidate| *candidate == parent));
    }

    fn toggle(&mut self, row: Option<Row>) {
        let Some(row) = row else {
            return;
        };

        if let Row::Entity(entity) = row {
            let targets = self.checkable(entity);

            let check = targets
                .iter()
                .any(|target| self.check(*target) != Check::Checked);

            if !self.unchecked_unsafe(entity).is_empty() {
                self.box_scroll = 0;
                self.screen = Screen::ConfirmUnsafe { entity };
                return;
            }

            for target in targets {
                self.set(target, check);
            }

            return;
        }

        let check = self.check(row) != Check::Checked;

        if check && let Some(Row::Target(entity, target)) = self.unconfirmed_protected(row) {
            self.box_scroll = 0;
            self.screen = Screen::ConfirmProtected { entity, target };
            return;
        }

        self.set(row, check);
    }

    /// The protected target row a check of `row` needs confirmed first; an
    /// entity row skips its protected targets instead.
    fn unconfirmed_protected(&self, row: Row) -> Option<Row> {
        let (entity, target) = match row {
            Row::Entity(_) => return None,
            Row::Target(entity, target) | Row::Item(entity, target, _) => (entity, target),
        };

        let is_protected = self.target(entity, target)?.risk == Risk::Protected;
        let is_confirmed = self.confirmed.contains(&(entity, target));

        (is_protected && !is_confirmed).then_some(Row::Target(entity, target))
    }

    /// Indices in [`Self::order`]; an unknown size is smaller than any
    /// known one, and a tie keeps report order in both directions.
    fn ordered(&self, ranked: impl Iterator<Item = Ranked>) -> Vec<usize> {
        let mut ranked: Vec<Ranked> = ranked.collect();
        ranked.sort_by(|left, right| {
            let ascending = match self.order.key {
                SortKey::Size => left.size.cmp(&right.size),
                SortKey::Risk => left.risk.cmp(&right.risk),
                SortKey::Name => left.name.cmp(&right.name),
            };

            if self.order.ascending {
                ascending
            } else {
                ascending.reverse()
            }
        });

        ranked.into_iter().map(|row| row.index).collect()
    }

    fn check_entity(&mut self, entity: usize) {
        for target in self.checkable(entity) {
            self.set(target, true);
        }
    }

    /// The unsafe targets of `entity` that a check of its row would check
    /// now.
    pub fn unchecked_unsafe(&self, entity: usize) -> Vec<TargetIndex> {
        self.checkable(entity)
            .into_iter()
            .filter(|row| self.check(*row) != Check::Checked)
            .filter_map(|row| match row {
                Row::Target(entity, target) => Some((entity, target)),
                Row::Entity(_) | Row::Item(..) => None,
            })
            .filter(|(entity, target)| {
                self.target(*entity, *target)
                    .is_some_and(|report| report.risk == Risk::Unsafe)
            })
            .collect()
    }

    fn checkable(&self, entity: usize) -> Vec<Row> {
        self.offered_targets(entity)
            .into_iter()
            .filter(|target| self.unconfirmed_protected(*target).is_none())
            .collect()
    }

    /// The target rows of `entity` that offer at least one item, in row
    /// order.
    fn offered_targets(&self, entity: usize) -> Vec<Row> {
        let Some(report) = self.report.entities.get(entity) else {
            return Vec::new();
        };

        let sized = report
            .targets
            .iter()
            .enumerate()
            .filter(|(_, target)| !target.items.is_empty())
            .map(|(index, target)| Ranked {
                index,
                size: known_size(target.items.iter().map(|item| item.size_bytes)),
                risk: Some(target.risk),
                name: target.label.to_lowercase(),
            });

        self.ordered(sized)
            .into_iter()
            .map(|target| Row::Target(entity, target))
            .collect()
    }

    fn check_all(&mut self) {
        for (entity, target) in self.checkable_targets() {
            self.set(Row::Target(entity, target), true);
        }
    }

    fn check_safe(&mut self) {
        let safe: Vec<Row> = self
            .report
            .entities
            .iter()
            .enumerate()
            .flat_map(|(entity, report)| {
                report
                    .targets
                    .iter()
                    .enumerate()
                    .filter(|(_, target)| target.risk == Risk::Safe)
                    .map(move |(target, _)| Row::Target(entity, target))
            })
            .collect();

        for row in safe {
            self.set(row, true);
        }
    }

    fn set(&mut self, row: Row, check: bool) {
        for index in self.items_of(row) {
            if check {
                self.checked.insert(index);
                continue;
            }

            self.checked.remove(&index);
        }
    }

    fn items_of(&self, row: Row) -> Vec<ItemIndex> {
        let targets = match row {
            Row::Item(entity, target, item) => return vec![(entity, target, item)],
            Row::Target(..) => vec![row],
            Row::Entity(entity) => self.offered_targets(entity),
        };

        targets
            .into_iter()
            .filter_map(|target| match target {
                Row::Target(entity, target) => Some((entity, target)),
                Row::Entity(_) | Row::Item(..) => None,
            })
            .flat_map(|(entity, target)| {
                let items = self
                    .target(entity, target)
                    .map_or(0, |report| report.items.len());

                (0..items).map(move |item| (entity, target, item))
            })
            .collect()
    }

    fn selection(&self) -> Selection {
        let items = self
            .checked_items()
            .into_iter()
            .map(|item| SelectedItem {
                entity_id: item.entity_id.clone(),
                target_id: item.target_id.clone(),
                action: item.action.clone(),
            })
            .collect();

        let protected_overrides = self
            .confirmed
            .iter()
            .filter_map(|(entity, target)| {
                let entity_id = &self.report.entities.get(*entity)?.id;
                let target_id = &self.target(*entity, *target)?.id;

                Some(format!("{entity_id}/{target_id}"))
            })
            .collect();

        Selection {
            schema: SCHEMA_VERSION,
            items,
            protected_overrides,
        }
    }
}

/// The sum of the known sizes; `None` when no size is known.
fn known_size(sizes: impl Iterator<Item = Option<u64>>) -> Option<u64> {
    sizes.fold(None, |total, size| match (total, size) {
        (None, None) => None,
        (total, size) => Some(total.unwrap_or(0) + size.unwrap_or(0)),
    })
}
