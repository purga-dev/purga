# Clean on a schedule

`purga clean --yes` cleans without asking, so a scheduler can run it. This folder holds a weekly schedule for each system, set to run `purga clean --yes cache` on Sunday at 12:00.

The commands below run from this folder: `docs/schedule` in an unpacked release archive, or, after `cargo install`, a folder where you saved the files from [the repository](https://github.com/purga-dev/purga/tree/main/docs/schedule).

`cache` takes `risky` targets too, such as downloaded models and test browsers. See what a run will delete first:

```sh
purga clean cache
```

## Pick what to clean

Each file has one line with the command. Change `cache` in it to the ids or tags you want, as you would for `purga clean`:

| Words after `--yes` | What a run cleans |
| --- | --- |
| `cache` | every target tagged `cache` |
| `python javascript` | only the Python and JavaScript caches |
| `pip uv npm` | only these tools |

`purga clean <words>` without `--yes` shows the plan for those words, and refuses a word that's no id or tag.

The files expect the binary in `~/.cargo/bin`, where `cargo install` puts it. For another place, change the path in the same line. On Windows the path is in `<Command>` and the words are in `<Arguments>`.

## Tools found through `PATH`

A scheduler starts the run with a shorter `PATH` than your shell has. A tool that only your shell finds, such as `go` in `/usr/local/go/bin` or `uv` in `~/.local/bin`, is skipped by a scheduled run, even though `purga clean cache` in your shell lists it. To keep it, add its folder to `PATH` in the file: an `Environment=PATH=...` line under `[Service]` on Linux, an `EnvironmentVariables` entry on macOS.

## Linux

A systemd user service and a timer. A run missed while you were logged out starts the next time you log in.

```sh
mkdir -p ~/.config/systemd/user
cp linux/purga-clean.service linux/purga-clean.timer ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now purga-clean.timer
```

To change the command later, run `systemctl --user edit --full purga-clean.service`, which opens the whole file. To stop it, run `systemctl --user disable --now purga-clean.timer`.

## macOS

A launchd agent. A run missed while the Mac was asleep starts when it wakes.

```sh
cp macos/purga-clean.plist ~/Library/LaunchAgents/
launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/purga-clean.plist
```

To stop it, run `launchctl bootout "gui/$(id -u)/purga-clean"` and delete the file.

## Windows

A Task Scheduler task. A run missed while the computer was off starts once it's on, on battery too.

```bat
schtasks /Create /XML windows\purga-clean.xml /TN purga-clean
```

To stop it, run `schtasks /Delete /TN purga-clean /F`.

## `sudo`

No built-in `cache` target needs `sudo`. If you add one that does, a scheduled run can't type a password, so it cleans nothing unless `sudo --validate` asks for none.
