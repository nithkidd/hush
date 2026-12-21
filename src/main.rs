#![windows_subsystem = "windows"]
mod clock;
mod platform;
use clock::Clock;
mod glass;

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
    let graphics = Graphics::new()?;
    let dock = Panel::new(&graphics, Window::new(w!("Hush"))?, 196, 56, 0)?;
    let clock = Clock::new(dock.size.X / 196.)?;
    let mut popup = None;
    let create_popup = || Panel::new(&graphics, Window::new(w!("Today"))?, 294, 306, 66);
    clock.refresh(&dock, None)?;
    if test {
        let calendar = create_popup()?;
        clock.refresh(&dock, Some(&calendar))?;
        dock.highlight(Some(10.), true)?;
        return dock.highlight(None, false);
    }
    dock.window.show(true);
    let mut hover = false;
    let mut pressed = false;
    // SAFETY: this optional shortcut belongs to the dock and is released with it.
    let _shortcut = unsafe {
        RegisterHotKey(
            Some(dock.window.0),
            1,
            MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
            u32::from(b'H'),
        )
    };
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
                    if msg.hwnd == dock.window.0 {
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
                            WM_TIMER | TICK => clock.refresh(&dock, popup.as_ref())?,
                            0x02A3 => {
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
                            panel.window.show(true);
                            popup = Some(panel);
                        }
                    }
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    Ok(())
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
