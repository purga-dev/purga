# Releasing

1. Choose a commit on `main` with green CI. Check that it includes a change listed by `cliff.toml` (`chore`, `style` and `test` are skipped).
2. Choose a new version greater than the previous release. Use SemVer without build metadata. A prerelease such as `0.0.1-beta.3` is marked as a prerelease on GitHub.
3. Create an annotated `v<version>` tag on that commit and push just that tag. **Pushing the tag starts publication.** There is no version bump pull request.

```sh
git fetch origin main --tags
git tag -a v<version> <commit> -m v<version>
git push origin refs/tags/v<version>
```

The Release workflow takes the version from the tag. It prepares the Cargo workspace, lockfile, install examples and changelog once. The macOS tests, binary archives, crates.io packages and docs site use the same source archive. Only the newest release updates the site, after publication to crates.io.

A checkout and GitHub's automatic source downloads use `0.0.0-dev`. To build the tagged version locally, download `purga-<version>-source.tar.gz` from the release and extract it in an empty directory.

If a job fails, rerun the failed jobs on the same tag. Already published crates are skipped. Never move a published tag.

## Checking an archive

```sh
gh attestation verify purga-<version>-<target>.tar.gz --repo purga-dev/purga
sha256sum --check --ignore-missing SHA256SUMS
```
