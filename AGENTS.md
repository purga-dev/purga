# Rules for working on `purga`

What `purga` does is in the [README](README.md). How to set it up, run the checks, commit and open a pull request is in [`CONTRIBUTING.md`](CONTRIBUTING.md).

## The project stays minimal

- Add code only when a user needs what it does. A feature nobody asked for doesn't go in.
- Prefer deleting code to adding it. A change that does the same with less code is welcome.

## Every rule is declarative

What to clean, where it lives, which command cleans it, how risky it is and what must never be touched are rules. Rules live in declarative files, such as the definitions in `crates/purga-core/definitions/`, never in the program's code. The program's code is the Rust crates and the desktop app's script.

- The program's code is the mechanism only: it reads the files, checks them, measures, deletes, and runs the commands they name. It must not hold a path, a tool, a command or a risk for a particular program it cleans.
- A new app or tool to clean is a new definition file, never a change to the program. It comes with a case file of the same name in `crates/purga-core/tests/cases/`. The case file pins the definition's tags and each target's risk, owners and commands, and lists fixture homes with what a scan of each must offer, so a lowered risk or an added command can't get in unnoticed. A definition still listed in `crates/purga-core/tests/cases/pending.yaml` keeps its commands, owner processes and `unsafe` or `protected` targets in the lists in `crates/purga-core/tests/built_in.rs` until it gets its case file.
- A rule found in the code is moved into a file, never extended.
- What must never be touched is a safety floor: it moves into a built-in file that no definition of your own can widen. Until then it stays in `crates/purga-core/src/validator.rs`, and a change there follows [`CONTRIBUTING.md`](CONTRIBUTING.md#changes-to-the-safety-validator).
- The program's code and its comments never name a real program, not even as an example: write `MyApp.exe`, not the name of a real launcher. Real names belong in the definition files, in a test that truly needs one, in the safety floor until it moves, and in a comment that links the upstream issue or source it depends on.

This is strict: a pull request that puts a rule for a particular program into the program's code is refused. The case files and the lists in `crates/purga-core/tests/built_in.rs` are tests, not rules, so they don't count. The program's own files, such as its config directory, `config.yaml` or the operations log, are part of the mechanism and are not rules.

## Tests

- A test of what a crate exports lives in that crate's `tests/` folder: `src/host.rs` is tested in `tests/host.rs`.
- A `#[cfg(test)] mod tests` at the end of a source file tests only what `tests/` can't reach, such as that file's private functions.
