# GDI Capture

Follow the public contract in [README.md](README.md) and in the doc comments of
[src/lib.rs](src/lib.rs).

Keep the API to one reusable surface with a desktop copy and a window print.
Callers own window discovery, DPI awareness, color conversion and image files.

Never save, print or log captured pixels, including in tests. Capture only
windows that the test creates.

Run `cargo test -- --include-ignored` on Windows after changing a capture path,
since `mise run check` skips the desktop test. Let one agent at a time use the
Windows desktop, since other windows and input cause false failures.

Keep benchmark results and comparisons with other crates out of the README.
Support the declared minimum versions of Rust and `windows-sys`.

Use `mise run check`. On other systems it lints the Windows code but runs no
tests.

Create version tags and releases only when asked. For a release, update the
version in `Cargo.toml`, `Cargo.lock` and, when it changes there, the usage
example of the README, commit to `main` and push a matching tag such as
`v0.2.0`. The Release workflow publishes it.

Write maintained code, comments and documentation in English.
