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
Write maintained code, comments and documentation in English.
