# Releasing

The crates share one version, set in the root `Cargo.toml`. A release is a `v<version>` tag on `main`; pushing it runs `.github/workflows/release.yml`, which builds the archives, creates the GitHub Release and publishes `purga-core`, `purga` and `purga-app`. A tag with a `-`, such as `v0.0.1-beta.1`, makes a pre-release.

## Steps

1. Set `version` in `[workspace.package]` and in the `purga-core` line of `[workspace.dependencies]` in the root `Cargo.toml`, then run `cargo check` so `Cargo.lock` follows. Set it too in the `cargo install` lines of `README.md` and `docs/desktop-app.md`.
2. Commit as `chore(release): <version>` and push `main`; wait for CI to pass.
3. Tag that commit and push the tag:

   ```sh
   git tag -a v<version> -m v<version>
   git push origin v<version>
   ```

4. Watch the Release workflow to the end.

## The first release

crates.io sets up trusted publishing only for a crate that is already published, so the first version of each crate goes up by hand, before its tag:

1. Create an API token at <https://crates.io/settings/tokens> with the `publish-new` scope, and run `cargo publish --locked -p purga-core`, then `cargo publish --locked -p purga` and `cargo publish --locked -p purga-app` with it. Building `purga-app` needs the window system libraries: `just install-app` installs them on Debian or Ubuntu.
2. On each crate's settings page, add a trusted publisher: repository `purga-dev/purga`, workflow `release.yml`, environment `release`.
3. Delete the token, then push the tag; the workflow's crates.io job finds all three versions published and skips them.

## Checking an archive

```sh
gh attestation verify purga-<version>-<target>.tar.gz --repo purga-dev/purga
sha256sum --check --ignore-missing SHA256SUMS
```
