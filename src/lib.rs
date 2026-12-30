#![cfg(windows)]
#![doc = include_str!("../README.md")]

use std::{
    io,
    ptr::{null_mut, slice_from_raw_parts_mut},
};
use windows_sys::Win32::{
    Foundation::{HWND, SetLastError},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, ReleaseDC, SRCCOPY,
        SelectObject,
    },
    Storage::Xps::PrintWindow,
};

/// A reusable bitmap for captures of one size.
///
/// Both capture methods clear the bitmap, draw into it and borrow its pixels.
/// Rows run top to bottom without padding. Each pixel is four bytes: blue,
/// green, red and one unused byte with an unspecified value. Set that byte to
/// 255 for opaque BGRA.
///
/// The surface is neither `Send` nor `Sync` because its drawing context belongs
/// to the thread that created it.
#[derive(Debug)]
pub struct CaptureSurface {
    dc: HDC,
    bitmap: HBITMAP,
    pixels: *mut [u8],
    width: i32,
    height: i32,
}

impl CaptureSurface {
    /// Allocate a surface of `width` by `height` pixels.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidInput`] if a dimension is not positive or
    /// the bitmap would be too large, or another error if GDI cannot allocate it.
    pub fn new(width: i32, height: i32) -> io::Result<Self> {
        // Bound the row in bits, as GDI does for its stride, and the total in
        // bytes to fit a slice on 32-bit Windows.
        let byte_count = (width > 0 && height > 0)
            .then(|| (width.checked_mul(32)? / 8).checked_mul(height))
            .flatten()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Capture dimensions must be positive and fit in memory",
                )
            })?;
        // Drop releases whatever was allocated if a later step fails.
        let mut surface = Self {
            // SAFETY: a null DC requests one compatible with the screen.
            dc: unsafe { CreateCompatibleDC(null_mut()) },
            bitmap: null_mut(),
            pixels: slice_from_raw_parts_mut(null_mut(), 0),
            width,
            height,
        };
        check(
            !surface.dc.is_null(),
            "Cannot create a capture drawing context",
        )?;

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // A negative height stores the top row first.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        // SAFETY: the header describes an uncompressed bitmap without a color
        // table, and both pointers outlive the call.
        surface.bitmap = unsafe {
            CreateDIBSection(surface.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
        };
        // The OS error is left out. At the GDI object limit it is "invalid
        // parameter", which would blame the dimensions.
        check(
            !surface.bitmap.is_null(),
            "Cannot allocate a capture bitmap",
        )?;
        surface.pixels = slice_from_raw_parts_mut(bits.cast(), byte_count as usize);

        // SAFETY: both handles are live and the bitmap is in no other DC.
        let previous = unsafe { SelectObject(surface.dc, surface.bitmap) };
        check(!previous.is_null(), "Cannot select the capture bitmap")?;
        Ok(surface)
    }

    /// Copy the desktop rectangle whose top-left corner is at `left`, `top`.
    ///
    /// The copy shows what is on screen, including overlapping and translucent
    /// windows. A window that was just shown or redrawn can take a moment to appear
    /// there, so retry until it does or a deadline passes.
    ///
    /// Areas outside the desktop are black, and windows that opt out of capture do
    /// not show their content. Neither is an error. The mouse cursor is not
    /// included. Run it in an unlocked, interactive session, not in a service.
    /// Over Remote Desktop, keep the client connected and not minimized, or the
    /// session can stop drawing.
    ///
    /// Use physical screen coordinates, which can be negative on a secondary
    /// monitor. Make the thread per-monitor DPI-aware before asking Windows for
    /// them, since Rust programs and tests are not by default. Otherwise the copy
    /// can show a different place on a scaled display, without an error.
    ///
    /// # Errors
    ///
    /// Returns an error if GDI cannot read the desktop, with the OS error code
    /// when there is one.
    pub fn copy_desktop(&mut self, left: i32, top: i32) -> io::Result<&mut [u8]> {
        self.clear();
        // SAFETY: a null window requests the screen.
        let screen = unsafe { GetDC(null_mut()) };
        check(!screen.is_null(), "Cannot open the screen drawing context")?;
        let copied = check_last_error(
            // SAFETY: both DCs are live.
            || unsafe {
                BitBlt(self.dc, 0, 0, self.width, self.height, screen, left, top, SRCCOPY)
            } != 0,
            "Cannot copy the desktop pixels",
        );
        // SAFETY: this thread acquired the screen DC above.
        unsafe { ReleaseDC(null_mut(), screen) };
        copied?;
        self.pixels()
    }

    /// Ask a window to draw its full frame, starting at the surface's top-left
    /// corner.
    ///
    /// The frame includes the title bar and borders, so take the surface size from
    /// `GetWindowRect`, not from the client area. Call it from a thread with the
    /// window's DPI awareness, or the size can be wrong on a scaled display.
    /// Anything beyond the surface is cut off without an error.
    ///
    /// The title bar and borders can look different from those on screen, so check
    /// the content. To find a client-area point in the surface, convert it with
    /// `ClientToScreen` and subtract the top-left corner from `GetWindowRect`.
    ///
    /// Other windows can cover the window, but it must be shown and not minimized.
    /// Otherwise the pixels are mostly black, without an error. Content rendered by
    /// the GPU can be missing. Use [`copy_desktop`](Self::copy_desktop) for it.
    ///
    /// This call blocks until the window responds. `HWND` is a `*mut c_void`. Pass
    /// `hwnd.0` from the `windows` crate, or `hwnd.get() as _` from
    /// `raw-window-handle`.
    ///
    /// # Errors
    ///
    /// Returns an error if the window cannot be printed.
    ///
    /// # Safety
    ///
    /// If `window` refers to an existing window, you must control that window's
    /// code, in this process or another. A null handle or the handle of a destroyed
    /// window only returns an error, but Windows can reuse a destroyed window's
    /// handle for another program's window. The code that handles the window's
    /// messages, and those of its child windows, must:
    ///
    /// - finish drawing before it returns. GDI queues drawing per thread, so code
    ///   on a thread other than the caller's must call `GdiFlush` first.
    /// - leave the device context and its selected bitmap intact.
    /// - keep no access to the context, the bitmap or the pixels after the call,
    ///   even if the call fails.
    pub unsafe fn print_window(&mut self, window: HWND) -> io::Result<&mut [u8]> {
        self.clear();
        check(
            // SAFETY: the DC is live and the caller upholds the window contract.
            unsafe { PrintWindow(window, self.dc, 0) } != 0,
            "Cannot print the window",
        )?;
        self.pixels()
    }

    /// Both native calls can succeed without drawing every pixel. Clearing keeps
    /// an earlier frame from passing for the current one.
    fn clear(&mut self) {
        // SAFETY: GdiFlush has no preconditions. A failure here belongs to
        // drawing queued before this capture, so it is not reported.
        unsafe { GdiFlush() };
        // SAFETY: as in `pixels`.
        unsafe { &mut *self.pixels }.fill(0);
    }

    fn pixels(&mut self) -> io::Result<&mut [u8]> {
        check(
            // SAFETY: GdiFlush has no preconditions. It completes drawing that is
            // still queued on this thread.
            unsafe { GdiFlush() } != 0,
            "Cannot finish drawing the capture",
        )?;
        // SAFETY: the bitmap owns these bytes until Drop. The exclusive borrow
        // keeps this surface from drawing while the caller holds them.
        Ok(unsafe { &mut *self.pixels })
    }
}

