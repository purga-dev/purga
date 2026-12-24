// The window: scan, check what to clean, confirm, clean. It reaches the
//  machine only through the `purga` module, whose `scan` and `apply` take and
//  return the JSON of `purga scan --json` and `purga apply`.

import { View, div } from "gpui-kit";
import { v_flex, h_flex, Button, Checkbox } from "gpui-base";
import { TitleBar } from "gpui-component";
import { scan, apply } from "purga";
/** @import { Context } from "gpui-kit" */

const SELECTION_SCHEMA = 1;

export default class Purga extends View {
  init(_props, cx) {
    // Set here, not as class fields: `View` calls `init` from `super()`, and
    //  a field declaration would then overwrite it with `undefined`.
    //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/mod.rs#6882
    /** @type {"scanning" | "ready" | "confirming" | "cleaning" | "failed"} */
    this.phase = "scanning";
    this.error = "";

    this.targets = [];
    this.warnings = [];
    this.heldBack = [];
    this.results = [];

    this.checked = new Set();
    this.rescan(cx);
  }

  rescan(cx) {
    this.phase = "scanning";
    cx.notify();

    cx.spawn(async (cx) => {
      try {
        const { report, warnings } = await scan();
        this.targets = report.entities.flatMap((entity) =>
          entity.targets
            .filter((target) => target.items.length > 0)
            .map((target) => ({ ...target, key: `${entity.id}/${target.id}`, entity: entity.name })),
        );

        this.warnings = warnings;
        this.heldBack = heldBack(report.not_cleaned);
        this.checked = new Set([...this.checked].filter((key) => this.targets.some((target) => target.key === key)));
        this.phase = "ready";
      } catch (error) {
        this.error = String(error);
        this.phase = "failed";
      }
      cx.notify();
    });
  }

  toggle(key, checked, cx) {
    if (checked) this.checked.add(key);
    else this.checked.delete(key);
    cx.notify();
  }

  chosen() {
    // A row that lost its checkbox on a new scan stays out of the clean.
    return this.targets.filter((target) => this.checked.has(target.key) && !terminalReason(target));
  }

  // The question is drawn by this view, not a dialog: a clean started from a
  //  dialog belongs to the dialog's view, and `gpui-shell` never returns its
  //  result once that view is closed.
  //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/scheduler.rs#909
  confirm(phase, cx) {
    this.phase = phase;
    cx.notify();
  }

  clean(cx) {
    const selection = {
      schema: SELECTION_SCHEMA,
      items: this.chosen().flatMap((target) =>
        target.items.map((item) => ({ entity_id: item.entity_id, target_id: item.target_id, action: item.action })),
      ),
    };

    this.phase = "cleaning";
    cx.notify();

    cx.spawn(async (cx) => {
      try {
        // As text: `gpui-shell` refuses an array of over 10,000 items.
        //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/host_modules.rs#88
        const { outcomes, error } = await apply(JSON.stringify(selection));
        this.results = results(outcomes, error);
        this.checked.clear();
      } catch (error) {
        this.results = [{ problem: true, text: String(error) }];
      }
      this.rescan(cx);
    });
  }

  /** @param {Context} cx */
  render(cx) {
    return v_flex()
      .size_full()
      .bg(cx.theme().colors.background)
      .text_color(cx.theme().colors.foreground)
      .child(new TitleBar().child(div().text_size(13).child("purga")))
      .child(v_flex().flex_1().min_h_0().p(24).gap(16).child(this.body(cx)).child(this.footer(cx)));
  }

