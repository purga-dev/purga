# Desktop app

`purga-app` is a window for the same scan and clean as `purga scan` and `purga clean`. It is not in the release archives yet.

## Install

1. On Linux, install the window system and font libraries first. On Debian or Ubuntu:

    <!-- Canonical: the `install-app` recipe in the justfile, which CI runs. -->

    ```sh
    sudo apt-get update
    sudo apt-get install --no-install-recommends pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev
    ```

    In a checkout of this repository, `just install-app` runs the same two commands.

2. Install the app. Use the [release](https://github.com/purga-dev/purga/releases) number after `@`, without the leading `v`:

    ```sh
    cargo install purga-app@VERSION --locked
    ```

    Or build and run it from a checkout:

    ```sh
    cargo run --release -p purga-app
    ```

## Use

1. It scans when it opens.
2. Click the rows you want gone, anywhere on the row, and press "Clean selected". A row marked "Has to download or build again" comes back only that way, so read its line before you check it.
3. The window says how much they take up, lists the first folders and commands of each row with the rest under "and ... more", and asks "Delete ... for good?", since a deleted file does not come back. "Delete for good", at the left of the bottom bar, cleans them; "Keep them", where "Clean selected" was, goes back to the list.
4. It then says how much it freed, and what it could not clean and why.

Rows that need `sudo`, and `unsafe` or `protected` rows, are folded under "2 need the command line, 18.0 GiB", with their count and size: each line says to clean it with `purga clean` or `purga apply`, as those need a password prompt or a selection file. What the scan left alone for now, such as a folder a running program holds, is folded the same way with its reason.

## Change the interface

The whole interface is one JavaScript file, and you can replace it with your own. The app loads `app/main.js` from the [config directory](files.md) when it is there. Otherwise it writes its built-in `main.js` to `bundled-app/` in the state directory and loads that, so copying the built-in one is a good start.

`purga-app` also runs `gpui-shell`'s own commands when given arguments:

- `purga-app dev -d <folder>` reloads the window each time you save the script.
- `purga-app check -d <folder>` loads the script once in a hidden window, which some desktops still show for a moment, so it finds a syntax error or a wrong import. It does not check types: an editor does that, with the files below.

!!! warning
    Both commands run the folder's `main.js` with the same `scan` and `apply`, so it can clean without asking. They also give it whatever a `gpui-shell.json` in that folder asks for, such as access to files or running programs ([`grant_local_access`](https://docs.rs/crate/gpui-shell/1.1.0/source/src/host.rs#1089)). Read both files before you run someone else's interface with them.

Loading or checking a folder writes `gpui-kit.d.ts` into it, and a `jsconfig.json` when the folder has none, so an editor can complete and type-check the script. The `purga` module there declares the shape of what `scan` and `apply` return. `just app` writes them beside the built-in `main.js` the same way without opening a window, then checks it with `tsc` and lints it with Biome. The app runs JavaScript only: write the interface in TypeScript if you like, but compile it to `main.js` first.

## How it is built

The window is drawn by [GPUI](https://gpui.rs) through [`gpui-shell`](https://crates.io/crates/gpui-shell/1.1.0), which runs a JavaScript file as the whole interface. The work stays in Rust: in the app's own window, the script reaches the machine only through the `purga` module. Both of its functions run off the window's thread, so a long scan never freezes it.

??? info "The two functions of the `purga` module"

    - `scan()` returns `{ report, warnings }`: `report` is what `purga scan --json` prints, with each held-back reason as a sentence in its `text`; `warnings` names each definition file that could not be loaded. A path that is not UTF-8 fails the scan, as it fails `purga scan --json`.
    - `apply(selection)` takes the text of a selection file, as `JSON.stringify` writes it in the format `purga apply` reads, cleans it, and returns `{ outcomes, error }`: `outcomes` says what happened to each item, a refusal with its sentence in `text`, and `error` is set when the clean stopped or its log could not be written. A selection that needs `sudo`, or that has an `unsafe` or `protected` target, is refused.

## Plans

These are planned and not built yet:

- Plugins: one folder per plugin under `app/plugins/` in the config directory, loaded through `gpui-shell`'s plugin manager. Each one is a JavaScript module, compiled from TypeScript if you like, that adds a panel and uses the same `purga` module, and the app lists what each plugin may reach.
- More functions in the `purga` module when a plugin needs them, such as reading the definitions, each one a thin call into `purga-core`.
