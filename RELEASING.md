# Releasing

The crates share one version, set in the root `Cargo.toml`. A release is a `v<version>` tag on `main`; pushing it runs `.github/workflows/release.yml`, which builds the archives, creates the GitHub Release and publishes `purga-core`, `purga` and `purga-app`. A tag with a `-`, such as `v0.0.1-beta.1`, makes a pre-release. Once the crates are published, the same workflow publishes the docs site as its last step, and only for the newest release tag, so the site shows the manual of the newest release and a failed release changes nothing.

## Steps

1. On a clean checkout, run `just release <version>`, such as `just release 0.0.1-beta.3`. It needs `cargo`, `gh`, `jq` and `git-cliff`, and `just install-release` installs `git-cliff` at the version the Release workflow uses. Before creating the branch, it stops if `v<version>` already exists locally or on GitHub, or if the version is lower than the one on `main`. It sets the version in the root `Cargo.toml`, `Cargo.lock` and the `cargo install` lines of `README.md` and `docs/desktop-app.md`, and runs `just changelog` to write the release into `docs/changelog.md`. Then it commits `chore(release): <version>` on the branch `chore/release-<version>`, pushes it and opens its pull request. `just changelog` fails when no change since the last release is listed, as `chore`, `style` and `test` commits are left out, and the release refuses a tag whose section is missing.
2. Merge the pull request once `CI` passes. The Release workflow runs the macOS tests itself and stops on a failure, before it builds anything.
3. Run `just release <version>` again. It asks GitHub which commit the merged pull request from `chore/release-<version>` left on `main`: the merge commit, the squash commit or the last rebased commit, so a fix pushed to that pull request after the version bump is in the release. It tags that commit `v<version>`, even when `main` has moved on or carries a newer version since. It stops when a `v<version>` tag already points at another commit, here or on GitHub. Then it pushes the tag and watches the Release workflow to the end.

## The first release

crates.io sets up trusted publishing only for a crate that is already published, so the first version of each crate goes up by hand, before its tag:

1. Wait for the `macOS` run of the release commit to pass as well as `CI`: a crate published by hand skips the Release workflow's macOS tests. Create an API token at <https://crates.io/settings/tokens> with the `publish-new` scope, and run `cargo publish --locked -p purga-core`, then `cargo publish --locked -p purga` and `cargo publish --locked -p purga-app` with it. Building `purga-app` needs the window system libraries: `just install-app` installs them on Debian or Ubuntu.
2. On each crate's settings page, add a trusted publisher: repository `purga-dev/purga`, workflow `release.yml`, environment `release`.
3. Turn GitHub Pages on: in the repository settings set Pages' source to GitHub Actions, then in the `github-pages` environment it creates add a deployment rule for tags matching `v*`, since the environment refuses a tag otherwise.
4. Delete the token, then push the tag; the workflow's crates.io job finds all three versions published and skips them.

## Checking an archive

```sh
gh attestation verify purga-<version>-<target>.tar.gz --repo purga-dev/purga
sha256sum --check --ignore-missing SHA256SUMS
```
