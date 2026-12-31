# Releasing

The crates share one version, set in the root `Cargo.toml`. A release is a `v<version>` tag on `main`; pushing it runs `.github/workflows/release.yml`, which builds the archives, creates the GitHub Release and publishes `purga-core`, `purga` and `purga-app`. A tag with a `-`, such as `v0.0.1-beta.1`, makes a pre-release. Once the crates are published, the same workflow publishes the docs site as its last step, and only for the newest release tag, so the site shows the manual of the newest release and a failed release changes nothing.

## Steps

1. Set `version` in `[workspace.package]` and in the `purga-core` line of `[workspace.dependencies]` in the root `Cargo.toml`, then run `cargo check` so `Cargo.lock` follows. Set it too in the `cargo install` lines of `README.md` and `docs/desktop-app.md`. Then run `just changelog` with `git-cliff` `2.14.2` to write the release into `docs/changelog.md`. The recipe fails when no change since the last release is listed, as `chore`, `style` and `test` commits are left out, and the release refuses a tag whose section is missing.
2. Commit as `chore(release): <version>` and push `main`; wait for CI to pass.
3. Tag that commit and push the tag:

   ```sh
   git tag -a v<version> -m v<version>
   git push origin v<version>
   ```

4. Watch the Release workflow to the end.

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
