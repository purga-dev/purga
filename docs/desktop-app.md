# Desktop app

`purga-app` is a window for the same scan and clean as `purga scan` and `purga clean`. It is not in the release archives yet: install it with `cargo install purga-app@0.0.1-beta.1 --locked` (on Linux, first the libraries of the `install-app` recipe in the repository's `justfile`), or build and run it from a checkout of this repository:

```sh
cargo run --release -p purga-app
```

It scans when it opens. Check the rows you want gone and press "Clean". The window then lists every folder and command they cover and asks again, since a deleted file does not come back. A row that needs `sudo`, or an `unsafe` or `protected` row, has no checkbox: the row says to clean it with `purga clean` or `purga apply` in a terminal, as those need a password prompt or a selection file.

## How it is built

The window is drawn by [GPUI](https://gpui.rs) through [`gpui-shell`](https://crates.io/crates/gpui-shell/1.1.0), which runs a JavaScript file as the whole interface. The work stays in Rust: in the app's own window, the script reaches the machine only through the `purga` module, which has two functions:

- `scan()` returns `{ report, warnings }`: `report` is what `purga scan --json` prints, with each held-back reason as a sentence in its `text`; `warnings` names each definition file that could not be loaded. A path that is not UTF-8 fails the scan, as it fails `purga scan --json`.
- `apply(selection)` takes the text of a selection file, as `JSON.stringify` writes it in the format `purga apply` reads, cleans it, and returns `{ outcomes, error }`: `outcomes` says what happened to each item, a refusal with its sentence in `text`, and `error` is set when the clean stopped or its log could not be written. A selection that needs `sudo`, or that has an `unsafe` or `protected` target, is refused.

Both run off the window's thread, so a long scan never freezes it.

## Changing the interface

The app loads `app/main.js` from the config directory (see [Where `purga` keeps its files](../README.md#where-purga-keeps-its-files)) when it is there. Otherwise it writes its built-in `main.js` to `bundled-app/` in the state directory and loads that, so copying the built-in one is a good start.

`purga-app` also runs `gpui-shell`'s own commands when given arguments:

- `purga-app dev -d <folder>` reloads the window each time you save the script.
- `purga-app check -d <folder>` loads the script once in a hidden window, which some desktops still show for a moment, so it finds a syntax error or a wrong import. It does not check types: an editor does that, with the files below.

Both commands run the folder's `main.js` with the same `scan` and `apply`, so it can clean without asking. They also give it whatever a `gpui-shell.json` in that folder asks for, such as access to files or running programs ([`grant_local_access`](https://docs.rs/crate/gpui-shell/1.1.0/source/src/host.rs#1089)). Read both files before you run someone else's interface with them.

Loading or checking a folder writes `gpui-kit.d.ts` into it, and a `jsconfig.json` when the folder has none, so an editor can complete and type-check the script. The `purga` module there declares the shape of what `scan` and `apply` return. `just app` writes them beside the built-in `main.js` the same way without opening a window, then checks it with `tsc` and lints it with Biome. The app runs JavaScript only: write the interface in TypeScript if you like, but compile it to `main.js` first.

## Plans

These are planned and not built yet:

- Plugins: one folder per plugin under `app/plugins/` in the config directory, loaded through `gpui-shell`'s plugin manager. Each one is a JavaScript module, compiled from TypeScript if you like, that adds a panel and uses the same `purga` module, and the app lists what each plugin may reach.
- More functions in the `purga` module when a plugin needs them, such as reading the definitions, each one a thin call into `purga-core`.