  body(cx) {
    if (this.phase === "scanning") return centered("Looking for what can be cleaned…", cx);
    if (this.phase === "cleaning") return centered("Cleaning…", cx);
    // What the last clean did stays on screen when the scan after it fails.
    if (this.phase === "failed") return scrolled("failed", [...this.outcomes(cx), problem(`The scan failed: ${this.error}`, cx)].map(note), cx);

    if (this.phase === "confirming") {
      const chosen = this.chosen();
      const question = `Delete ${chosen.length === 1 ? "this" : `these ${chosen.length}`} for good (${size(chosen)})?`;

      // Each path or command is listed, as `purga clean` prints each one
      //  before it asks: one row can cover a hundred folders.
      const lines = chosen.flatMap((target) => [
        note(text(`${target.entity}: ${target.label}, ${count(target.items.length)}`, cx)),
        ...target.items.map((item) => note(muted(subject(item.action), cx))),
      ]);

      return scrolled("confirm", [note(text(question, cx)), ...lines], cx);
    }

    const notes = [
      ...this.warnings.map((warning) => problem(warning, cx)),
      ...this.outcomes(cx),
      ...this.heldBack.map((line) => muted(line, cx)),
    ].map(note);

    if (this.targets.length === 0) {
      const nothing = this.heldBack.length === 0 ? "Nothing to clean right now." : "Nothing can be cleaned right now.";
      return scrolled("targets", [...notes, note(text(nothing, cx))], cx);
    }

    return scrolled("targets", [...notes, ...this.targets.map((target) => this.row(target, cx))], cx);
  }

  outcomes(cx) {
    return this.results.map((result) => (result.problem ? problem(result.text, cx) : muted(result.text, cx)));
  }

  row(target, cx) {
    const checked = this.checked.has(target.key);
    const details = [size([target]), target.risk === "safe" ? "" : target.risk].filter(Boolean).join(", ");
    const name = v_flex()
      .flex_1()
      .gap(2)
      .child(text(`${target.entity}: ${target.label}`, cx))
      .child(muted(target.description, cx));

    const terminalOnly = terminalReason(target);
    if (terminalOnly) {
      return h_flex().items_center().gap(12).px(12).py(8).child(div().w(14).flex_none()).child(name).child(muted(`${details}: ${terminalOnly}`, cx));
    }

    return Checkbox.new(`target-${target.key}`)
      .checked(checked)
      .flex()
      .items_center()
      .gap(12)
      .px(12)
      .py(8)
      .hover((style) => style.bg(cx.theme().colors.muted))
      .on_change((checked, cx) => this.toggle(target.key, checked, cx))
      .child(
        div()
          .w(14)
          .h(14)
          .flex_none()
          .border(1)
          .border_color(cx.theme().colors.foreground)
          .when(checked, (box) => box.bg(cx.theme().colors.foreground)),
      )
      .child(name)
      .child(muted(details, cx));
  }

  footer(cx) {
    if (this.phase === "confirming") {
      // "Delete for good" sits at the other end from "Clean", so the second
      //  click of a double click lands on "Keep them".
      return h_flex()
        .justify_between()
        .child(button("delete", "Delete for good", (_event, cx) => this.clean(cx), cx, true))
        .child(button("keep", "Keep them", (_event, cx) => this.confirm("ready", cx), cx));
    }

    const chosen = this.chosen();
    const busy = this.phase === "scanning" || this.phase === "cleaning";

    return h_flex()
      .justify_end()
      .gap(8)
      .child(button("scan", "Scan again", (_event, cx) => this.rescan(cx), cx, false, busy))
      .child(
        button(
          "clean",
          chosen.length === 0 ? "Clean" : `Clean (${size(chosen)})`,
          (_event, cx) => this.confirm("confirming", cx),
          cx,
          true,
          this.phase !== "ready" || chosen.length === 0,
        ),
      );
  }
}

// The window cleans what `purga clean` cleans. An `unsafe` or `protected`
//  target needs the selection file `purga apply` reads, and one that needs
//  `sudo` has no terminal here to ask for the password.
function terminalReason(target) {
  if (target.risk === "unsafe" || target.risk === "protected") return "clean it with purga apply in a terminal";
  if (target.elevate) return "needs sudo, so clean it with purga clean in a terminal";
  return "";
}

// What the scan held back, one line per target and reason, with the sentence
//  Rust puts in `text`: without it a cache whose program is open would vanish
//  with no reason.
function heldBack(notCleaned) {
  const lines = new Map();
  for (const held of notCleaned) {
    const line = { key: `${held.entity_id}/${held.target_id}`, whole: held.item == null, why: held.reason.text, items: 0 };
    const group = JSON.stringify([line.key, line.whole, line.why]);
    if (!lines.has(group)) lines.set(group, line);
    lines.get(group).items += 1;
  }

  return [...lines.values()].map(({ key, whole, why, items }) => `${key}: ${whole ? "" : `${count(items)} `}held back, ${why}`);
}

