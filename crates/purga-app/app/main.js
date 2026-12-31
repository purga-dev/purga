// The window: scan, check what to clean, confirm, clean. It reaches the
//  machine only through the `purga` module, whose `scan` and `apply` take and
//  return the JSON of `purga scan --json` and `purga apply`.

import { View, div } from "gpui-kit";
import { v_flex, h_flex, Checkbox } from "gpui-base";
import { Button, Tag, TitleBar } from "gpui-component";
import { scan, apply } from "purga";
/** @import { AsyncContext, Context, Element, FocusHandle, KeyEvent, NativeElement } from "gpui-kit" */
/** @import { Action, Entity, HeldBack, ItemOutcome, Target } from "purga" */

/** @typedef {Target & { key: string, entity: string, kind: Entity["kind"] }} Row A target with items, keyed `entity/target`, with its entity's name and kind. */
/** @typedef {{ cleaned: string[], freed: (number | null)[], problems: string[] }} Outcome What the last clean did. */

const SELECTION_SCHEMA = 1;

/** How many paths of one row the question shows before folding the rest under "and N more". */
const SHOWN_ITEMS = 3;

/** What `total` says of items whose size no one knows. */
const UNKNOWN = "size unknown";

/** The sections of the list, in the order they show. */
const SECTIONS = [
  { kind: "application", title: "Apps and games" },
  { kind: "service", title: "Background services" },
  { kind: "toolchain", title: "Developer tools" },
  { kind: "system", title: "System" },
];

export default class Purga extends View {
  /**
   * Sets the empty state and starts the first scan.
   * @param {unknown} _props
   * @param {AsyncContext} cx
   * @returns {void}
   */
  init(_props, cx) {
    // Set here, not as class fields: `View` calls `init` from `super()`, and
    //  a field declaration would then overwrite it with `undefined`.
    //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/mod.rs#6882
    /** @type {"scanning" | "ready" | "confirming" | "cleaning" | "failed"} */
    this.phase = "scanning";
    this.error = "";

    /** @type {Row[]} */
    this.targets = [];
    /** @type {Map<string, string>} */
    this.names = new Map();
    /** @type {string[]} */
    this.warnings = [];
    /** @type {string[]} */
    this.heldBack = [];
    /** @type {Outcome | null} */
    this.outcome = null;

    /** @type {Set<string>} */
    this.checked = new Set();
    /** @type {Set<string>} */
    this.unfolded = new Set();

    /** @type {FocusHandle} */
    this.keyboard = cx.focus_handle();
    this.rescan(cx);
  }

  /**
   * Scans again and keeps only the checks whose rows are still there, so a
   * row that changed under the user is never cleaned unseen.
   * @param {Context} cx
   * @returns {void}
   */
  rescan(cx) {
    this.phase = "scanning";
    cx.notify();

    cx.spawn(async (cx) => {
      try {
        const { report, warnings } = await scan();
        this.names = new Map(
          report.entities.flatMap((entity) => entity.targets.map((target) => [`${entity.id}/${target.id}`, title(entity.name, target.label)])),
        );

        this.targets = report.entities
          .flatMap((entity) =>
            entity.targets
              .filter((target) => target.items.length > 0)
              .map((target) => ({
                ...target,
                key: `${entity.id}/${target.id}`,
                entity: entity.name,
                kind: entity.kind,
              })),
          )
          .sort((left, right) => known(right) - known(left));

        this.warnings = warnings;
        this.heldBack = heldBack(report.not_cleaned, this.names);
        this.checked = new Set([...this.checked].filter((key) => this.cleanable().some((target) => target.key === key)));

        this.phase = "ready";
      } catch (error) {
        this.error = error instanceof Error ? error.message : String(error);
        this.phase = "failed";
      }
      cx.notify();
    });
  }

  /**
   * Checks or unchecks the row `key`. It only marks the row: nothing is
   * cleaned before the question.
   * @param {string} key
   * @param {boolean} checked
   * @param {Context} cx
   * @returns {void}
   */
  toggle(key, checked, cx) {
    if (checked) this.checked.add(key);
    else this.checked.delete(key);
    cx.notify();
  }

