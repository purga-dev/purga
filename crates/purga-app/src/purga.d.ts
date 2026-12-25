/** What `scan` finds, as `purga scan --json` prints it. */
export interface Report {
  schema: number;
  entities: Entity[];
  /** Targets and items held back, each with its reason. */
  not_cleaned: HeldBack[];
}

export interface Entity {
  id: string;
  name: string;
  kind: "application" | "service" | "toolchain" | "system";
  tags: string[];
  origin: { layer: "built_in" | "user"; file: string };
  targets: Target[];
}

export interface Target {
  id: string;
  label: string;
  description: string;
  risk: Risk;
  /** Cleaning it needs `sudo`. */
  elevate: boolean;
  items: Item[];
}

export type Risk = "safe" | "risky" | "unsafe" | "protected";

export interface Item {
  entity_id: string;
  target_id: string;
  label: string;
  description: string;
  risk: Risk;
  /** `null` when its size cannot be read. */
  size_bytes: number | null;
  action: Action;
}

export type Action = { verb: "delete"; path: string } | { verb: "run_tool"; argv: string[] };

export interface HeldBack {
  entity_id: string;
  target_id: string;
  /** The item, when the reason is about one item and not the whole target. */
  item: string | null;
  reason: Reason;
}

/** Why something was held back or refused: its name, and the sentence `purga` prints for it. Some reasons add fields of their own; only these two are on every one. */
export interface Reason {
  reason: string;
  text: string;
}

/** What happened to one item of the selection. */
export interface ItemOutcome {
  entity_id: string;
  target_id: string;
  action: Action;
  outcome:
    | { outcome: "cleaned"; size_bytes: number | null }
    | { outcome: "refused"; refusal: Reason }
    | { outcome: "failed"; message: string };
}

/** The report of `purga scan --json`, and each definition file that could not be loaded. */
export function scan(): Promise<{ report: Report; warnings: string[] }>;
/** Cleans `selection`, the text of a `purga apply` selection file: what happened to each item, and an `error` when the operations log could not be written. That stops the clean, so the items after the last outcome were not cleaned. Rejects, cleaning nothing, when `selection` cannot be read or planned, needs `sudo`, or holds an `unsafe` or `protected` target. */
export function apply(selection: string): Promise<{ outcomes: ItemOutcome[]; error: string | null }>;
