# Where `purga` keeps its files

The config directory holds your definitions, `config.yaml`, and your own desktop app interface in `app/`. The state directory holds the operations log, and the built-in desktop app interface in `bundled-app/`.

- Linux: config in `~/.config/purga`, state in `~/.local/state/purga`.
- macOS: config in `~/.config/purga`, state in `~/Library/Application Support/purga`.
- Windows: config in `%APPDATA%\purga`, state in `%LOCALAPPDATA%\purga`.

`$XDG_CONFIG_HOME` and `$XDG_STATE_HOME` move them on every system. `$PURGA_CONFIG_DIR` and `$PURGA_STATE_DIR` name the directories themselves and win over the XDG variables.