  /**
   * Opens or closes the folded part `fold`.
   * @param {string} fold
   * @param {Context} cx
   * @returns {void}
   */
  unfold(fold, cx) {
    if (this.unfolded.has(fold)) this.unfolded.delete(fold);
    else this.unfolded.add(fold);
    cx.notify();
  }

  /**
   * The rows the window may clean.
   * @returns {Row[]}
   */
  cleanable() {
    return this.targets.filter((target) => !terminalReason(target));
  }

  /**
   * The checked rows the window may clean.
   * @returns {Row[]}
   */
  chosen() {
    return this.cleanable().filter((target) => this.checked.has(target.key));
  }

  /**
   * Asks before the clean, or goes back from the question. The question is
   * drawn by this view, not a dialog: a clean started from a dialog belongs to
   * the dialog's view, and `gpui-shell` never returns its result once that view
   * is closed. Escape answers "Keep them".
   * https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/scheduler.rs#909
   * @param {"ready" | "confirming"} phase
   * @param {Context} cx
   * @returns {void}
   */
  confirm(phase, cx) {
    this.phase = phase;
    if (phase === "confirming") this.keyboard.focus();
    cx.notify();
  }

  /**
   * Cleans the chosen rows through `purga apply`, then scans again, so the
   * window shows what is left.
   * @param {Context} cx
   * @returns {void}
   */
  clean(cx) {
    const selection = {
      schema: SELECTION_SCHEMA,
      items: this.chosen().flatMap((target) =>
        target.items.map((item) => ({
          entity_id: item.entity_id,
          target_id: item.target_id,
          action: item.action,
        })),
      ),
    };

    this.phase = "cleaning";
    this.outcome = null;
    cx.notify();

    cx.spawn(async (cx) => {
      try {
        // As text: `gpui-shell` refuses an array of over 10,000 items.
        //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/host_modules.rs#88
        const { outcomes, error } = await apply(JSON.stringify(selection));
        this.outcome = summary(outcomes, error, this.names);
        this.checked.clear();
      } catch (error) {
        this.outcome = {
          cleaned: [],
          freed: [],
          problems: [error instanceof Error ? error.message : String(error)],
        };
      }
      this.rescan(cx);
    });
  }

  /**
   * The window: the title bar, the headline, the list and the action bar,
   * drawn from the state alone on each `cx.notify()`.
   * @param {Context} cx
   * @returns {Element}
   */
  render(cx) {
    return v_flex()
      .size_full()
      .bg(cx.theme().colors.background)
      .text_color(cx.theme().colors.foreground)
      .track_focus(this.keyboard)
      .on_key_down((/** @type {KeyEvent} */ event, cx) => {
        if (this.phase === "confirming" && event.keystroke === "escape") this.confirm("ready", cx);
      })
      .child(new TitleBar().child(div().text_size(13).child("purga")))
      .child(v_flex().id(this.phase === "confirming" ? "question" : "list").flex_1().min_h_0().overflow_y_scroll().px(24).py(20).gap(16).children(this.body(cx)))
      .when(this.phase !== "scanning" && this.phase !== "cleaning", (window) => window.child(this.bar(cx)));
  }

  /**
   * The headline, then what the current phase shows under it.
   * @param {Context} cx
   * @returns {Element[]}
   */
  body(cx) {
    if (this.phase === "scanning" || this.phase === "cleaning") {
      const doing = this.phase === "scanning" ? "Looking for what can be cleaned…" : "Cleaning…";

      return [headline(doing), ...this.outcomeAlerts(cx)];
    }

    if (this.phase === "failed") {
      return [
        ...this.outcomeAlerts(cx),
        notice("The scan failed", "purga could not finish looking through your folders.", true, cx),
        this.fold("error", "Show details", [muted(this.error, cx)]),
      ];
    }

    if (this.phase === "confirming") return this.question(cx);

    const cleanable = this.cleanable();
    const amount = size(cleanable);
    const top =
      cleanable.length > 0
        ? headline(amount === UNKNOWN ? "Some space can be cleaned" : `${amount} can be cleaned`)
        : headline(this.heldBack.length === 0 && this.targets.length === 0 ? "Nothing to clean right now" : "Nothing can be cleaned here right now");

    return [top, ...this.outcomeAlerts(cx), ...this.sections(cx), ...this.warningAlert(cx), ...this.folds(cx)];
  }

