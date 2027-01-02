# Definition fields

A definition file is one YAML document. `purga` refuses a file with a field it doesn't know, a missing required field, or a word such as `yes` where it wants `true` or `false`.

??? example "A definition of your own"

    ```yaml
    schema: 1
    id: my-app
    kind: application
    name: MyApp
    detect:
      any:
        - program: my-app
    targets:
      - id: cache
        label: MyApp cache
        description: >-
          Files MyApp downloaded. It downloads them again when it needs them.
        risk: safe
        os: [linux, macos]
        owners:
          - process: my-app
        select:
          children:
            dir: "{cache}/my-app"
        clean: delete
    ```

## Definition

The top of the file: one app or tool and what it can clean.

| Field | Required | What it means |
|---|---|---|
| `schema` | yes | The file format version. Always `1`. |
| `id` | yes | A short name in lowercase words joined by `-`. A definition of your own with the same `id` as a built-in one replaces it. |
| `kind` | yes | `application`, `service`, `toolchain` or `system`. |
| `name` | yes | The name `purga` shows. Never blank. |
| `tags` | no | Words to group definitions by, such as `cache` or `dev`, each in lowercase words joined by `-`. |
| `detect` | yes | When the app counts as installed. A definition that isn't detected is hidden. See [detect](#detect). |
| `targets` | yes | What it can clean, a list of [targets](#target). Never empty. |

### Detect

`detect` takes one of these:

| Field | What it means |
|---|---|
| `always` | Always installed, written as a bare word: `detect: always`. |
| `any` | Installed when any probe in its list finds something. Never empty. |

Each probe in `any` is one of these:

| Field | What it means |
|---|---|
| `program` | A program found on `PATH`, given as a bare name with no folder. |
| `path` | A path that exists, a template or a [path from a variable](#a-path-from-a-variable) without `markers`, never a path from a command. |

## Target

One thing a definition can clean.

| Field | Required | What it means |
|---|---|---|
| `id` | yes | A name unique within the definition, in lowercase words joined by `-`. |
| `label` | yes | The name `purga` shows for it. Never blank. |
| `description` | yes | What it is and what happens once it's cleaned. Never empty. |
| `risk` | yes | `safe`, `risky`, `unsafe` or `protected`, as the [risk table](cli/commands.md#scan) explains. There's no default. Give `unsafe` or `protected` to anything that may hold the user's own data, since `purga clean` never takes those. See [Safety](safety.md). |
| `os` | yes | The systems it applies to: a list of `linux`, `macos` and `windows`. Never empty. |
| `age_days` | no | Offer an item only when nothing in it changed for this many days. Read only where items are files or folders, so a `none` or `tool_list` target ignores it. |
| `owners` | no | Programs run by the same user as `purga`. Each entry gives a `process` name or a `command` fragment. While one runs, or while `purga` can't read the running programs, the target is skipped. |
| `elevate` | no | `true` runs the clean through `sudo`, on Linux and macOS only, and only for the files and commands [Safety](safety.md) allows. |
| `select` | yes | How it finds the items to clean. See [select](#select). |
| `clean` | yes | `delete` removes each item for good. `run_tool` runs a command instead, given as a list, `[<command>, <argument>, ...]`. Which one a target takes is in [select](#select). |
| `estimate` | no | How to size a target that has no items, so `purga` can show what its command would free. See [estimate](#estimate). |

For `process`, give the full process name without the `.exe` suffix. For example, write `process: MyApp` for `MyApp.exe`.

If a `command` fragment starts with a letter or digit, the character just before it can't be a letter or digit. For example, `command: server` matches `/bin/server --listen` but misses `myserver --listen`. Both `process` and `command` are case-sensitive on Linux and ignore case on macOS and Windows.

## Paths

A path template starts with `{home}`, `{cache}`, `{data}`, `{state}` or `{root}`, such as `"{cache}/pip"`. After the start comes nothing or `/` and the rest of the path, with no `..` and no other `{...}`. [`folders.yaml`](https://github.com/purga-dev/purga/blob/main/crates/purga-core/folders.yaml) says where `{cache}`, `{data}` and `{state}` are on each system, and `{root}` is `/` on Linux and macOS, with nothing under it on Windows. `{state}` exists only on Linux: on macOS and Windows a path under it finds nothing, so a target using it lists only `linux` in its `os`, and another target covers the other systems with `{data}` or `{cache}`.

For `join` under a variable path, a command path or `children`, use a relative path such as `join: app/cache`. The loader treats both `/` and `\` as separators. It rejects empty parts (including leading, trailing or doubled separators), `..` parts and paths made entirely of `.` parts. The path can't contain `{`, `}`, `:` or a null character.

### A path from a variable

A path can also come from an environment variable. As a target's `path`, it needs either `join` or `markers`, not both. As a `dir`, it needs `join`. Nowhere else does it take `markers`:

| Field | Required | What it means |
|---|---|---|
| `env` | yes | The environment variable that holds the path, a name of capital letters, digits and `_`. |
| `default` | yes | The template used when the variable isn't set or holds a relative path. |
| `join` | no | A path to append to the variable's value. If `purga` falls back to `default`, it appends `join` there too. |
| `markers` | no | Files or folders the app writes there. A folder the variable names is offered only when it holds one. A part that is only `*` matches any one name, but not as the last part. A `*` inside a name, such as `cache-*`, is taken as it is written. |

### A path from a command

Or from what a command prints:

| Field | Required | What it means |
|---|---|---|
| `tool` | yes | The command to run, as a list: `[<command>, <argument>, ...]`. |
| `default` | yes | The template used when the command fails, is refused, prints nothing or prints a relative path. Only the first line it prints counts. |
| `join` | no | A path to append to the command's answer. If `purga` falls back to `default`, it appends `join` there too. |

## Select

`select` takes exactly one of these:

| Field | What it means | Cleaned with |
|---|---|---|
| `none` | No items: the target is one run of its `clean` command. | `run_tool` |
| `path` | The [path](#paths) itself is one item. | `delete` or `run_tool` |
| `children` | Every entry directly inside a folder is an item. See [children](#children). | `delete` |
| `versions` | Version folders, keeping the last changed, and the one in use when `keep_launcher` names it. See [versions](#versions). | `delete` |
| `projects` | Build folders found inside project folders. See [projects](#projects). | `delete` |
| `tool_list` | A command whose output lines are the items, as a list: `[<command>, <argument>, ...]`. | `run_tool` with `{item}` as a whole argument. `--name={item}` fails validation. |
| `unlisted` | Every folder directly inside a folder whose name a command doesn't print. See [unlisted](#unlisted). | `delete` |

### Children

| Field | Required | What it means |
|---|---|---|
| `dir` | yes | The [path](#paths) of the folder. |
| `join` | no | A [relative path](#paths) inside each entry. The folder at that path becomes the item. |
| `busy_if_listed_by` | no | A command that prints the names of the entries in use, one per line. An entry it prints is skipped. When the command fails or isn't allowed, the whole target is held back. |

### Versions

| Field | Required | What it means |
|---|---|---|
| `dir` | yes | The [path](#paths) of the folder that holds one folder per version. |
| `keep_newest` | yes | How many entries to keep, the ones changed last. Files count as well as folders, and the order is by time, not by version number. |
| `keep_launcher` | no | A program on `PATH`, given as a bare name, whose real path names the version in use, which is kept too. When the program isn't found, or its real path is outside `dir`, nothing is cleaned. |

### Projects

| Field | Required | What it means |
|---|---|---|
| `roots` | yes | The [paths](#paths) to look for projects in. Never empty. |
| `depth` | yes | How many folders deep to look, from `1` to `32`. |
| `names` | yes | Folder names that are build output wherever they appear. It can be empty only when `guarded` isn't. |
| `guarded` | no | Folders that are build output only beside a file, each with `name`, the folder name, and `marker`, the file. |

Use a single folder name for each entry in `names` and each `guarded` name. **`names` takes precedence.** If you list `target` in both places, `purga` offers it even when `Cargo.toml` is missing.

To require a sibling `Cargo.toml`, list `target` only in `guarded` with `marker: Cargo.toml`. Without that file, `purga` skips `target` and everything inside it, including `target/.venv`.

It doesn't look inside a hidden folder, one whose name starts with `.`, unless that folder holds an entry that `enter_hidden` in [`folders.yaml`](#paths) names, `.git` as shipped.

### Unlisted

| Field | Required | What it means |
|---|---|---|
| `dir` | yes | The [path](#paths) of the folder. |
| `listed_by` | yes | A command that prints the names or full paths of the folders to keep, one per line. When it prints nothing, nothing is cleaned. |

## Estimate

`estimate` takes exactly one of these:

| Field | What it means |
|---|---|
| `usage` | A mapping of `path`, a [path](#paths), and `keep_bytes`, which is optional, such as `usage: {path: "{cache}/pip"}`. The size is that of the files under `path`, less `keep_bytes` if the command leaves that many bytes behind. |
| `listed_paths` | The size of the files under every path a command prints, one absolute path per line, as a list: `[<command>, <argument>, ...]`. A relative path it prints is not counted. |
| `tool_sizes` | The sum of the sizes a command prints as JSON lines. See [tool sizes](#tool-sizes). |

### Tool sizes

| Field | Required | What it means |
|---|---|---|
| `tool` | yes | The command, as a list: `[<command>, <argument>, ...]`. |
| `matching` | no | Count a line only when each named field holds one of the listed values. |
| `size` | yes | The field holding each line's size, such as `6.3GB`. |

Every command a definition runs must be one the built-in definitions already run. See [Safety](safety.md#commands-it-refuses).
