#![windows_subsystem = "windows"]
mod glass;
mod platform;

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
    dock.paint(|_, _, _| Ok(()))?;
    if test {
        dock.highlight(Some(10.), true)?;
        return dock.highlight(None, false);
    }
    dock.window.show(true);
    let mut hover = false;
    // SAFETY: GetMessage initializes msg before dispatch. Input handling stays on the UI thread.
    unsafe {
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 => break,
                _ => {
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
                            WM_LBUTTONDOWN => dock.highlight(Some(x), true)?,
                            WM_LBUTTONUP => dock.highlight(Some(x), false)?,
                            0x02A3 => {
                                hover = false;
                                dock.highlight(None, false)?;
                            }
                            _ => {}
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