  /**
   * What the last clean freed, and every item it could not clean, in red.
   * @param {Context} cx
   * @returns {Element[]}
   */
  outcomeAlerts(cx) {
    if (!this.outcome) return [];

    const { cleaned, freed, problems } = this.outcome;
    const alerts = problems.map((problem) => notice("Not cleaned", problem, true, cx));

    if (cleaned.length === 0) return alerts;

    const amount = total(freed);

    return [notice(amount === UNKNOWN ? "Cleaned" : `Freed ${amount}`, cleaned.join(", "), false, cx), ...alerts];
  }

  /**
   * One alert for the definition files the scan skipped, their errors folded
   * under it.
   * @param {Context} cx
   * @returns {Element[]}
   */
  warningAlert(cx) {
    if (this.warnings.length === 0) return [];

    const skipped =
      this.warnings.length === 1
        ? "A cleaning rule file has a mistake."
        : `${this.warnings.length} cleaning rule files have mistakes.`;

    return [
      notice("Some cleaning rules could not be loaded", skipped, true, cx),
      this.fold(
        "warnings",
        "Show the mistakes",
        this.warnings.map((warning) => muted(warning, cx)),
      ),
    ];
  }

  /**
   * The rows the window can clean, one section per kind, largest first.
   * @param {Context} cx
   * @returns {Element[]}
   */
  sections(cx) {
    const cleanable = this.cleanable();
    return SECTIONS.flatMap(({ kind, title }) => {
      const rows = cleanable.filter((target) => target.kind === kind);
      if (rows.length === 0) return [];

      return [
        v_flex()
          .gap(4)
          .child(label(title, cx))
          .children(rows.map((target) => this.row(target, cx))),
      ];
    });
  }

  /**
   * One row: the whole row is the checkbox, so a press anywhere on it checks it.
   * @param {Row} target
   * @param {Context} cx
   * @returns {Element}
   */
  row(target, cx) {
    const name = title(target.entity, target.label);
    const checked = this.checked.has(target.key);
    const details = v_flex().flex_1().min_w_0().gap(2).child(named(target, name)).child(muted(target.description, cx));

    return Checkbox.new(`target-${target.key}`)
      .checked(checked)
      .accessibility_label(name)
      .on_change((checked, cx) => this.toggle(target.key, checked, cx))
      .w_full()
      .px(12)
      .py(10)
      .rounded(6)
      .hover((style) => style.bg(cx.theme().colors.muted))
      .child(
        h_flex()
          .w_full()
          .gap(12)
          .child(tick(checked, cx))
          .child(details)
          .child(
            div()
              .flex_none()
              .text_size(13)
              .child(size([target])),
          ),
      );
  }

  /**
   * The rows only a terminal can clean, and what the scan held back, each
   * folded: neither takes a press here.
   * @param {Context} cx
   * @returns {Element[]}
   */
  folds(cx) {
    const terminal = this.targets.filter((target) => terminalReason(target));
    const folds = [];
    if (terminal.length > 0) {
      const why = muted("They need your password or extra care, so purga leaves them to the command line.", cx);

      const lines = terminal.map((target) => line(title(target.entity, target.label), `${size([target])}, ${terminalReason(target)}`, cx));

      folds.push(this.fold("terminal", `${terminal.length} ${terminal.length === 1 ? "needs" : "need"} the command line, ${size(terminal)}`, [why, ...lines]));
    }

    if (this.heldBack.length > 0) {
      const lines = this.heldBack.map((held) => muted(held, cx));
      folds.push(this.fold("held", `${this.heldBack.length} left alone for now`, lines));
    }

    return folds;
  }

