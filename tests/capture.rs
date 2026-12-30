#![cfg(windows)]

use gdi_capture::CaptureSurface;
use std::{
    io,
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::{CreateSolidBrush, UpdateWindow},
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources},
        },
        UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, LWA_ALPHA, RegisterClassW,
            SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow, UnregisterClassW, WNDCLASSW,
            WS_BORDER, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            WindowFromPoint,
        },
    },
    w,
};

// Unequal, so that a capture with swapped coordinates misses the window.
const LEFT: i32 = 40;
const TOP: i32 = 24;
const WIDTH: i32 = 16;
const HEIGHT: i32 = 8;
const BLUE_GREEN_RED: [u8; 3] = [0x33, 0x22, 0x11];

/// Show a solid window with a one-pixel border near the desktop's top-left corner
/// without taking focus. It is layered, like overlays and translucent windows.
fn with_test_window(check: impl FnOnce(HWND)) {
    // The tests share one process-wide window class.
    static CLASS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = CLASS.lock().unwrap();

    // SAFETY: the window lives on this thread and uses the default procedure.
    unsafe {
        // Desktop copies need physical coordinates on a scaled display.
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        assert!(!previous.is_null());
        let module = GetModuleHandleW(null_mut());
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: module,
            lpszClassName: w!("GdiCaptureTest"),
            // COLORREF stores red in the low byte. The class owns the brush.
            hbrBackground: CreateSolidBrush(0x0033_2211),
            ..Default::default()
        };
        assert!(!class.hbrBackground.is_null());
        assert_ne!(RegisterClassW(&class), 0);
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.lpszClassName,
            class.lpszClassName,
            WS_POPUP | WS_BORDER,
            LEFT,
            TOP,
            WIDTH,
            HEIGHT,
            null_mut(),
            null_mut(),
            module,
            null_mut(),
        );
        assert!(!window.is_null());
        assert_ne!(SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA), 0);
        ShowWindow(window, SW_SHOWNOACTIVATE);
        assert_ne!(UpdateWindow(window), 0);
        check(window);
        assert_ne!(DestroyWindow(window), 0);
        assert_ne!(UnregisterClassW(class.lpszClassName, module), 0);
    }
}

fn is_test_color(pixel: &[u8]) -> bool {
    pixel[..3] == BLUE_GREEN_RED
}

#[test]
fn rejects_dimensions_that_cannot_be_allocated() {
    for (width, height) in [(0, 2), (3, -1), (1 << 26, 1), (32_768, 32_768)] {
        let error = CaptureSurface::new(width, height).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn surfaces_do_not_leak_gdi_objects() {
    // SAFETY: this only counts the process's GDI objects.
    let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
    // Holding one makes a count of zero mean that counting failed.
    let _surface = CaptureSurface::new(1, 1).unwrap();
    let before = count();
    assert_ne!(before, 0);
    for _ in 0..100 {
        let mut surface = CaptureSurface::new(1, 1).unwrap();
        surface.copy_desktop(i32::MIN, i32::MIN).unwrap();
    }
    // Other tests hold a few objects at the same time.
    assert!(count() < before + 50, "Surfaces leaked GDI objects");
}

#[test]
fn areas_outside_the_desktop_are_black() {
    let mut surface = CaptureSurface::new(4, 2).unwrap();
    for (left, top) in [
        (i32::MIN, i32::MIN),
        (i32::MIN, 0),
        (-1_000_000, -1_000_000),
        (i32::MAX, i32::MAX),
    ] {
        // Stand in for an earlier frame.
        surface.copy_desktop(left, top).unwrap().fill(255);
        let pixels = surface.copy_desktop(left, top).unwrap();
        assert!(pixels == [0; 32], "Not black at ({left}, {top})");
    }
}

#[test]
fn prints_a_window_over_a_black_surface() {
    // Leave one column and one row outside the window.
    let mut surface = CaptureSurface::new(WIDTH + 1, HEIGHT + 1).unwrap();
    with_test_window(|window| {
        for _ in 0..2 {
            // SAFETY: the default procedure draws on this thread and keeps nothing.
            let pixels = unsafe { surface.print_window(window) }.unwrap();
            for (index, pixel) in pixels.chunks_exact(4).enumerate() {
                let (x, y) = (index as i32 % (WIDTH + 1), index as i32 / (WIDTH + 1));
                if x < WIDTH && y < HEIGHT {
                    let client = (1..WIDTH - 1).contains(&x) && (1..HEIGHT - 1).contains(&y);
                    assert_eq!(is_test_color(pixel), client, "Wrong color at ({x}, {y})");
                } else {
                    assert!(pixel[..3] == [0; 3], "Leftover color at ({x}, {y})");
                }
            }
            // Stand in for an earlier frame.
            pixels.fill(255);
        }
    });
}

#[test]
fn printing_without_a_window_fails() {
    let mut surface = CaptureSurface::new(1, 1).unwrap();
    // SAFETY: a null handle has no window code that could break the rules.
    assert!(unsafe { surface.print_window(null_mut()) }.is_err());
}

#[test]
#[ignore = "requires an unlocked desktop with the top-left corner free"]
fn copies_a_window_from_the_desktop() {
    // Leave out the border.
    let mut surface = CaptureSurface::new(WIDTH - 2, HEIGHT - 2).unwrap();
    with_test_window(|window| {
        // The compositor needs a moment to present the window. Never save or
        // print the pixels, which can belong to something else until then.
        let center = POINT {
            x: LEFT + WIDTH / 2,
            y: TOP + HEIGHT / 2,
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            // SAFETY: this only looks up the window at a point.
            let owner = unsafe { WindowFromPoint(center) };
            assert_eq!(owner, window, "Another window covers the test window");
            let pixels = surface.copy_desktop(LEFT + 1, TOP + 1).unwrap();
            if pixels.chunks_exact(4).all(is_test_color) {
                return;
            }
            assert!(Instant::now() < deadline, "The test color never appeared");
            thread::sleep(Duration::from_millis(30));
        }
    });
}
