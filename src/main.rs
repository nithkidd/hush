#![windows_subsystem = "windows"]

mod platform;
use platform::*;
use windows::{
    UI::{Color, Composition::Compositor},
    Win32::{
        System::WinRT::{Composition::ICompositorDesktopInterop, *},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};
use windows_numerics::Vector2;

fn main() -> Result<()> {
    // SAFETY: this thread owns the apartment and all windows until run returns.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let result = run();
        RoUninitialize();
        result
    }
}

fn run() -> Result<()> {
    // SAFETY: the dispatcher stays on the UI thread and outlives composition.
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        })?
    };
    let window = Window::new(w!("Hush"))?;
    let compositor = Compositor::new()?;
    let desktop: ICompositorDesktopInterop = compositor.cast()?;
    // SAFETY: the target is released before its window.
    let target = unsafe { desktop.CreateDesktopWindowTarget(window.0, false)? };
    let root = compositor.CreateSpriteVisual()?;
    let size = window.place(196, 56, 0)?;
    root.SetSize(size)?;
    let shape = compositor.CreateRoundedRectangleGeometry()?;
    shape.SetSize(size)?;
    shape.SetCornerRadius(Vector2 {
        X: size.Y * 0.44,
        Y: size.Y * 0.44,
    })?;
    root.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
    root.SetBrush(&compositor.CreateColorBrushWithColor(Color {
        A: 226,
        R: 25,
        G: 29,
        B: 39,
    })?)?;
    target.SetRoot(&root)?;
    window.show(true);
    // SAFETY: GetMessage initializes msg before dispatch. No shared mutable state in callbacks.
    unsafe {
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 => break,
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    Ok(())
}
