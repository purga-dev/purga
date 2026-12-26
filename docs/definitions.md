# Definitions

What `purga` can clean lives in YAML files, one per tool. The built-in ones cover package caches such as `npm`, `pip`, `uv`, `cargo` and `go`. They also cover Docker, Flatpak, Nix, the systemd journal, core dumps, project build directories and more. Add your own to `definitions/` in the [config directory](files.md), no rebuild needed, and check them with `purga lint`.

The built-in definition for `pip`, [`crates/purga-core/definitions/pip.yaml`](https://github.com/purga-dev/purga/blob/main/crates/purga-core/definitions/pip.yaml):

```yaml
--8<-- "crates/purga-core/definitions/pip.yaml"
```
