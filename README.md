# Hush

A small floating clock for the primary display. Hush sits above the bottom of the work area and leaves the system taskbar in place.

## Controls

- Click the clock or press **Ctrl + Alt + H** to toggle the current month. The shortcut is optional and stays unavailable if another app has claimed it.
- With the clock focused, use **Enter** or **Space** to toggle the calendar.
- Press **Esc** or switch to another app to dismiss the calendar.
- Press **Alt + F4** while Hush has focus to exit.

The clock follows the local short time format. The calendar uses English labels and starts each week on Monday. Hush hides when the foreground window covers the primary display.

## Build

Use a stable Rust MSVC toolchain with the desktop C++ build tools and platform SDK on a 64-bit Windows 11 machine.

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
.\target\release\hush.exe
```

The native integration test creates hidden windows and needs an interactive desktop session. Check the visible result separately on both light and dark backgrounds, at mixed display scales, with reduced motion, and after returning from fullscreen.