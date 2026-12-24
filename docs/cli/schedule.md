# Clean on a schedule

`purga clean --yes` cleans without asking, so a scheduler can run it. Below is a weekly schedule for each system. It runs `purga clean --yes cache` on Sunday at 12:00.

!!! warning
    `cache` takes `risky` targets too, such as downloaded models and test browsers. See what a run will delete first:

    ```sh
    purga clean cache
    ```

## Set it up

The files are also in `docs/schedule` of the release archive and of [the repository](https://github.com/purga-dev/purga/tree/main/docs/schedule).

=== "Linux"

    A systemd user service and a timer. A run missed while you were logged out starts the next time you log in.

    1. Make the folder, then save both files in it:

        ```sh
        mkdir -p ~/.config/systemd/user
        ```

        ??? example "`purga-clean.service`"

            ```ini
            --8<-- "docs/schedule/linux/purga-clean.service"
            ```

        ??? example "`purga-clean.timer`"

            ```ini
            --8<-- "docs/schedule/linux/purga-clean.timer"
            ```

    2. Turn the timer on:

        ```sh
        systemctl --user daemon-reload
        systemctl --user enable --now purga-clean.timer
        ```

    To change the command later, run `systemctl --user edit --full purga-clean.service`, which opens the whole file. To stop it, run `systemctl --user disable --now purga-clean.timer`.

=== "macOS"

    A launchd agent. A run missed while the Mac was asleep starts when it wakes.

    1. Make the folder, then save this file in it:

        ```sh
        mkdir -p ~/Library/LaunchAgents
        ```

        ??? example "`purga-clean.plist`"

            ```xml
            --8<-- "docs/schedule/macos/purga-clean.plist"
            ```

    2. Load it:

        ```sh
        launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/purga-clean.plist
        ```

    To stop it, run `launchctl bootout "gui/$(id -u)/purga-clean"` and delete the file.

=== "Windows"

    A Task Scheduler task. A run missed while the computer was off starts once it's on, on battery too.

    1. Save this file in your user folder, `%USERPROFILE%`:

        ??? example "`purga-clean.xml`"

            ```xml
            --8<-- "docs/schedule/windows/purga-clean.xml"
            ```

    2. Register it. The file isn't needed after that:

        ```bat
        schtasks /Create /XML "%USERPROFILE%\purga-clean.xml" /TN purga-clean
        ```

    To stop it, run `schtasks /Delete /TN purga-clean /F`.

Each file expects the binary in `~/.cargo/bin`, where `cargo install` puts it. For another place, change the path in the line with the command. On Windows the path is in `<Command>` and the words are in `<Arguments>`.

## Pick what to clean

Each file has one line with the command. Change `cache` in it to the ids or tags you want, as you would for `purga clean`:

| Words after `--yes` | What a run cleans |
| --- | --- |
| `cache` | every target tagged `cache` |
| `python javascript` | only the Python and JavaScript caches |
| `pip uv npm` | only these tools |

`purga clean <words>` without `--yes` shows the plan for those words, and refuses a word that's no id or tag.

## If a tool is skipped

A scheduler starts the run with a shorter `PATH` than your shell has. A tool that only your shell finds, such as `go` in `/usr/local/go/bin` or `uv` in `~/.local/bin`, is skipped by a scheduled run, even though `purga clean cache` in your shell lists it.

When the run still finds the tool's files, as with `uv`'s cache, it cleans the rest and ends with exit status 1, so the scheduler shows it failed. A tool that is running at that moment is skipped as running instead, and that skip doesn't fail the run. A program found only through `PATH`, such as `go`, is skipped with no message and no failure.

To keep such a tool, add its folder to `PATH` in the file:

- Linux: an `Environment=PATH=...` line under `[Service]`.
- macOS: an `EnvironmentVariables` entry.

## `sudo`

No built-in `cache` target needs `sudo`. If you add one that does, a scheduled run can't type a password, so it cleans nothing unless `sudo --validate` asks for none.
