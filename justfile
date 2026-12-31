set shell := ["bash", "-uc"]

# On Windows `bash` resolves to the WSL launcher in `System32`, which fails on a
#  runner with no distribution installed; `sh` is Git for Windows. The system
#  directory is searched before `PATH`:
#  https://doc.rust-lang.org/std/process/struct.Command.html#method.new
set windows-shell := ["sh", "-uc"]

# `uv` refuses an empty boolean, so both are `true` on CI and `false` locally.
export UV_NO_SYNC := if env("CI", "") != "" { "true" } else { "false" }
export UV_LOCKED := if env("CI", "") != "" { "true" } else { "false" }

version := `sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml`

# `cargo-codspeed` asks for the same major version as the
#  `codspeed-divan-compat` the benchmarks build with, so it reads that version.
#  https://github.com/CodSpeedHQ/codspeed-rust/blob/cdefd420691d7caabd42bf9342960228e431d569/crates/cargo-codspeed/src/run.rs#L176-L182
codspeed-version := `sed -n 's/^divan = .*version = "\(.*\)".*/\1/p' crates/purga-core/Cargo.toml`

[doc("Show the recipes")]
default:
    @just --list

[group("setup")]
[doc("Install `cargo-codspeed`, which builds and runs the benchmarks for CodSpeed")]
install-bench:
    cargo install cargo-codspeed --version {{ codspeed-version }} --locked

# `gpui` links the window system and font libraries on Linux. `docs/desktop-app.md`
#  lists the same packages for users without a checkout.
[group("setup")]
[doc("Install the libraries the desktop app builds against on Debian or Ubuntu, with `sudo`")]
install-app:
    sudo apt-get update
    sudo apt-get install --yes --no-install-recommends pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev

[group("setup")]
[doc("Install `cargo-deny`, which `just deny` runs")]
install-deny:
    cargo install cargo-deny --version 0.22.3 --locked

[group("setup")]
[doc("Install the tools that build the docs site")]
install-docs:
    uv sync --locked --only-group docs

[group("check")]
[doc("Check formatting, lints and doc links, writing nothing")]
lint: clippy rustdoc
    cargo fmt --all --check

[group("check")]
[doc("Run clippy over every target, denying warnings")]
clippy:
    cargo clippy --workspace --exclude purga-app --all-targets --locked -- --deny warnings

[group("check")]
[doc("Build the docs of every item, private ones included, failing on a broken doc link")]
rustdoc:
    cargo doc --workspace --exclude purga-app --no-deps --document-private-items --locked

[group("check")]
[doc("Lint the workflows with `actionlint` and audit them with `zizmor`, from their images")]
lint-workflows:
    docker run --rm --volume "$PWD:/repo:ro" --workdir /repo rhysd/actionlint:1.7.12@sha256:b1934ee5f1c509618f2508e6eb47ee0d3520686341fec936f3b79331f9315667
    docker run --rm --volume "$PWD:/repo:ro" --workdir /repo ghcr.io/zizmorcore/zizmor:1.34.0@sha256:7f345fd799c6c70a228d2e32e36cd5cf679fd622bc4431bc9cd8a8c02cda27c3 --offline .github

[group("check")]
[doc("Check dependency advisories, licenses, bans and sources")]
deny:
    cargo deny --locked check

[group("check")]
[doc("Check every link in the Markdown files with `lychee`, from its image")]
links:
    docker run --rm --env GITHUB_TOKEN --volume "$PWD:/input:ro" --workdir /input lycheeverse/lychee:0.25.0@sha256:8ee9f98d9812310c5b20b14b8f805df0360acce988ea3cb50fcb3a6a8505643f --no-progress .

[group("check")]
[doc("Apply clippy fixes, then reformat")]
format:
    cargo clippy --workspace --exclude purga-app --all-targets --fix --allow-dirty --allow-staged
    cargo fmt --all

[group("check")]
[doc("Run every check")]
ci: lint lint-workflows deny links test test-msrv app docs-build

[group("check")]
[doc("Build the docs site into `site/`, failing on a broken link or snippet")]
docs-build: install-docs
    uv run zensical build --clean

[group("test")]
[doc("Run the test suite")]
[positional-arguments]
test *args:
    cargo test --workspace --exclude purga-app --locked "$@"

[group("test")]
[doc("Run the test suite on the minimum supported Rust version from `Cargo.toml`")]
test-msrv:
    #!/usr/bin/env bash
    set -euo pipefail
    msrv=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)
    rustup toolchain install "$msrv" --profile minimal
    cargo "+$msrv" test --workspace --exclude purga-app --locked

# The `tsc` options copy the `jsconfig.json` that `gpui-shell` writes for the
#  editor, kept in sync by hand. It writes none beside a contributor's own
#  `tsconfig.json`, where `tsc --project` stops with `TS5058`. `--ignoreConfig`
#  lets a contributor's `tsconfig.json` at the root sit beside the files named
#  here, where `tsc` otherwise stops with `TS5112`.
#  https://github.com/longbridge/gpui-kit/blob/69b14e8f8481e4e675b179c38dfff33e29b304f5/crates/shell/src/typings.rs#L119-L150
[group("test")]
[doc("Lint and test the desktop app, which the other recipes leave out since it builds `gpui`, then type-check and lint its script")]
app:
    cargo clippy -p purga-app --all-targets --locked -- --deny warnings
    cargo test -p purga-app --locked
    cargo run -p purga-app --example declarations --locked -- crates/purga-app/app
    npm ci --include=dev --ignore-scripts --no-audit --no-fund
    node_modules/.bin/tsc --ignoreConfig --noEmit --skipLibCheck --allowJs --checkJs \
        --strict --strictNullChecks false --target ES2022 --module ES2022 --moduleResolution bundler --lib ES2022 \
        crates/purga-app/app/main.js crates/purga-app/app/gpui-kit.d.ts
    node_modules/.bin/biome lint --error-on-warnings crates/purga-app/app/main.js

