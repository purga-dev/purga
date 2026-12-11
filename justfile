set shell := ["bash", "-uc"]

# On Windows `bash` resolves to the WSL launcher in `System32`, which fails on a
#  runner with no distribution installed; `sh` is Git for Windows. The system
#  directory is searched before `PATH`:
#  https://doc.rust-lang.org/std/process/struct.Command.html#method.new
set windows-shell := ["sh", "-uc"]

[doc("Show the recipes")]
default:
    @just --list

[group("check")]
[doc("Check formatting, lints and doc links, writing nothing")]
lint: clippy rustdoc
    cargo fmt --all --check

[group("check")]
[doc("Run clippy over every target, denying warnings")]
clippy:
    cargo clippy --workspace --all-targets --locked -- --deny warnings

[group("check")]
[doc("Build the docs of every item, private ones included, failing on a broken doc link")]
rustdoc:
    cargo doc --workspace --no-deps --document-private-items --locked

[group("check")]
[doc("Apply clippy fixes, then reformat")]
format:
    cargo clippy --workspace --all-targets --fix --allow-dirty --allow-staged
    cargo fmt --all

[group("check")]
[doc("Run every check")]
ci: lint test test-msrv

[group("test")]
[doc("Run the test suite")]
[positional-arguments]
test *args:
    cargo test --workspace --locked "$@"

[group("test")]
[doc("Run the test suite on the minimum supported Rust version from `Cargo.toml`")]
test-msrv:
    #!/usr/bin/env bash
    set -euo pipefail
    msrv=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)
    rustup toolchain install "$msrv" --profile minimal
    cargo "+$msrv" test --workspace --locked
