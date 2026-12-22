# Safety

A validator checks every path and command right before `purga` acts on it, whatever a definition says.

!!! danger
    Cleaning deletes for good: there's no undo. Every action is written to an operations log in the [state directory](files.md).

## Paths it refuses

- Paths outside your home.
- Folders with keys and passwords inside your home, such as `~/.ssh`, `~/.gnupg`, `~/.config` (or `$XDG_CONFIG_HOME`) and `~/.netrc`.
- The GNOME keyring, the macOS keychain, the Windows credential store and Firefox profiles.

The one exception is core dumps: `sudo rm` removes them one file at a time, only from `/var/lib/systemd/coredump`.

## Commands it refuses

Commands are limited to the ones the built-in definitions run, so a definition of your own can't:

- add a new command,
- run one under `sudo` that no built-in definition does,
- or give one a lower risk than the built-in definition gives it.
