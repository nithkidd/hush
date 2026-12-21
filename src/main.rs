#![windows_subsystem = "windows"]
mod apps;
mod clock;
mod glass;
mod optics;
mod platform;
mod visibility;

use clock::Clock;
use visibility::*;

use glass::*;
use platform::*;
use windows::{
    Win32::{
        System::WinRT::*,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

fn main() -> Result<()> {
    // SAFETY: this thread owns the apartment and all windows until run returns.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let result = run(false);
        RoUninitialize();
        result
    }
}

fn run(test: bool) -> Result<()> {
    // SAFETY: the dispatcher stays on the UI thread and outlives composition.
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        })?
    };
    loop {
        match session(test) {
            Ok(true) => continue,
            Err(error) if matches!(error.code().0 as u32, 0x887A0005 | 0x887A0007 | 0x8899000C) => {
                // Retry once with a new device, never spin on persistent device loss.
                if !session(test)? {
                    break;
                }
            }
            other => return other.map(|_| ()),
        }
    }
    Ok(())
}

fn session(test: bool) -> Result<bool> {
    let graphics = Graphics::new()?;
    let dock = Panel::new(&graphics, Window::new(w!("Hush"))?, 152, 48, 0)?;
    let clock = Clock::new(dock.size.X / 152.)?;
    let mut popup = None;
    let create_popup = || Panel::new(&graphics, Window::new(w!("Today"))?, 294, 306, 58);
    let _watch = Watch::new(dock.window.0)?;
    let mut hidden = !test && fullscreen(dock.window.0);
    if !hidden {
        clock.refresh(&dock, None)?;
        if !test {
            dock.window.show(true);
        }
    }
    #[cfg(test)]
    if test {
        dock.preview(&graphics.d2d)?;
        apps::Strip::verify(&graphics, dock.window.0)?;
        queue_interactions(dock.window.0)?;
    }
    let mut strip = (!test).then(|| apps::Strip::new(dock.window.0));
    if !hidden && let Some(s) = &mut strip {
        s.foreground()?;
        s.refresh();
    }
    let mut hover = false;
    let mut pressed = false;
    let mut shortcut = Shortcut::new(&dock.window, !hidden && !test);
    // SAFETY: GetMessage initializes msg before dispatch. Input handling stays on the UI thread.
    unsafe {
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 => break,
                _ => {
                    let mut toggle = false;
                    if msg.message == DISMISS || (msg.message == WM_KEYDOWN && msg.wParam.0 == 27) {
                        popup = None;
                    }
                    if let Some(s) = &mut strip {
                        if msg.hwnd == dock.window.0 {
                            match msg.message {
                                apps::READY => {
                                    s.update(&graphics, hidden)?;
                                    continue;
                                }
                                apps::CHANGED if !hidden => {
                                    SetTimer(Some(msg.hwnd), 3, 100, None);
                                    continue;
                                }
                                WM_TIMER if msg.wParam.0 == 3 => {
                                    let _ = KillTimer(Some(msg.hwnd), 3);
                                    if !hidden {
                                        s.refresh();
                                    }
                                    continue;
                                }
                                _ => {}
                            }
                        }
                        if !hidden && s.input(&msg)? {
                            continue;
                        }
                    }
                    if msg.hwnd == dock.window.0 {
                        if msg.message == REBUILD {
                            return Ok(true);
                        }
                        if msg.message == RECHECK && !test {
                            let next = fullscreen(dock.window.0);
                            if let Some(s) = &mut strip {
                                if hidden != next {
                                    s.show(!next);
                                    if next {
                                        let _ = KillTimer(Some(dock.window.0), 3);
                                    }
                                    if !next {
                                        s.refresh();
                                    }
                                }
                                if !next {
                                    s.foreground()?;
                                }
                            }
                            if hidden != next {
                                hidden = next;
                                shortcut.enable(!hidden);
                                if hidden {
                                    popup = None;
                                    hover = false;
                                    pressed = false;
                                    dock.window.show(false);
                                    dock.highlight(None, false)?;
                                    let _ = KillTimer(Some(dock.window.0), 1);
                                } else {
                                    clock.refresh(&dock, None)?;
                                }
                                dock.window.show(!hidden);
                            }
                            continue;
                        }
                        if hidden {
                            continue;
                        }
                        #[cfg(test)]
                        if msg.message == WM_APP + 8 {
                            assert_eq!(popup.is_some(), msg.wParam.0 != 0);
                            assert_eq!(live_windows(), 1 + usize::from(popup.is_some()));
                            continue;
                        }
                        let x = msg.lParam.0 as i16 as f32;
                        match msg.message {
                            WM_MOUSEMOVE if !hover => {
                                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                    dwFlags: TME_LEAVE,
                                    hwndTrack: msg.hwnd,
                                    ..Default::default()
                                })?;
                                hover = true;
                                dock.highlight(Some(x), false)?;
                            }
                            WM_MOUSEMOVE => dock.follow(x)?,
                            WM_LBUTTONDOWN => {
                                pressed = true;
                                dock.highlight(Some(x), true)?;
                            }
                            WM_LBUTTONUP => {
                                toggle = pressed;
                                pressed = false;
                                dock.highlight(Some(x), false)?;
                            }
                            WM_HOTKEY => {
                                let _ = SetForegroundWindow(dock.window.0);
                                toggle = true;
                            }

                            WM_KEYDOWN
                                if matches!(msg.wParam.0, 13 | 32)
                                    && msg.lParam.0 & (1 << 30) == 0 =>
                            {
                                toggle = true
                            }
                            FOCUS_CHANGED => clock.refresh(&dock, popup.as_ref())?,
                            WM_TIMER if msg.wParam.0 == 2 => dock.animate()?,
                            WM_TIMER | TICK => clock.refresh(&dock, popup.as_ref())?,
                            POINTER_LEFT => {
                                pressed = false;
                                hover = false;
                                dock.highlight(None, false)?;
                            }
                            _ => {}
                        }
                    }
                    if toggle {
                        if popup.is_some() {
                            popup = None;
                        } else {
                            let panel = create_popup()?;
                            clock.refresh(&dock, Some(&panel))?;
                            if !test {
                                panel.window.show(true);
                            }
                            popup = Some(panel);
                        }
                    }
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
fn queue_interactions(hwnd: windows::Win32::Foundation::HWND) -> Result<()> {
    use windows::Win32::Foundation::*;
    // SAFETY: only post value messages to the test's own hidden surface.
    let post = |message, key| unsafe { PostMessageW(Some(hwnd), message, WPARAM(key), LPARAM(0)) };
    for _ in 0..12 {
        post(WM_LBUTTONDOWN, 0)?;
        post(WM_LBUTTONUP, 0)?;
        post(WM_APP + 8, 1)?;
        post(WM_KEYDOWN, 27)?;
        post(WM_APP + 8, 0)?;
        post(WM_KEYDOWN, 13)?;
        post(WM_APP + 8, 1)?;
        post(DISMISS, 0)?;
        post(WM_APP + 8, 0)?;
    }
    post(WM_CLOSE, 0)
}

#[cfg(test)]
#[test]
fn native_surface_smoke_test() -> Result<()> {
    // SAFETY: this test creates a private apartment and hidden window on its own thread.
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let result = run(true);
        RoUninitialize();
        result
    }
}
