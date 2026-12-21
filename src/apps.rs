use crate::glass::{Graphics, Panel};
use crate::platform::Window;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc::*},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Dwm::*,
            Imaging::*,
        },
        System::{Com::*, Threading::*},
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};
use windows_numerics::Vector2;

pub const READY: u32 = WM_APP + 11;
pub const CHANGED: u32 = WM_APP + 12;
const STEP: i32 = 52;
#[derive(Clone)]
struct Icon {
    size: Vector2,
    bytes: Vec<u8>,
}
struct App {
    path: String,
    windows: Vec<isize>,
    pinned: bool,
    icon: Option<Arc<Icon>>,
}
impl App {
    fn new(path: String, pinned: bool) -> Self {
        Self {
            path,
            windows: vec![],
            pinned,
            icon: None,
        }
    }
}

fn executable(hwnd: HWND) -> Option<String> {
    // SAFETY: close the process handle even when the process exits during the query.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 1024];
        let mut n = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut n,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        String::from_utf16(&path[..n as usize]).ok()
    }
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: EnumWindows is synchronous. Its user data points to the worker's local vector.
    unsafe {
        let style = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        if !IsWindowVisible(hwnd).as_bool()
            || hwnd == GetShellWindow()
            || style.contains(WS_EX_TOOLWINDOW)
            || (!style.contains(WS_EX_APPWINDOW) && GetWindow(hwnd, GW_OWNER).is_ok())
            || GetWindowTextLengthW(hwnd) == 0
        {
            return BOOL(1);
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        if cloaked == 0
            && let Some(path) = executable(hwnd)
        {
            let apps = &mut *(data.0 as *mut Vec<App>);
            let idx = apps
                .iter()
                .position(|app| app.path.eq_ignore_ascii_case(&path))
                .unwrap_or_else(|| {
                    apps.push(App::new(path, false));
                    apps.len() - 1
                });
            apps[idx].windows.push(hwnd.0 as isize);
        }
    }
    BOOL(1)
}

fn icon(factory: &IWICImagingFactory, path: &str) -> Result<Icon> {
    // SAFETY: the shell returns an owned icon. WIC copies it before destruction.
    unsafe {
        let mut info = SHFILEINFOW::default();
        if SHGetFileInfoW(
            &HSTRING::from(path),
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        ) == 0
        {
            return Err(Error::from(E_FAIL));
        }
        let image = factory.CreateBitmapFromHICON(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &image?)?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > 256 || h > 256 {
            return Err(Error::from(E_FAIL));
        }
        let mut bytes = vec![0; (4 * w * h) as usize];
        source.CopyPixels(std::ptr::null(), 4 * w, &mut bytes)?;
        Ok(Icon {
            size: Vector2 {
                X: w as f32,
                Y: h as f32,
            },
            bytes,
        })
    }
}

fn file() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Hush")
            .join("pins.toml"),
    )
}
fn read_pins() -> Vec<String> {
    let load = || {
        let data = std::fs::read_to_string(file()?)
            .ok()?
            .parse::<toml::Table>()
            .ok()?;
        if data.get("version")?.as_integer() != Some(1) {
            return None;
        }
        Some(
            data.get("apps")?
                .as_array()?
                .iter()
                .filter_map(|v| v.as_str())
                .filter(|path| {
                    std::path::Path::new(path).is_absolute()
                        && path.to_ascii_lowercase().ends_with(".exe")
                })
                .take(64)
                .map(String::from)
                .collect(),
        )
    };
    load().unwrap_or_default()
}
fn save(pins: &[String]) -> std::io::Result<()> {
    let path = file().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let mut data = toml::Table::new();
    data.insert("version".into(), 1.into());
    data.insert(
        "apps".into(),
        toml::Value::Array(pins.iter().cloned().map(Into::into).collect()),
    );
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data.to_string())?;
    std::fs::rename(tmp, path)
}

enum Work {
    Refresh,
    Pin(String),
    Launch(String),
}
fn worker(target: isize, requests: Receiver<Work>, results: SyncSender<Vec<App>>) {
    // SAFETY: this worker owns the apartment, and no COM objects cross thread boundaries.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return;
        }
        let factory: Result<IWICImagingFactory> =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER);
        let mut pins = read_pins();
        let mut cache = HashMap::new();
        let mut order = Vec::new();
        for request in requests {
            match request {
                Work::Pin(path) => {
                    let mut next = pins.clone();
                    if let Some(idx) = next.iter().position(|x| *x == path) {
                        next.remove(idx);
                    } else if next.len() < 64 {
                        next.push(path);
                    }
                    if save(&next).is_ok() {
                        pins = next;
                    }
                }
                Work::Launch(path) => {
                    if pins.contains(&path) {
                        ShellExecuteW(
                            None,
                            w!("open"),
                            &HSTRING::from(path),
                            None,
                            None,
                            SW_SHOWNORMAL,
                        );
                    }
                    continue;
                }
                Work::Refresh => {}
            }
            let mut apps: Vec<App> = pins.iter().cloned().map(|p| App::new(p, true)).collect();
            let _ = EnumWindows(Some(collect), LPARAM((&raw mut apps) as isize));
            apps[pins.len()..].sort_by_key(|a| {
                order
                    .iter()
                    .position(|p| p == &a.path)
                    .unwrap_or(usize::MAX)
            });
            order = apps.iter().map(|a| a.path.clone()).collect();
            cache.retain(|k, _| order.contains(k));
            for app in &mut apps {
                if let Ok(factory) = &factory {
                    if cache.len() >= 128 && !cache.contains_key(&app.path) {
                        continue;
                    }
                    app.icon = cache
                        .entry(app.path.clone())
                        .or_insert_with(|| icon(factory, &app.path).ok().map(Arc::new))
                        .clone();
                }
            }
            if results.send(apps).is_err() {
                break;
            }
            if PostMessageW(Some(HWND(target as *mut _)), READY, WPARAM(0), LPARAM(0)).is_err() {
                break;
            }
        }
        drop(factory);
        CoUninitialize();
    }
}

