use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};
use windows_numerics::Vector2;

pub const FOCUS_CHANGED: u32 = WM_APP + 5;
pub const POINTER_LEFT: u32 = 0x02A3;
pub const REBUILD: u32 = WM_APP + 3;
pub const DISMISS: u32 = WM_APP + 1;
pub const TICK: u32 = WM_APP + 2;

pub struct Window(pub HWND);

#[cfg(test)]
thread_local! {static LIVE:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};}
#[cfg(test)]
pub fn live_windows() -> usize {
    LIVE.get()
}

pub struct Shortcut<'a> {
    window: &'a Window,
    registered: bool,
}
impl<'a> Shortcut<'a> {
    pub fn new(window: &'a Window, enabled: bool) -> Self {
        let mut key = Self {
            window,
            registered: false,
        };
        key.enable(enabled);
        key
    }
    pub fn enable(&mut self, enabled: bool) {
        // SAFETY: the borrowed dock lives longer than the shortcut. Conflicts leave pointer access intact.
        unsafe {
            if enabled && !self.registered {
                self.registered = RegisterHotKey(
                    Some(self.window.0),
                    1,
                    MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                    u32::from(b'H'),
                )
                .is_ok();
            } else if !enabled && self.registered {
                let _ = UnregisterHotKey(Some(self.window.0), 1);
                self.registered = false;
            }
        }
    }
}
impl Drop for Shortcut<'_> {
    fn drop(&mut self) {
        self.enable(false);
    }
}

impl Window {
    pub fn new(title: PCWSTR) -> Result<Self> {
        // SAFETY: the class has a static name and callback, and no borrowed window data.
        unsafe {
            let class = WNDCLASSW {
                hInstance: GetModuleHandleW(None)?.into(),
                lpszClassName: w!("Hush.Surface"),
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(Error::from_thread());
            }
            Ok(Self(CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                class.lpszClassName,
                title,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(class.hInstance),
                None,
            )?))
        }
    }

    pub fn place(&self, width: i32, height: i32, bottom: i32) -> Result<Vector2> {
        // SAFETY: the system writes one RECT to the supplied buffer.
        unsafe {
            let mut area = RECT::default();
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&raw mut area).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )?;
            let dpi = GetDpiForWindow(self.0) as i32;
            let px = |n: i32| (n * dpi + 48) / 96;
            let (w, h) = (px(width), px(height));
            if height == 56 {
                let flags = GetWindowLongW(self.0, GWL_EXSTYLE);
                SetWindowLongW(self.0, GWL_EXSTYLE, flags | WS_EX_NOACTIVATE.0 as i32);
            }
            SetWindowPos(
                self.0,
                Some(HWND_TOPMOST),
                if height == 56 {
                    (area.left + area.right - w) / 2
                } else {
                    area.right - w - px(16)
                },
                area.bottom - px(12 + bottom) - h,
                w,
                h,
                SWP_NOACTIVATE,
            )?;
            // A successful call transfers region ownership to the window.
            let diameter = px(56);
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, diameter, diameter);
            if !region.is_invalid() && SetWindowRgn(self.0, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
            }
            Ok(Vector2 {
                X: w as f32,
                Y: h as f32,
            })
        }
    }

    pub fn show(&self, visible: bool) {
        // SAFETY: only called on the owning thread.
        unsafe {
            let _ = ShowWindow(self.0, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: unique owner on the window thread.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: messages are forwarded unchanged to the default window procedure.
    unsafe {
        match msg {
            #[cfg(test)]
            WM_CREATE => {
                LIVE.set(LIVE.get() + 1);
                LRESULT(0)
            }
            #[cfg(test)]
            WM_DESTROY => {
                LIVE.set(LIVE.get() - 1);
                LRESULT(0)
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let _ = PostMessageW(Some(hwnd), FOCUS_CHANGED, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            WM_MOUSEACTIVATE
                if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 =>
            {
                LRESULT(MA_NOACTIVATE as isize)
            }
            WM_ACTIVATEAPP if w.0 == 0 => {
                let _ = PostMessageW(Some(hwnd), DISMISS, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                let _ = PostMessageW(Some(hwnd), REBUILD, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            WM_TIMECHANGE | WM_POWERBROADCAST => {
                let _ = PostMessageW(Some(hwnd), TICK, WPARAM(0), LPARAM(0));
                LRESULT(1)
            }
            WM_CLOSE => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