[group("test")]
[doc("Run the benchmarks and print their times")]
bench:
    cargo bench -p purga-core --bench core --locked

# Built before the run, so the instrument runs only the benchmarks.
#  https://codspeed.io/docs/benchmarks/rust
[group("test")]
[doc("Build the benchmarks for CodSpeed")]
bench-build:
    cargo codspeed build -p purga-core

[group("test")]
[doc("Run the benchmarks built by `bench-build`; CI runs it under CodSpeed's instrument")]
bench-run:
    cargo codspeed run

[group("release")]
[doc("Build the release archive of `purga` for one target triple into `dist/`")]
[positional-arguments]
dist target:
    #!/usr/bin/env bash
    set -euo pipefail
    name="purga-{{ version }}-$1"
    executable=purga
    if [[ "$1" == *windows* ]]; then executable=purga.exe; fi

    rustup target add "$1"
    cargo build --release --locked -p purga --target "$1"

    rm -rf "dist/$name"
    mkdir -p "dist/$name"
    cp -R LICENSE README.md docs "target/$1/release/$executable" "dist/$name/"
    cd dist
    if [[ "$1" == *windows* ]]; then
        7z a -bso0 "$name.zip" "$name"
    else
        tar -czf "$name.tar.gz" "$name"
    fi
    rm -rf "$name"

[group("release")]
[doc("Check that the tag names the version in `Cargo.toml` and that `docs/changelog.md` has its section")]
[positional-arguments]
release-check tag:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "$1" != "v{{ version }}" ]]; then
        echo "release-check: tag $1 does not name version {{ version }} from Cargo.toml; bump the version or move the tag" >&2
        exit 1
    fi

    if ! awk -v heading='## [{{ version }}] ' 'index($0, heading) == 1 { found = 1 } END { exit !found }' docs/changelog.md; then
        echo "release-check: docs/changelog.md has no section for {{ version }}, so run just changelog and commit it" >&2
        exit 1
    fi

[group("release")]
[doc("Check that the tag is the newest version tag, so a rerun of an older release never replaces the docs site")]
[positional-arguments]
release-newest tag:
    #!/usr/bin/env bash
    set -euo pipefail
    newest="$(git -c versionsort.suffix=- tag --list 'v*' --sort=-v:refname | sed -n 1p)"
    if [[ "$1" != "$newest" ]]; then
        echo "release-newest: tag $1 is not the newest release tag $newest, so the docs site stays on $newest" >&2
        exit 1
    fi

[group("release")]
[doc("Print the notes of the latest release, one line per change, a merge only when its branch lists none")]
release-notes:
    @just _cliff --latest

[group("release")]
[doc("Write `docs/changelog.md`, the notes of every release up to the version in `Cargo.toml`, for the release commit")]
changelog:
    #!/usr/bin/env bash
    set -euo pipefail
    notes="$(just _cliff --tag v{{ version }})"
    printf '# Changelog\n\n%s\n' "$notes" > docs/changelog.md

    if ! awk -v heading='## [{{ version }}] ' 'index($0, heading) == 1 { found = 1 } END { exit !found }' docs/changelog.md; then
        echo "changelog: no change for {{ version }} is listed, as cliff.toml skips chore, style and test commits, so the release needs another commit" >&2
        exit 1
    fi

[positional-arguments]
_cliff *args:
    #!/usr/bin/env bash
    set -euo pipefail
    context="$(git cliff --context "$@")"
    listed="$(jq -b -r '.[].commits[] | select(.merge_commit | not) | .id' <<< "$context")"
    skipped=()
    for merge in $(jq -b -r '.[].commits[] | select(.merge_commit) | .id' <<< "$context"); do
        branch="$(git rev-list "$merge^1..$merge^2")"
        if [[ -n "$listed" ]] && grep -qxF "$listed" <<< "$branch"; then
            skipped+=(--skip-commit "$merge")
        fi
    done
    git cliff "$@" ${skipped[@]+"${skipped[@]}"}

[group("release")]
[doc("Create the GitHub Release of a tag from the archives in `dist/`, a pre-release when the tag has a `-`")]
[positional-arguments]
release-github tag:
    #!/usr/bin/env bash
    set -euo pipefail
    (cd dist && sha256sum -- * > SHA256SUMS)
    prerelease=""
    if [[ "$1" == *-* ]]; then prerelease="--prerelease"; fi
    notes="$(just release-notes)"
    gh release create "$1" dist/* --verify-tag --title "$1" --notes "$notes" $prerelease

[group("release")]
[doc("Publish `purga-core`, then `purga` and `purga-app`, skipping a crate whose version crates.io already has")]
publish:
    #!/usr/bin/env bash
    set -euo pipefail
    agent="purga-release (https://github.com/purga-dev/purga)"
    for crate in purga-core purga purga-app; do
        if curl --fail --silent --output /dev/null --user-agent "$agent" "https://crates.io/api/v1/crates/$crate/{{ version }}"; then
            echo "$crate {{ version }} is already on crates.io"
        else
            cargo publish --locked -p "$crate"
        fi
    done