pub struct Strip {
    requests: SyncSender<Work>,
    results: Receiver<Vec<App>>,
    apps: Vec<App>,
    panel: Option<Panel>,
    start: usize,
    capacity: usize,
    tracking: bool,
    active: HWND,
}

impl Strip {
    pub fn new(target: HWND) -> Self {
        let (requests, rx) = sync_channel(4);
        let (tx, results) = sync_channel(1);
        let id = target.0 as isize;
        std::thread::spawn(move || worker(id, rx, tx));
        Self {
            requests,
            results,
            apps: vec![],
            panel: None,
            start: 0,
            capacity: 0,
            tracking: false,
            active: HWND::default(),
        }
    }
    pub fn refresh(&self) {
        let _ = self.requests.try_send(Work::Refresh);
    }
    pub fn show(&mut self, visible: bool) {
        if !visible {
            self.tracking = false;
        }
        if let Some(p) = &self.panel {
            p.window.show(visible);
            if !visible {
                let _ = p.highlight(None, false);
            }
        }
    }
    pub fn update(&mut self, g: &Graphics, hidden: bool) -> Result<()> {
        let Ok(apps) = self.results.try_recv() else {
            return Ok(());
        };
        if !hidden
            && self.panel.is_some()
            && self.apps.len() == apps.len()
            && self
                .apps
                .iter()
                .zip(&apps)
                .all(|(a, b)| a.path == b.path && a.pinned == b.pinned && a.windows == b.windows)
        {
            return Ok(());
        }
        self.apps = apps;
        if hidden || self.apps.is_empty() {
            self.panel = None;
            return Ok(());
        }
        // SAFETY: query the primary display's usable width in logical pixels.
        let available = unsafe { GetSystemMetrics(SM_CXSCREEN) * 96 / GetDpiForSystem() as i32 };
        self.capacity = (((available - 364) / STEP).max(1) as usize).min(self.apps.len());
        self.start = self.start.min(self.apps.len() - self.capacity);
        let width = STEP * self.capacity as i32 + 16;
        if self.panel.as_ref().is_none_or(|p| p.width != width) {
            self.panel = Some(Panel::new(g, Window::new(w!("Hush apps"))?, width, 56, 0)?);
            self.tracking = false;
        }
        self.draw()?;
        self.show(!cfg!(test));
        Ok(())
    }
    fn draw(&self) -> Result<()> {
        let Some(panel) = &self.panel else {
            return Ok(());
        };
        panel.paint(|dc, pos, size| {
            let scale = size.Y / 56.;
            // SAFETY: icons contain bounded, premultiplied pixels copied by the worker.
            unsafe {
                let white = dc.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.,
                        g: 1.,
                        b: 1.,
                        a: 0.92,
                    },
                    None,
                )?;
                let blue = dc.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.04,
                        g: 0.52,
                        b: 1.,
                        a: 1.,
                    },
                    None,
                )?;
                for (i, app) in self
                    .apps
                    .iter()
                    .skip(self.start)
                    .take(self.capacity)
                    .enumerate()
                {
                    let x = pos.X + (34. + STEP as f32 * i as f32) * scale;
                    let y = pos.Y + 26. * scale;
                    let active = app.windows.contains(&(self.active.0 as isize));
                    let r = 16. * scale;
                    if let Some(icon) = &app.icon {
                        let image = crate::optics::bitmap(
                            dc,
                            icon.size,
                            D2D1_BITMAP_OPTIONS_NONE,
                            Some(&icon.bytes),
                        )?;
                        dc.DrawBitmap(
                            &image,
                            Some(&D2D_RECT_F {
                                left: x - r,
                                right: x + r,
                                top: y - r,
                                bottom: y + r,
                            }),
                            1.,
                            D2D1_INTERPOLATION_MODE_LINEAR,
                            None,
                            None,
                        );
                    } else {
                        dc.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: x, Y: y },
                                radiusX: r * 0.68,
                                radiusY: r * 0.68,
                            },
                            &white,
                            2. * scale,
                            None,
                        );
                    }
                    if !app.windows.is_empty() {
                        let w = if active { 7. } else { 2. } * scale;
                        let cy = pos.Y + 48. * scale;
                        dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: x - w,
                                    right: x + w,
                                    top: cy - 1.7 * scale,
                                    bottom: cy + 1.7 * scale,
                                },
                                radiusX: 2. * scale,
                                radiusY: 2. * scale,
                            },
                            if active { &blue } else { &white },
                        );
                    }
                }
            }
            Ok(())
        })
    }
    #[cfg(test)]
    pub fn verify(g: &Graphics, target: HWND) -> Result<()> {
        let mut strip = Self::new(target);
        strip.refresh();
        let snapshot = strip
            .results
            .recv_timeout(std::time::Duration::from_secs(15))
            .expect("worker failed to publish");
        assert!(snapshot.iter().all(|a| a.pinned || !a.windows.is_empty()));
        let (tx, rx) = sync_channel(1);
        strip.results = rx;
        for n in [1, 5, 2, 0] {
            let sample = Arc::new(Icon {
                size: Vector2 { X: 32., Y: 32. },
                bytes: vec![255; 4096],
            });
            let apps = (0..n)
                .map(|i| App {
                    path: i.to_string(),
                    windows: vec![1],
                    pinned: false,
                    icon: Some(sample.clone()),
                })
                .collect();
            assert!(tx.send(apps).is_ok());
            strip.update(g, false)?;
            assert_eq!(strip.panel.is_some(), n > 0);
            if let Some(panel) = &strip.panel {
                assert_eq!(panel.width, STEP * strip.capacity as i32 + 16);
                panel.follow(4.)?;
                panel.highlight(Some(12.), true)?;
                panel.animate()?;
            }
        }
        Ok(())
    }

    pub fn foreground(&mut self) -> Result<()> {
        // SAFETY: only compare this handle against the current snapshot.
        let current = unsafe { GetForegroundWindow() };
        if self.active != current {
            self.active = current;
            self.draw()?;
        }
        Ok(())
    }

    pub fn input(&mut self, msg: &MSG) -> Result<bool> {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let Some(p) = &self.panel else {
            return Ok(false);
        };
        if p.window.0 != msg.hwnd {
            return Ok(false);
        }
        let x = msg.lParam.0 as i16 as f32;
        let slot = ((x * 56. / p.size.Y - 8.) / STEP as f32).floor();
        let app = if slot >= 0. && slot < self.capacity as f32 {
            self.apps.get(self.start + slot as usize)
        } else {
            None
        };
        // SAFETY: native inputs are handled on the owning thread and window handles are revalidated.
        unsafe {
            match msg.message {
                WM_MOUSEMOVE if !self.tracking => {
                    self.tracking = true;
                    TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: msg.hwnd,
                        ..Default::default()
                    })?;
                    p.highlight(Some(x), false)?;
                }
                WM_MOUSEMOVE => p.follow(x)?,
                WM_LBUTTONDOWN => p.highlight(Some(x), true)?,
                WM_LBUTTONUP => {
                    p.highlight(Some(x), false)?;
                    if let Some(app) = app {
                        let current = GetForegroundWindow();
                        let chosen = app
                            .windows
                            .iter()
                            .find(|id| **id != current.0 as isize)
                            .or(app.windows.first());
                        if let Some(&id) = chosen {
                            let hwnd = HWND(id as *mut _);
                            if executable(hwnd).as_ref() != Some(&app.path) {
                                self.refresh();
                                return Ok(true);
                            }
                            if current == hwnd {
                                let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
                            } else {
                                if IsIconic(hwnd).as_bool() {
                                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                                }
                                let _ = SetForegroundWindow(hwnd);
                            }
                        } else if app.pinned {
                            let _ = self.requests.try_send(Work::Launch(app.path.clone()));
                        }
                    }
                }
                WM_RBUTTONUP => {
                    if let Some(app) = app {
                        let menu = CreatePopupMenu()?;
                        let name = std::path::Path::new(&app.path)
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy();
                        let verb = if app.pinned { "Unpin" } else { "Pin" };
                        let label = HSTRING::from(format!("{verb} {}", name.replace('&', "&&")));
                        if AppendMenuW(menu, MF_STRING, 1, &label).is_ok() {
                            let _ = SetForegroundWindow(msg.hwnd);
                            if TrackPopupMenu(
                                menu,
                                TPM_RETURNCMD | TPM_NONOTIFY,
                                msg.pt.x,
                                msg.pt.y,
                                None,
                                msg.hwnd,
                                None,
                            )
                            .0 == 1
                            {
                                let _ = self.requests.try_send(Work::Pin(app.path.clone()));
                            }
                        }
                        let _ = DestroyMenu(menu);
                    }
                }
                WM_MOUSEWHEEL => {
                    let delta = (msg.wParam.0 >> 16) as i16;
                    self.start = if delta < 0 {
                        (self.start + 1).min(self.apps.len() - self.capacity)
                    } else {
                        self.start.saturating_sub(1)
                    };
                    self.draw()?;
                }
                crate::platform::POINTER_LEFT => {
                    self.tracking = false;
                    p.highlight(None, false)?;
                }
                WM_TIMER if msg.wParam.0 == 2 => p.animate()?,
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}
