import shutil
import tempfile
import tomllib
import unittest
from pathlib import Path

from prepare import prepare, version


class ReleaseTests(unittest.TestCase):
    def test_tags(self):
        for tag in ("v1.0.0", "v0.1.0-beta.3", "v1.2.3-rc-1"):
            self.assertEqual(version(tag), tag[1:])
        for tag in ("1.0.0", "v1.2", "v01.2.3", "v1.2.3-01", "v1.2.3-rc..1",
                    "v1.2.3+build", "v1.2.3/other"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                version(tag)

    def test_tag_applies_to_packages_and_docs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "docs").mkdir()
            for file in ("Cargo.toml", "Cargo.lock", "README.md", "docs/desktop-app.md"):
                shutil.copyfile(file, root / file)

            release = "1.2.3-beta.4"
            tag = "v" + release
            with self.assertRaises(ValueError):
                prepare(root, tag, "## [1.2.2] - 2026-01-01")
            notes = f"## [{release}] - 2026-01-02\n\n- A change"
            prepare(root, tag, notes)

            workspace = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]
            self.assertEqual(workspace["package"]["version"], release)
            self.assertEqual(workspace["dependencies"]["purga-core"]["version"], "=" + release)
            packages = tomllib.loads((root / "Cargo.lock").read_text())["package"]
            self.assertEqual({p["name"] for p in packages if p["version"] == release},
                             {"purga", "purga-app", "purga-core"})
            self.assertIn(notes, (root / "docs/changelog.md").read_text())
            self.assertIn("purga@" + release, (root / "README.md").read_text())
            self.assertIn("purga-app@" + release, (root / "docs/desktop-app.md").read_text())


if __name__ == "__main__":
    unittest.main()
