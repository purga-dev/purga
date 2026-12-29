# `purga`

`purga` frees disk space on Linux, macOS and Windows. It finds caches and leftovers of the apps, games and developer tools you use. It shows how much space each one takes and cleans only what you name. Every path and command goes through a safety check first.

> [!WARNING]
> `purga` is a beta. Commands, output and file formats may change in any release.

## Install

Download the archive for your system from [the releases](https://github.com/purga-dev/purga/releases), unpack it and run `purga` from it. Or build it with Rust:

```sh
cargo install purga@0.0.1-beta.1 --locked
```

`cargo install` skips a beta unless you name its version.

## Use

### Scan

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

### Clean

See what cleaning would do, then clean:

```sh
purga clean npm
purga clean --yes npm
```

`purga clean` takes ids or tags of definitions. Without `--yes` it only prints the plan, and exits with code 2 when there is anything to clean. Items that need root run under `sudo`, which may ask for your password. It never cleans an `unsafe` or `protected` target: clean those in the tree, see [Pick by hand](#pick-by-hand), or with `purga apply`.

### Pick by hand

Run `purga` with no command in a terminal. It scans and shows what it found as a tree: each target with its risk and size, and the items inside it. `space` checks a row, `enter` shows what the checked items will do, and `y` cleans them. Checking a `protected` target asks you to confirm it first, and so does checking a whole entity that holds an `unsafe` target not checked yet. `?` lists every key, and everything the scan held back with its reason, such as a target whose owner is running, or an item too new to clean. The header counts the targets left out of the tree. By default `q` or `ctrl-c` quits. While a clean runs, the same keys stop it once the item running now ends, and every item after it stays untouched.

The mouse works too. The wheel moves the cursor, and a click on a row checks it. A double click, or a click on its arrow, opens or closes the row. To select text, most terminals ask you to hold `Shift` while you drag.

### Key bindings

The keys of the tree work with any of these layouts on: Russian, Ukrainian, Belarusian, Greek, Hebrew, Georgian, Armenian, Arabic, Thai, Hindi, Bangla, Gujarati, Tamil, Telugu, Kannada, Malayalam, Odia, Punjabi (Gurmukhi), Sinhala, Khmer, Lao, Burmese, Amharic, Tibetan, Dhivehi, Japanese kana and Cherokee. A letter of one of these layouts runs the action of the Latin key in its place, and answers a question as that key would. A key that types ASCII punctuation on a layout runs nothing there, such as `q` on Greek and Hebrew, where `Esc` still quits, and `Z` on Arabic and Thai. A key that types no letter runs nothing either: `y` on Tamil, so answer yes there from a Latin layout, `z` and `Z` on Odia, `a`, `A` and `u` on Amharic, and `G` on Bangla, whose `।` other layouts type on `>`. On Japanese kana, `G`, `A` and `S` type the same letter as `g`, `a` and `s`, and so does `A` on Lao, so there they run the action of the lowercase key. On the Belarusian layout, `і` runs the action of `s`, its place on the Ukrainian layout, not of `b`. The macOS Ukrainian layout swaps `и` and `і`, so there the key in the place of `s` runs the action of `b`, and the other way round.

Bulgarian, Macedonian, Serbian and Mongolian put Cyrillic letters in other places, so until you add your layout their letters run the Russian key. On them `н`, which sits on `y` in Russian, answers yes to a question. Persian, Urdu and Uyghur put Arabic letters in other places, and Nepali puts Devanagari letters elsewhere than Hindi. Other variants of a built-in layout, such as Bangla Probhat or a phonetic one, do the same. Until you add your layout, their letters run the key of the built-in one. Add your layout as a `layouts` section in `config.yaml`, each letter beside the Latin key in its place, lower and upper case. Your layouts come before the built-in ones. This one moves three letters of the Bulgarian layout, `щ` on `y` among them, so it answers yes:

```yaml
layouts:
  - letters: "нНкКщЩ"
    keys: "kKuUyY"
```

To rebind them, write a `keys` section in `config.yaml` in the [config directory](#where-purga-keeps-its-files). An action the section names gets exactly the keys listed. Every other action keeps its defaults, minus any key the file took. `r` reads the file again, so an edit counts without restarting. If the file can't be used then, the keys stay as they were, and the help key says why.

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

Some files aren't used: one with an unknown action or key, an empty list, one key for two actions, or an action left with no key. Then the header says so, and the help key shows why.

### Apply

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

### Lint

Check definition files, the YAML files described under [Definitions](#definitions):

```sh
purga lint
purga lint my-tool.yaml
```

### Clean on a schedule

[`docs/schedule`](docs/schedule/README.md) holds a weekly schedule for Linux, macOS and Windows that runs `purga clean --yes cache`, and says how to pick what it cleans.

## Desktop app

`purga-app` opens a window that scans, lets you check what to clean, asks before it deletes, and cleans. It is not in the release archives yet: install it with `cargo install purga-app@0.0.1-beta.1 --locked`, or build it from a checkout with `cargo run --release -p purga-app`. On Linux it builds against the window system and font libraries: on Debian or Ubuntu, install them first with the `apt-get` line of the `install-app` recipe in the repository's `justfile`, or `just install-app` in a checkout. Its interface is a JavaScript file you can replace; [`docs/desktop-app.md`](docs/desktop-app.md) says how.

## Definitions

What `purga` can clean lives in YAML files, one per app or tool. The built-in ones cover the NVIDIA shader caches, the Epic Games Launcher, the Adobe media cache, package caches such as `npm`, `pip`, `uv`, `cargo` and `go`, Docker, Flatpak, Nix, the systemd journal, core dumps, project build directories and more. Add your own to `definitions/` in the config directory below, no rebuild needed, and check them with `purga lint`.

## Safety

- A validator checks every path and command right before `purga` acts on it, whatever a definition says.
- Paths outside your home are refused. So are folders with keys and passwords inside your home, such as `~/.ssh`, `~/.gnupg`, `~/.config` (or `$XDG_CONFIG_HOME`), `~/.netrc`, the GNOME keyring, the macOS keychain, the Windows credential store and Firefox profiles.
- The one exception is core dumps: `sudo rm` removes them one file at a time, only from `/var/lib/systemd/coredump`.
- Commands are limited to the ones the built-in definitions run, so a definition of your own can't add a new one. Nor can it run one under `sudo` that no built-in definition does, or give one a lower risk than the built-in definition gives it.
- Cleaning deletes for good: there's no undo. Every action is written to an operations log.

## Where `purga` keeps its files

The config directory holds your definitions, `config.yaml`, and your own desktop app interface in `app/`. The state directory holds the operations log, and the built-in desktop app interface in `bundled-app/`.

| Directory | Linux | macOS | Windows |
| --------- | ----- | ----- | ------- |
| config | `~/.config/purga` | `~/.config/purga` | `%APPDATA%\purga` |
| state | `~/.local/state/purga` | `~/Library/Application Support/purga` | `%LOCALAPPDATA%\purga` |

`$XDG_CONFIG_HOME` and `$XDG_STATE_HOME` move them on every system. `$PURGA_CONFIG_DIR` and `$PURGA_STATE_DIR` name the directories themselves and win over the XDG variables.

## Build

```sh
cargo build --release
just ci
```

Run the tree from a checkout with `cargo run --release -p purga`, since a debug build lags when it redraws the screen.

[`CONTRIBUTING.md`](https://github.com/purga-dev/purga/blob/main/CONTRIBUTING.md) says what `just ci` needs. The workspace has three crates: `purga-core`, the library, `purga`, the command line, and `purga-app`, the [desktop app](docs/desktop-app.md).

## License

Copyright (c) 2026-present Danipulok.

`purga` is licensed under the [GNU Affero General Public License, version 3 or later](LICENSE). You can use, change and share it. If you give a copy to others, changed or not, or let others use a changed copy over a network, you must share its source under the same license.
