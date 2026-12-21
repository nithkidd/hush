# Hush

A floating app strip and a separate clock for the primary display. This preview runs alongside the existing taskbar. It leaves desktop settings untouched.

The glass lens bends only the icons and type drawn by Hush. It never captures the screen.

## Controls

- Click an app to switch to it, restore it, or minimize its single active window. Windows are grouped by executable path.
- Right-click an app to pin or unpin it. Click a closed pinned app to launch its executable. Pins are stored locally in `%LOCALAPPDATA%\\Hush\\pins.toml`.
- Scroll over the strip to reach additional apps when space is limited.

- Click the clock or press **Ctrl + Alt + H** to toggle the current month. The shortcut is optional and stays unavailable if another app has claimed it.
- With the clock focused, use **Enter** or **Space** to toggle the calendar.
- Press **Esc** or switch to another app to dismiss the calendar.
- Press **Alt + F4** while Hush has focus to exit.

The clock follows the local short time format. The calendar uses English labels and starts each week on Monday. Hush hides when the foreground window covers the primary display.

## Preview limits

Some protected or packaged apps may be missing or share a host icon. Pins store executable paths without launch arguments. Window previews, full system controls and automatic taskbar replacement are still pending.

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