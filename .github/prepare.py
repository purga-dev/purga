"""Prepare a release in a disposable checkout. Never change the Git history."""

import re
import sys
from pathlib import Path


def version(tag):
    number = r"(?:0|[1-9][0-9]*)"
    identifier = rf"(?:{number}|[0-9A-Za-z-]*[A-Za-z-][0-9A-Za-z-]*)"
    if not re.fullmatch(rf"v{number}\.{number}\.{number}(?:-{identifier}(?:\.{identifier})*)?", tag):
        raise ValueError(f"expected a version tag such as v1.2.3-beta.1, got {tag!r}")
    return tag[1:]


def replace(text, old, new, count=1):
    if text.count(old) != count:
        raise ValueError(f"expected {count} occurrences of {old!r}")
    return text.replace(old, new)


def prepare(root, tag, notes):
    release = version(tag)
    if not notes.strip().startswith(f"## [{release}] - "):
        raise ValueError(f"no changelog entry for {tag}")

    manifest = root / "Cargo.toml"
    lock = root / "Cargo.lock"
    cargo = replace(manifest.read_text(), 'version = "0.0.0-dev"', f'version = "{release}"')
    cargo = replace(cargo, 'version = "=0.0.0-dev"', f'version = "={release}"')
    locked = lock.read_text()
    for name in ("purga", "purga-app", "purga-core"):
        prefix = f'[[package]]\nname = "{name}"\nversion = "'
        locked = replace(locked, prefix + '0.0.0-dev"', prefix + release + '"')

    files = {manifest: cargo, lock: locked, root / "docs/changelog.md": "# Changelog\n\n" + notes.strip() + "\n"}
    for name, count in (("README.md", 2), ("docs/desktop-app.md", 1)):
        path = root / name
        files[path] = replace(path.read_text(), "@VERSION", "@" + release, count)

    for path, text in files.items():
        path.write_text(text)


if __name__ == "__main__":
    prepare(Path.cwd(), sys.argv[1], sys.stdin.read())