// One line per cleaned target with what it freed, then one per item that was
//  not cleaned, with its path or command, then the error that stopped the
//  clean, if one did.
function results(outcomes, error) {
  const freed = new Map();
  const problems = [];
  for (const { entity_id, target_id, action, outcome } of outcomes) {
    const key = `${entity_id}/${target_id}`;
    // Added in place: a copy per item made a clean of 10,000 items in a debug
    //  build, or 30,000 in a release build, outlast the 5 seconds `gpui-shell`
    //  gives a script task.
    //  https://docs.rs/crate/gpui-shell/1.1.0/source/src/engine/quickjs/sandbox.rs#778
    if (outcome.outcome === "cleaned") {
      if (!freed.has(key)) freed.set(key, []);
      freed.get(key).push(outcome.size_bytes);
    } else if (outcome.outcome === "failed") problems.push(`${key}: ${subject(action)}: ${outcome.message}`);
    else problems.push(`${key}: ${subject(action)}: not cleaned, ${outcome.refusal.text}`);
  }
  if (error) problems.push(error);

  return [
    ...[...freed].map(([key, sizes]) => ({ problem: false, text: `${key}: cleaned (${total(sizes)})` })),
    ...problems.map((text) => ({ problem: true, text })),
  ];
}

function subject(action) {
  return action.path ?? action.argv.join(" ");
}

function count(items) {
  return items === 1 ? "1 item" : `${items} items`;
}

// What the items of these targets take up.
function size(targets) {
  return total(targets.flatMap((target) => target.items).map((item) => item.size_bytes));
}

// The known sizes added up, "at least" when one is unknown, as `purga` prints them.
function total(sizes) {
  const known = sizes.filter((value) => value != null);
  if (sizes.length > 0 && known.length === 0) return "size unknown";

  const sum = bytes(known.reduce((all, value) => all + value, 0));
  return known.length < sizes.length ? `at least ${sum}` : sum;
}

function bytes(count) {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let unit = 0;
  while (count >= 1024 && unit < units.length - 1) {
    count /= 1024;
    unit += 1;
  }
  if (unit === 0) return `${count} ${units[unit]}`;

  // `toFixed` rounds a tie up, and `purga`'s `{:.1}` rounds it to even, so 1.25
  //  shows "1.3" where `purga` prints "1.2". Only x.25 and x.75 are exact ties,
  //  and x.75 rounds up both ways. https://tc39.es/ecma262/#sec-number.prototype.tofixed
  //  https://github.com/rust-lang/rust/issues/70336
  const tenths = count % 1 === 0.25 ? `${Math.floor(count)}.2` : count.toFixed(1);
  return `${tenths} ${units[unit]}`;
}

const text = (value, cx) => div().text_size(13).text_color(cx.theme().colors.foreground).child(value);

const muted = (value, cx) => div().text_size(12).text_color(cx.theme().colors.muted_foreground).child(value);

const problem = (value, cx) => div().text_size(12).text_color(cx.theme().colors.destructive).child(value);

const note = (line) => div().px(12).py(6).child(line);

const centered = (value, cx) => v_flex().flex_1().items_center().justify_center().gap(12).child(text(value, cx));

// The one scroll area: every line and row goes in it, so the buttons below
//  stay in the window however many there are.
const scrolled = (id, children, cx) =>
  v_flex().id(id).flex_1().min_h_0().overflow_y_scroll().border(1).border_color(cx.theme().colors.border).children(children);

function button(id, caption, onClick, cx, primary = false, disabled = false) {
  const colors = cx.theme().colors;
  return Button.new(id)
    .disabled(disabled)
    .flex()
    .items_center()
    .h(28)
    .px(12)
    .border(1)
    .border_color(primary ? colors.foreground : colors.border)
    .bg(primary ? colors.foreground : colors.background)
    .text_color(primary ? colors.background : colors.foreground)
    .text_size(12)
    .when(disabled, (el) => el.opacity(0.4))
    .when(!disabled, (el) => el.on_click(onClick))
    .child(caption);
}
