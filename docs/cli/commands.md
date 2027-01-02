# Commands

Commands you type in a terminal. Each one prints its result and exits, so a script or a scheduler can run it too. To pick what to clean by hand, use the [TUI](../tui/index.md) or the [GUI](../desktop-app.md).

## Scan

See what `purga` can clean. This changes nothing:

```sh
purga scan
```

```text
cargo/registry-cache  safe  1.1 GiB  1 item  Downloaded crates
coredump/dumps  risky  334.4 MiB  29 items  Crash dumps
go/build-cache  safe  248.0 MiB  1 item  Build cache
npm/cache  safe  488.3 MiB  1 item  Package cache
pip/cache  safe  324.3 MiB  1 item  pip cache
projects/artifacts  risky  2.3 GiB  2 items  Dependency and build directories
trash/home-trash  unsafe  85.8 MiB  1 item  Home trash
held back  coredump/dumps  1 item, `--json` gives each reason
```

Each line shows a target, its risk, its size and what it is:

| Risk | Meaning |
| --- | --- |
| `safe` | such as a package cache, which its tool fetches again on the next run |
| `risky` | such as downloaded models, test browsers and crash dumps |
| `unsafe` | `purga clean` never takes it: use the [tree](../tui/index.md) or [`purga apply`](#apply) |
| `protected` | the same, and you confirm it first |

A `held back` line counts what the scan found but won't offer, such as a cache whose program is running.

`purga scan --json` prints the full report. Its `schema` field gives the version of its shape.

A later release can add new `reason` values without a new `schema`, so a reader should treat one it doesn't know as held back. The `schema` changes only when a field is removed or changes meaning.

## Clean

See what cleaning would do, then clean:

```sh
purga clean npm
purga clean --yes npm
```

- `purga clean` takes ids or tags of definitions.
- Without `--yes` it only prints the plan, and exits with code 2 when there is anything to clean.
- A target that has something to clean is skipped when its cleaning program isn't found. `purga` looks for it on `PATH`, and on Windows also beside `purga.exe`. A target that runs under `sudo`, or any target when `PATH` isn't set, isn't checked this way: a missing program there fails when it starts. When a skipped target is `safe` or `risky`, `--yes` cleans the rest, then exits with code 1, and without `--yes` it exits with code 1 when nothing is left to clean.
- Items that need root run under `sudo`, which may ask for your password.
- It never cleans an `unsafe` or `protected` target. Clean those in the [tree](../tui/index.md) or with [`purga apply`](#apply).

!!! danger
    With `--yes` the files are deleted for good. There's no undo.

To clean every week without asking, see [Clean on a schedule](schedule.md).

## Apply

`purga apply <selection.json>` cleans the items of a selection file. Besides the [tree](../tui/index.md), a selection file is the only way to clean an `unsafe` item and to confirm a `protected` one.

Each item copies `entity_id`, `target_id` and `action` of one item from `purga scan --json`. A `protected` item also needs its `entity_id/target_id` in `protected_overrides`. Emptying the trash:

```json
{
  "schema": 1,
  "items": [
    {
      "entity_id": "trash",
      "target_id": "home-trash",
      "action": { "verb": "delete", "path": "/home/me/.local/share/Trash" }
    }
  ]
}
```

## Lint

Check definition files, the YAML files described under [Definitions](../definitions.md):

```sh
purga lint
purga lint my-tool.yaml
```

Without a filename, `purga lint` checks the installed definitions. It prints each problem with its filename and exits with code 1 if any file fails.

`scan`, `clean`, `apply` and the terminal tree also stop with code 1 if an installed definition fails to load. They report the problems on standard error before scanning or cleaning anything. Fix the files and run `purga lint` again.