impl Drop for CaptureSurface {
    fn drop(&mut self) {
        // SAFETY: the surface owns both handles. Deleting the DC first releases
        // the bitmap selected into it. GDI rejects handles that are still null
        // because `new` failed.
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

fn check(success: bool, message: &'static str) -> io::Result<()> {
    if success {
        Ok(())
    } else {
        Err(io::Error::other(message))
    }
}

/// Like [`check`], but prefers the OS error. The call can fail without setting
/// one, so an earlier code is cleared first.
fn check_last_error(call: impl FnOnce() -> bool, message: &'static str) -> io::Result<()> {
    // SAFETY: this only sets the calling thread's error code.
    unsafe { SetLastError(0) };
    if call() {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(0) {
        Err(io::Error::other(message))
    } else {
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_the_os_error_of_this_call_only() {
        let fail_with_code = || {
            // SAFETY: this only sets the calling thread's error code.
            unsafe { SetLastError(5) };
            false
        };
        let error = check_last_error(fail_with_code, "message").unwrap_err();
        assert_eq!(error.raw_os_error(), Some(5));

        // The code above is still set, but this call did not set it.
        let error = check_last_error(|| false, "message").unwrap_err();
        assert_eq!(error.to_string(), "message");
    }

    #[test]
    fn a_failed_desktop_copy_is_an_error() {
        let mut surface = CaptureSurface::new(1, 1).unwrap();
        // SAFETY: the surface owns this DC and does not use it again.
        unsafe { DeleteDC(surface.dc) };
        surface.dc = null_mut();
        assert!(surface.copy_desktop(0, 0).is_err());
    }
}
