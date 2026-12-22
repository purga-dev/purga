# Safety

- A validator checks every path and command right before `purga` acts on it, whatever a definition says.
- Paths outside your home are refused. So are folders with keys and passwords inside your home, such as `~/.ssh`, `~/.gnupg`, `~/.config` (or `$XDG_CONFIG_HOME`) and `~/.netrc`. The GNOME keyring, the macOS keychain, the Windows credential store and Firefox profiles are refused too.
- The one exception is core dumps: `sudo rm` removes them one file at a time, only from `/var/lib/systemd/coredump`.
- Commands are limited to the ones the built-in definitions run, so a definition of your own can't add a new one. Nor can it run one under `sudo` that no built-in definition does, or give one a lower risk than the built-in definition gives it.
- Cleaning deletes for good: there's no undo. Every action is written to an operations log.