  /**
   * A part that opens on a press of its title.
   * @param {string} id
   * @param {string} caption
   * @param {Element[]} lines
   * @returns {Element}
   */
  fold(id, caption, lines) {
    const open = this.unfolded.has(id);
    return v_flex()
      .child(
        h_flex()
          .pl(4)
          .child(
            Button.new(`fold-${id}`)
              .ghost()
              .size("small")
              .label(`${open ? "▾" : "▸"} ${caption}`)
              .on_click((_event, cx) => this.unfold(id, cx)),
          ),
      )
      .when(open, (fold) => fold.child(v_flex().gap(6).pl(24).pt(4).children(lines)));
  }

  /**
   * The question before a clean: what goes, the first paths and commands of
   * each row shown and the rest folded, as `purga clean` prints each one before it asks.
   * @param {Context} cx
   * @returns {Element[]}
   */
  question(cx) {
    const chosen = this.chosen();
    const lines = chosen.map((target) =>
      v_flex()
        .gap(4)
        .child(
          h_flex()
            .gap(16)
            .items_start()
            .child(named(target, title(target.entity, target.label)).flex_1().min_w_0())
            .child(text(size([target])).flex_none()),
        )
        .children(target.items.slice(0, SHOWN_ITEMS).map((item) => muted(subject(item.action), cx)))
        .when(target.items.length > SHOWN_ITEMS, (row) =>
          row.child(
            this.fold(
              `more-${target.key}`,
              `and ${target.items.length - SHOWN_ITEMS} more`,
              target.items.slice(SHOWN_ITEMS).map((item) => muted(subject(item.action), cx)),
            ),
          ),
        ),
    );

    const amount = size(chosen);

    return [headline(amount === UNKNOWN ? "Delete these for good?" : `Delete ${amount} for good?`), ...lines];
  }

  /**
   * The bar under the list: what is selected, and the one action for the phase.
   * "Keep them" takes the place of "Clean selected" and "Delete for good" sits
   * at the other end, so the second press of a double press never deletes.
   * @param {Context} cx
   * @returns {Element}
   */
  bar(cx) {
    const chosen = this.chosen();
    const summary = chosen.length === 0 ? "Nothing selected" : `${count(chosen.length, "selected")}, ${size(chosen)}`;
    /** @type {Element} */
    let left = this.phase === "ready" && this.cleanable().length > 0 ? muted(summary, cx).flex_1().min_w_0() : div();

    const again = (/** @type {unknown} */ _event, /** @type {Context} */ cx) => {
      this.outcome = null;
      this.rescan(cx);
    };

    /** @type {Element[]} */
    let buttons = [];
    if (this.phase === "confirming") {
      left = Button.new("delete")
        .primary()
        .label("Delete for good")
        .on_click((_event, cx) => this.clean(cx));

      buttons = [
        Button.new("keep")
          .outline()
          .label("Keep them")
          .on_click((_event, cx) => this.confirm("ready", cx)),
      ];
    } else if (this.phase === "ready" && this.cleanable().length > 0) {
      buttons = [
        Button.new("scan").outline().label("Scan again").on_click(again),
        Button.new("clean")
          .primary()
          .label("Clean selected")
          .disabled(chosen.length === 0)
          .on_click((_event, cx) => this.confirm("confirming", cx)),
      ];
    } else if (this.phase === "ready" || this.phase === "failed") {
      buttons = [Button.new("scan").primary().label("Scan again").on_click(again)];
    }

    return h_flex()
      .flex_none()
      .items_center()
      .justify_between()
      .gap(12)
      .px(24)
      .py(12)
      .border_t(1)
      .border_color(cx.theme().colors.border)
      .child(left)
      .child(h_flex().flex_none().gap(8).children(buttons));
  }
}

/**
 * Why the window leaves `target` to a terminal, or "" when it can clean it.
 * The window cleans what `purga clean` cleans: an `unsafe` or `protected`
 * target needs the selection file `purga apply` reads, and one that needs
 * `sudo` has no terminal here to ask for the password.
 * @param {Target} target
 * @returns {string}
 */
