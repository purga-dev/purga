# Definitions

What `purga` can clean lives in YAML files, one per app or tool. The built-in ones cover:

- Apps and games, such as browsers, shader caches, game launchers and media editors.
- Package caches, such as `npm`, `pip` and `cargo`.
- Docker, Flatpak, the systemd journal, core dumps, project build directories and more.

[See every built-in definition](https://github.com/purga-dev/purga/tree/main/crates/purga-core/definitions).

Add your own to `definitions/` in the [config directory](files.md), no rebuild needed, and check them with [`purga lint`](cli/commands.md#lint).

??? example "The built-in definition for `pip`"

    [`crates/purga-core/definitions/pip.yaml`](https://github.com/purga-dev/purga/blob/main/crates/purga-core/definitions/pip.yaml):

    ```yaml
    --8<-- "crates/purga-core/definitions/pip.yaml"
    ```

Every field a definition file can hold is in [Definition fields](definition-fields.md).
