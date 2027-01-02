# `purga`

[![CI](https://github.com/purga-dev/purga/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/purga-dev/purga/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/purga)](https://crates.io/crates/purga)
[![Docs](https://img.shields.io/badge/docs-purga--dev.github.io-blue)](https://purga-dev.github.io/purga/)
[![License: AGPL-3.0-or-later](https://img.shields.io/crates/l/purga)](https://github.com/purga-dev/purga/blob/main/LICENSE)

<!-- --8<-- [start:intro] -->
`purga` frees disk space on Linux, macOS and Windows. It finds caches and leftovers of the apps, games and developer tools you use. It shows how much space each one takes and cleans only what you name. Every path and command goes through a safety check first.
<!-- --8<-- [end:intro] -->

> [!WARNING]
> `purga` is a beta. Commands, output and file formats may change in any release.

<!-- --8<-- [start:start] -->
## Install

Download the archive for your system from [the releases](https://github.com/purga-dev/purga/releases), unpack it and run `purga` from it. Or build it with Rust:

```sh
cargo install purga@0.0.1-beta.2 --locked
```

`cargo install` skips a beta unless you name its version.

The desktop app installs the same way, with `cargo install purga-app@0.0.1-beta.2 --locked`. On Linux it needs the window system and font libraries first: [the desktop app page](https://purga-dev.github.io/purga/desktop-app/) says how to install them.

## Use

See what `purga` can clean, which changes nothing, then clean one tool's cache:

```sh
purga scan
purga clean npm
purga clean --yes npm
```

Run `purga` with no command to see what it found as a tree and pick what to clean by hand.

`purga config` prints the built-in keys and keyboard layouts. Copy just the settings you want to change into your own [`config.yaml`](https://purga-dev.github.io/purga/tui/keys/).

Without `--yes`, `purga clean` only prints the plan. With it, the files are deleted for good: there's no undo.
<!-- --8<-- [end:start] -->

The docs at https://purga-dev.github.io/purga/ explain each command and how to clean on a schedule. They also cover the desktop app, the definition files, the safety rules, where `purga` keeps its files and how to build it. Their source is in [`docs/`](https://github.com/purga-dev/purga/tree/main/docs).

## Principles

`purga` is lightweight and declarative. What it cleans for each app or tool (what it deletes or which of the tool's own clean commands it runs, and how risky that is) lives in YAML definition files, not in the program's code. The rules for contributors are in [`AGENTS.md`](https://github.com/purga-dev/purga/blob/main/AGENTS.md).

## License

Copyright (c) 2026-present Danipulok.

<!-- --8<-- [start:license] -->
`purga` is licensed under the [GNU Affero General Public License, version 3 or later](https://github.com/purga-dev/purga/blob/main/LICENSE). You can use, change and share it. If you give a copy to others, changed or not, or let others use a changed copy over a network, you must share its source under the same license.
<!-- --8<-- [end:license] -->
