# Contributing

## Setup

The release preparation tests use `python3` (3.11 or newer) and its standard library.

Install [`rustup`](https://rustup.rs/), [`just`](https://just.systems/), [`uv`](https://docs.astral.sh/uv/), [Docker](https://docs.docker.com/get-started/get-docker/) and [Node.js](https://nodejs.org/), then run `just install-deny` for [`cargo-deny`](https://embarkstudios.github.io/cargo-deny/). The toolchain version comes from `rust-toolchain.toml`, `uv` builds the docs site, Docker runs the workflow and link checkers, and Node.js runs `tsc` and Biome over the desktop app's script. On Debian or Ubuntu, `just install-app` installs the window system and font libraries the desktop app builds against.

On Windows, run `just` from Git Bash, which comes with [Git for Windows](https://gitforwindows.org/): the recipes run in its `sh`, which `just` doesn't bring ([its manual](https://github.com/casey/just/blob/a5aa5f16458db05fdf64cfb9bca6d0bc0d0af3f8/README.md?plain=1#L96-L100)). Run `just clippy`, `just test` and `just app` there, the three checks CI runs on Windows. CI runs the rest on Linux.

```sh
just ci
```

This runs every check CI runs on your system, and `just --list` names each recipe. `just format` applies the fixes that can be applied automatically.

## Changes to the safety validator

`crates/purga-core/src/validator.rs` checks every path and command before `purga` acts on it, against the rules in `crates/purga-core/safety.yaml`, and allows only the commands the built-in definitions in `crates/purga-core/definitions/` run. A change to the validator or to `safety.yaml` comes with tests in `crates/purga-core/tests/validator.rs` that fail without it. A new tool or subcommand shape gets at least one test it must allow and one look-alike it must refuse.

## Commits

Each commit is one change that builds and passes `just ci` on its own. Messages follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) with a scope, on one line: `fix(validator): refuse a flag with an empty value`. The release notes are generated from them.

## Pull requests

Open the pull request against `main`. Its template says what to describe.

## License

By contributing, you agree that your contribution is licensed under the GNU Affero General Public License, version 3 or later, as the README says.
