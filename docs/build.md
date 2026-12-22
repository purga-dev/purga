# Build

```sh
cargo build --release
just ci
```

Run the tree from a checkout with `cargo run --release -p purga`, since a debug build lags when it redraws the screen.

[`CONTRIBUTING.md`](https://github.com/purga-dev/purga/blob/main/CONTRIBUTING.md) says what `just ci` needs. The workspace has three crates: `purga-core`, the library, `purga`, the command line, and `purga-app`, the [desktop app](desktop-app.md).
