# Rules for working on `purga`

What `purga` does is in the [README](README.md), and how to build it and run the checks is in its [Build section](README.md#build).

## The project stays minimal

- Add code only when a user needs what it does. A feature nobody asked for doesn't go in.
- Prefer deleting code to adding it. A change that does the same with less code is welcome.

## Every rule is declarative

What to clean, where it lives, which command cleans it, how risky it is and what must never be touched are rules. Rules live in declarative files, such as the definitions in `crates/purga-core/definitions/`, never in the Rust code.

- The Rust code is the mechanism only: it reads the files, checks them, measures, deletes, and runs the commands they name. It must not name a tool, an app, a path, a command or a risk of its own.
- A new app or tool to clean is a new definition file, never a change to the program. If it adds a command, an owner process or an `unsafe` or `protected` target, add that to `crates/purga-core/tests/built_in.rs`. The lists there keep a dangerous target from getting in unnoticed.
- A rule found in the code is moved into a file, never extended.

This is strict: a pull request that puts a rule or a hardcoded path, tool or command into the program's code is refused. The lists in `crates/purga-core/tests/built_in.rs` are tests, not rules, so they don't count.
