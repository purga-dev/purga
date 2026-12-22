# `purga`

<!-- --8<-- [start:intro] -->
`purga` frees disk space on Linux, macOS and Windows. It finds caches and build leftovers of the tools you use, shows how much space each one takes, and cleans only what you name. Every path and command goes through a safety check first.
<!-- --8<-- [end:intro] -->

> [!WARNING]
> `purga` is a beta. Commands, output and file formats may change in any release.

<!-- --8<-- [start:start] -->
## Install

```sh
cargo install purga --locked
```

## Use

See what `purga` can clean, which changes nothing, then clean one tool's cache:

```sh
purga scan
purga clean npm
purga clean --yes npm
```

Run `purga` with no command to see what it found as a tree and pick what to clean by hand.

Without `--yes`, `purga clean` only prints the plan. With it, the files are deleted for good: there's no undo.
<!-- --8<-- [end:start] -->

The docs at https://purga-dev.github.io/purga/ explain each command and how to clean on a schedule. They also cover the desktop app, the definition files, the safety rules, where `purga` keeps its files and how to build it.

## License

Copyright (c) 2026-present Danipulok.

<!-- --8<-- [start:license] -->
`purga` is licensed under the [GNU Affero General Public License, version 3 or later](https://github.com/purga-dev/purga/blob/main/LICENSE). You can use, change and share it. If you give a copy to others, changed or not, or let others use a changed copy over a network, you must share its source under the same license.
<!-- --8<-- [end:license] -->
