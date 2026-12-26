# Use

## Scan

See what `purga` can clean. This changes nothing:

```sh
purga scan
```

```text
cargo/registry-cache  safe  1.1 GiB  1 item  Downloaded crates
coredump/dumps  risky  334.4 MiB  29 items  Crash dumps
go/build-cache  safe  248.0 MiB  1 item  Build cache
```

<details>
<summary>The rest of the output</summary>

```text
npm/cache  safe  488.3 MiB  1 item  Package cache
pip/cache  safe  324.3 MiB  1 item  pip cache
projects/artifacts  risky  2.3 GiB  2 items  Dependency and build directories
trash/home-trash  unsafe  85.8 MiB  1 item  Home trash
held back  coredump/dumps  1 item, `--json` gives each reason
```

</details>

Each line shows a target, its risk (`safe`, `risky`, `unsafe` or `protected`), its size and what it is. A `held back` line counts what the scan found but won't offer, such as a cache whose program is running. `purga scan --json` prints the full report, whose `schema` field gives the version of its shape.

## Clean

See what cleaning would do, then clean:

```sh
purga clean npm
purga clean --yes npm
```

`purga clean` takes ids or tags of definitions. Without `--yes` it only prints the plan, and exits with code 2 when there is anything to clean. Items that need root run under `sudo`, which may ask for your password. It never cleans an `unsafe` or `protected` target. Clean those in the tree, see [Pick by hand](#pick-by-hand), or with `purga apply`.

[Clean on a schedule](schedule/README.md) sets up a weekly `purga clean --yes cache` on Linux, macOS and Windows.

## Pick by hand

Run `purga` with no command in a terminal. It scans and shows what it found as a tree: each target with its risk and size, and the items inside it. `space` checks a row, `enter` shows what the checked items will do, and `y` cleans them. Checking a `protected` target asks you to confirm it first. `?` lists every key, and everything the scan held back with its reason, such as a target whose owner is running, or an item too new to clean. The header counts the targets left out of the tree. By default `q` or `ctrl-c` quits. While a clean runs, the same keys stop it once the item running now ends, and every item after it stays untouched.

The mouse works too. The wheel moves the cursor, and a click on a row checks it. A double click, or a click on its arrow, opens or closes the row. To select text, most terminals ask you to hold `Shift` while you drag.

## Key bindings

The keys of the tree work with a Russian, Ukrainian or Belarusian layout on. A Cyrillic letter runs the action of the Latin key in its place. On the Belarusian layout, `і` runs the action of `s`, its place on the Ukrainian layout, not of `b`. The macOS Ukrainian layout swaps `и` and `і`, so there the key in the place of `s` runs the action of `b`, and the other way round.

To rebind them, write a `keys` section in `config.yaml` in the [config directory](files.md). An action the section names gets exactly the keys listed. Every other action keeps its defaults, minus any key the file took. `r` reads the file again, so an edit counts without restarting.

```yaml
keys:
  down: [n, down]
  check_safe: [x]
  quit: [q, shift-q, ctrl-c]
```

`purga` no longer reads `keys.yaml`. If you wrote one, move its lines under `keys:` in `config.yaml`.

A key is one character or a name: `space`, `enter`, `esc`, `tab`, `backspace`, `delete`, `insert`, `up`, `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`. `f1` to `f24` name the function keys. Put `alt-` in front of a key with a Latin name for it held with Alt, such as `alt-x` or `alt-up`, and `ctrl-` in front of a Latin letter held with Ctrl, such as `ctrl-c`. A terminal sends Ctrl+Shift+G as Ctrl+G, Ctrl+I as Tab and Ctrl+M as Enter, so `ctrl-shift-g`, `ctrl-i` and `ctrl-m` are refused. It also sends `enter`, `tab`, `backspace` and `esc` held with Ctrl, and `esc` held with Alt, as the key alone, so those are refused too. A capital Latin letter is written `shift-g`, since `G` alone is refused. Put a punctuation key in quotes, such as `['#']`, since YAML reads some of them as syntax. These are the actions, each with its default keys:

- `down` (`down`, `j`)
- `up` (`up`, `k`)
- `first` (`home`, `g`)
- `last` (`end`, `shift-g`)
- `page_up` (`pageup`)
- `page_down` (`pagedown`)
- `open` (`right`, `l`)
- `close` (`left`, `h`)
- `collapse_all` (`z`)
- `expand_all` (`shift-z`)
- `check` (`space`)
- `check_safe` (`a`)
- `check_all` (`shift-a`)
- `uncheck_all` (`u`)
- `sort` (`s`)
- `reverse` (`shift-s`)
- `clean` (`enter`, `d`)
- `rescan` (`r`)
- `help` (`?`)
- `quit` (`q`, `esc`, `ctrl-c`), which also stops a running clean

Some files aren't used: one with an unknown action or key, an empty list, one key for two actions, or an action left with no key. Then the header says so, and `?` shows why.

## Apply

`purga apply <selection.json>` cleans the items of a selection file. Besides the tree, a selection file is the only way to clean an `unsafe` item and to confirm a `protected` one.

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

Check definition files, the YAML files described under [Definitions](definitions.md):

```sh
purga lint
purga lint my-tool.yaml
```
