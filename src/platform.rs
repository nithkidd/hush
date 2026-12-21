use windows::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};
use windows_numerics::Vector2;

pub const DISMISS: u32 = WM_APP + 1;
pub const TICK: u32 = WM_APP + 2;

pub struct Window(pub HWND);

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
            SetWindowPos(
                self.0,
                Some(HWND_TOPMOST),
                (area.left + area.right - w) / 2,
                area.bottom - px(12 + bottom) - h,
                w,
                h,
                SWP_NOACTIVATE,
            )?;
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
            WM_ACTIVATEAPP if w.0 == 0 => {
                let _ = PostMessageW(Some(hwnd), DISMISS, WPARAM(0), LPARAM(0));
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