function terminalReason(target) {
  if (target.risk === "unsafe" || target.risk === "protected") return "needs extra care: clean it with purga apply";
  if (target.elevate) return "needs your password: clean it with purga clean";
  return "";
}

/**
 * What the scan held back, one line per target and reason, with the sentence
 * Rust puts in `text`: without it a cache whose program is open would vanish
 * with no reason.
 * @param {HeldBack[]} notCleaned
 * @param {Map<string, string>} names
 * @returns {string[]}
 */
function heldBack(notCleaned, names) {
  /** @type {Map<string, { key: string, whole: boolean, why: string, items: number }>} */
  const lines = new Map();
  for (const held of notCleaned) {
    const line = {
      key: `${held.entity_id}/${held.target_id}`,
      whole: held.item == null,
      why: held.reason.text,
      items: 0,
    };

    const group = JSON.stringify([line.key, line.whole, line.why]);
    if (!lines.has(group)) lines.set(group, line);
    lines.get(group).items += 1;
  }

  return [...lines.values()].map(
    ({ key, whole, why, items }) => `${names.get(key) ?? key}${whole ? "" : `, ${count(items, items === 1 ? "item" : "items")}`}: ${why}`,
  );
}

/**
 * What a clean did: the rows it cleaned and what they freed, then one line per
 * item it did not clean, with its path or command, then the error that
 * stopped it, if one did.
 * @param {ItemOutcome[]} outcomes
 * @param {string | null} error
 * @param {Map<string, string>} names
 * @returns {Outcome}
 */
function summary(outcomes, error, names) {
  /** @type {Set<string>} */
  const cleaned = new Set();
  /** @type {(number | null)[]} */
  const freed = [];
  /** @type {string[]} */
  const problems = [];
  for (const { entity_id, target_id, action, outcome } of outcomes) {
    const key = `${entity_id}/${target_id}`;
    const name = names.get(key) ?? key;
    // Added in place: a copy per item made a clean of 10,000 items in a debug
    //  build, or 30,000 in a release build, outlast the 5 seconds `gpui-shell`
    //  gives a script task.
    //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/sandbox.rs#778
    if (outcome.outcome === "cleaned") {
      cleaned.add(name);
      freed.push(outcome.size_bytes);
    } else if (outcome.outcome === "failed") problems.push(`${name}: ${subject(action)}: ${outcome.message}`);
    else problems.push(`${name}: ${subject(action)}: ${outcome.refusal.text}`);
  }
  if (error) problems.push(error);

  return { cleaned: [...cleaned], freed, problems };
}

/**
 * A row's name: the program, then what of it, once when they are the same.
 * @param {string} entity
 * @param {string} target
 * @returns {string}
 */
function title(entity, target) {
  return entity === target ? entity : `${entity}: ${target}`;
}

/**
 * The known size of a target's items, for sorting.
 * @param {Target} target
 * @returns {number}
 */
function known(target) {
  return target.items.reduce((all, item) => all + (item.size_bytes ?? 0), 0);
}

/**
 * The path an action deletes, or the command it runs.
 * @param {Action} action
 * @returns {string}
 */
function subject(action) {
  return action.verb === "delete" ? action.path : action.argv.join(" ");
}

/**
 * "N <noun>", as in "2 selected".
 * @param {number} number
 * @param {string} noun
 * @returns {string}
 */
function count(number, noun) {
  return `${number} ${noun}`;
}

/**
 * What the items of these targets take up.
 * @param {Target[]} targets
 * @returns {string}
 */
function size(targets) {
  return total(targets.flatMap((target) => target.items).map((item) => item.size_bytes));
}

/**
 * The known sizes added up, "at least" when one is unknown, as `purga` prints them.
 * @param {(number | null)[]} sizes
 * @returns {string}
 */
function total(sizes) {
  const known = sizes.filter((value) => value != null);
  if (sizes.length > 0 && known.length === 0) return UNKNOWN;

  const sum = bytes(known.reduce((all, value) => all + value, 0));
  return known.length < sizes.length ? `at least ${sum}` : sum;
}

