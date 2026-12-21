use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const RECHECK: u32 = WM_APP + 4;

thread_local! {
    static DESTINATION:Cell<HWND>=const { Cell::new(HWND(std::ptr::null_mut())) };
    static QUEUED:Cell<bool>=const { Cell::new(false) };
}

unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // SAFETY: out-of-context events run on the registering thread. Never dereference foreign handles.
    unsafe {
        if matches!(
            event,
            EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE | EVENT_OBJECT_DESTROY
        ) {
            if object == 0 && !DESTINATION.get().is_invalid() {
                let _ = PostMessageW(
                    Some(DESTINATION.get()),
                    crate::apps::CHANGED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            return;
        }
        if event == EVENT_OBJECT_LOCATIONCHANGE && (object != 0 || hwnd != GetForegroundWindow()) {
            return;
        }
        let target = DESTINATION.get();
        if !target.is_invalid()
            && !QUEUED.replace(true)
            && PostMessageW(Some(target), RECHECK, WPARAM(0), LPARAM(0)).is_err()
        {
            QUEUED.set(false);
        }
    }
}

pub struct Watch(Vec<HWINEVENTHOOK>);
impl Watch {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let mut watch = Self(Vec::new());
        DESTINATION.set(hwnd);
        for event in [
            EVENT_SYSTEM_FOREGROUND,
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_HIDE,
            EVENT_OBJECT_DESTROY,
        ] {
            // SAFETY: static callback, no injected code, unregistered on drop before the dock closes.
            let hook = unsafe {
                SetWinEventHook(
                    event,
                    event,
                    None,
                    Some(changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_invalid() {
                return Err(Error::from_thread());
            }
            watch.0.push(hook);
        }
        Ok(watch)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        DESTINATION.set(HWND::default());
        QUEUED.set(false);
        for hook in self.0.drain(..) {
            // SAFETY: each hook is removed on the thread that registered it.
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
    }
}

fn covers(bounds: RECT, screen: RECT) -> bool {
    bounds.left <= screen.left
        && bounds.top <= screen.top
        && bounds.right >= screen.right
        && bounds.bottom >= screen.bottom
}
pub fn fullscreen(dock: HWND) -> bool {
    QUEUED.set(false);
    // SAFETY: foreign windows may disappear. Failed queries leave the dock available.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid()
            || fg == GetShellWindow()
            || fg == GetDesktopWindow()
            || fg == dock
            || IsIconic(fg).as_bool()
        {
            return false;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut bounds = RECT::default();
        let monitor = MonitorFromWindow(dock, MONITOR_DEFAULTTOPRIMARY);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetClientRect(fg, &mut bounds).is_err()
        {
            return false;
        }
        let mut origin = POINT::default();
        if !ClientToScreen(fg, &mut origin).as_bool() {
            return false;
        }
        bounds.left += origin.x;
        bounds.right += origin.x;
        bounds.top += origin.y;
        bounds.bottom += origin.y;
        covers(bounds, info.rcMonitor)
    }
}

#[test]
fn only_covering_windows_hide_dock() {
    let screen = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    assert!(covers(screen, screen));
    assert!(!covers(
        RECT {
            bottom: 1040,
            ..screen
        },
        screen
    ));
    assert!(!covers(
        RECT {
            left: 1920,
            right: 3840,
            ..screen
        },
        screen
    ));
}
