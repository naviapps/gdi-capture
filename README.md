# GDI Capture

Check pixels in Windows UI tests. Have one of your own windows draw itself, or
copy a region of the desktop, and read the result straight from a reusable
buffer.

- **Covered windows work.** `print_window` has your window draw straight into the
  buffer, even when other windows cover it.
- **No stale pixels.** Anything a capture does not cover is black, never left
  over from the previous frame.
- **No side effects.** The crate does not change your process's DPI awareness,
  write files or start threads.
- **One direct dependency**, `windows-sys`. The crate is empty on other
  platforms.

## Usage

```toml
[target.'cfg(windows)'.dependencies]
gdi-capture = "0.1"
```

Copy a region of the desktop, in physical screen coordinates:

```rust,no_run
use gdi_capture::CaptureSurface;

fn main() -> std::io::Result<()> {
    let mut surface = CaptureSurface::new(64, 32)?;
    let pixels = surface.copy_desktop(100, 80)?;
    println!("RGB: {}, {}, {}", pixels[2], pixels[1], pixels[0]);
    Ok(())
}
```

Pixels run from the top left without padding, four bytes each: blue, green, red
and one unused byte. A desktop copy needs an unlocked, interactive session.

Or have one of your own windows draw itself. Pass its `HWND`:

```rust,no_run
use gdi_capture::CaptureSurface;

/// Check that a pixel is white. It is 100 pixels right and 80 pixels down from
/// the corner of the window, including its title bar and borders.
///
/// # Safety
///
/// `window` must meet the safety rules of `CaptureSurface::print_window`.
unsafe fn assert_white(window: *mut std::ffi::c_void) -> std::io::Result<()> {
    let mut surface = CaptureSurface::new(640, 480)?;
    // SAFETY: the caller upholds the rules.
    let pixels = unsafe { surface.print_window(window) }?;
    let start = (80 * 640 + 100) * 4;
    assert_eq!(pixels[start..start + 3], [255, 255, 255]);
    Ok(())
}
```

`print_window` is `unsafe` because the window draws directly into the buffer. Use
it only with your own windows, and read its safety section first. The window must
be shown and not minimized. Content rendered by the GPU can be missing, so use
`copy_desktop` for it.

Reuse the surface for captures of the same size. Windows can delay either kind
of capture by several display refreshes.

See the [API documentation](https://docs.rs/gdi-capture) for window size, DPI and
safety details.

## Other needs

This crate does not find windows, save images or record video. See
[win-screenshot](https://crates.io/crates/win-screenshot) for other
applications' windows, [xcap](https://crates.io/crates/xcap) for several
operating systems and
[windows-capture](https://crates.io/crates/windows-capture) for continuous
capture.

## Development

Run `cargo test` on Windows. It briefly shows a small window without taking
focus and does not read what is on screen. To test desktop capture as well,
unlock the screen, keep its top-left corner clear and run
`cargo test -- --include-ignored`.

Before opening a pull request, run `mise run check` with
[mise](https://mise.jdx.dev/).

## License

[MIT](https://github.com/naviapps/gdi-capture/blob/main/LICENSE)