/**
 * A byte count in the largest unit that keeps it at 1 or more, as `purga` prints it,
 * joined by a no-break space so a narrow bar never puts the unit alone on a line.
 * @param {number} count
 * @returns {string}
 */
function bytes(count) {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let unit = 0;
  while (count >= 1024 && unit < units.length - 1) {
    count /= 1024;
    unit += 1;
  }
  if (unit === 0) return `${count}\u00a0${units[unit]}`;

  // `toFixed` rounds a tie up, and `purga`'s `{:.1}` rounds it to even, so 1.25
  //  shows "1.3" where `purga` prints "1.2". Only x.25 and x.75 are exact ties,
  //  and x.75 rounds up both ways. https://tc39.es/ecma262/#sec-number.prototype.tofixed
  //  https://github.com/rust-lang/rust/issues/70336
  const tenths = count % 1 === 0.25 ? `${Math.floor(count)}.2` : count.toFixed(1);

  return `${tenths}\u00a0${units[unit]}`;
}

/**
 * The name of a target, tagged when it has to download or build again after a clean.
 * @param {Target} target
 * @param {string} name
 * @returns {NativeElement}
 */
const named = (target, name) =>
  h_flex()
    .flex_wrap()
    .gap(8)
    .items_center()
    .child(text(name).min_w_0())
    .when(target.risk === "risky", (row) =>
      row.child(Tag.new().variant("secondary").size("small").flex_none().child("Has to download or build again")),
    );

/**
 * The box of a row: the base checkbox draws none. Its border is the muted
 * text colour, as the theme's border colour is too light to see on white.
 * @param {boolean} checked
 * @param {Context} cx
 * @returns {NativeElement}
 */
const tick = (checked, cx) => {
  const colors = cx.theme().colors;
  return h_flex()
    .flex_none()
    .size(18)
    .justify_center()
    .rounded(4)
    .border_1()
    .border_color(checked ? colors.primary : colors.muted_foreground)
    .bg(checked ? colors.primary : colors.background)
    .text_color(colors.primary_foreground)
    .text_size(12)
    .child(checked ? "✓" : "");
};

/**
 * A boxed message: a red border when something went wrong, a plain one
 * otherwise. The text keeps the body colour, as the theme's status colours
 * are too light to read on white.
 * @param {string} heading
 * @param {string} message
 * @param {boolean} wrong
 * @param {Context} cx
 * @returns {NativeElement}
 */
const notice = (heading, message, wrong, cx) =>
  v_flex()
    .gap(4)
    .px(16)
    .py(12)
    .rounded(8)
    .border_1()
    .border_color(wrong ? cx.theme().colors.destructive : cx.theme().colors.border)
    .child(div().text_size(14).font_weight(600).child(heading))
    .child(div().text_size(13).child(message));

/**
 * The line at the top that says where the user is.
 * @param {string} value
 * @returns {NativeElement}
 */
const headline = (value) => div().text_size(20).font_weight(600).child(value);

/**
 * A section's title.
 * @param {string} value
 * @param {Context} cx
 * @returns {NativeElement}
 */
const label = (value, cx) => div().px(12).pt(8).pb(2).text_size(12).font_weight(600).text_color(cx.theme().colors.muted_foreground).child(value);

/**
 * Body text.
 * @param {string} value
 * @returns {NativeElement}
 */
const text = (value) => div().text_size(14).child(value);

/**
 * Text that matters less: a description, a path, a line left alone.
 * @param {string} value
 * @param {Context} cx
 * @returns {NativeElement}
 */
const muted = (value, cx) => div().text_size(12).text_color(cx.theme().colors.muted_foreground).child(value);

/**
 * A name and what to know about it, on one line of a fold.
 * @param {string} name
 * @param {string} about
 * @param {Context} cx
 * @returns {NativeElement}
 */
const line = (name, about, cx) => v_flex().gap(2).child(div().text_size(13).child(name)).child(muted(about, cx));
