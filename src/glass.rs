use crate::{optics::Optics, platform::Window};
use std::{cell::Cell, time::Instant};
use windows::{
    Foundation::Size,
    Graphics::DirectX::*,
    UI::{Color, Composition::*},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            Dwm::*,
            Dxgi::IDXGIDevice,
        },
        System::{Registry::*, WinRT::Composition::*},
        UI::{Accessibility::*, Input::KeyboardAndMouse::GetFocus, WindowsAndMessaging::*},
    },
    core::*,
};
use windows_numerics::Vector2;

pub struct Graphics {
    pub compositor: Compositor,
    device: CompositionGraphicsDevice,
    pub d2d: ID2D1Device,
}
impl Graphics {
    pub fn new() -> Result<Self> {
        let compositor = Compositor::new()?;
        let interop: ICompositorInterop = compositor.cast()?;
        // SAFETY: the returned graphics objects own their device references. All drawing is on the UI thread.
        unsafe {
            let mut device = None;
            let mut create = |driver| {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )
            };
            create(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create(D3D_DRIVER_TYPE_WARP))?;
            let dxgi: IDXGIDevice = device.ok_or_else(|| Error::from(E_FAIL))?.cast()?;
            let d2d = D2D1CreateDevice(&dxgi, None)?;
            Ok(Self {
                compositor,
                device: interop.CreateGraphicsDevice(&d2d)?,
                d2d,
            })
        }
    }
}

fn color(a: u8, r: u8, g: u8, b: u8) -> Color {
    Color {
        A: a,
        R: r,
        G: g,
        B: b,
    }
}
fn preferences() -> (bool, bool) {
    let mut high = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let mut motion = BOOL(0);
    let mut transparency = 1u32;
    let mut bytes = 4;
    // SAFETY: each buffer is sized for the corresponding setting.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            high.cbSize,
            Some((&raw mut high).cast()),
            Default::default(),
        );
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut motion).cast()),
            Default::default(),
        );
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut transparency).cast()),
            Some(&mut bytes),
        );
    }
    let contrast = high.dwFlags.contains(HCF_HIGHCONTRASTON);
    (
        transparency != 0 && !contrast,
        motion.as_bool() && !contrast,
    )
}

pub struct Panel {
    _target: Desktop::DesktopWindowTarget,
    surface: CompositionDrawingSurface,
    optics: Optics,
    lens: Cell<(f32, f32, f32, Instant)>,
    motion: bool,
    radius: f32,
    pub width: i32,
    pub size: Vector2,
    pub window: Window,
}

impl Panel {
    pub fn new(g: &Graphics, window: Window, width: i32, height: i32, bottom: i32) -> Result<Self> {
        let c = &g.compositor;
        let desktop: ICompositorDesktopInterop = c.cast()?;
        // SAFETY: target is retained for the window lifetime and dropped first.
        let target = unsafe { desktop.CreateDesktopWindowTarget(window.0, false)? };
        let size = window.place(width, height, bottom)?;
        let root = c.CreateSpriteVisual()?;
        root.SetSize(size)?;
        let shape = c.CreateRoundedRectangleGeometry()?;
        shape.SetSize(size)?;
        let radius = size.Y.min(56. * size.X / width as f32) * 0.5;
        shape.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        })?;
        root.SetClip(&c.CreateGeometricClipWithGeometry(&shape)?)?;
        let (glass, motion) = preferences();
        let enabled = BOOL(1);
        // SAFETY: the attribute consumes a BOOL synchronously.
        let backdrop = glass
            && unsafe {
                DwmSetWindowAttribute(
                    window.0,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    (&raw const enabled).cast(),
                    size_of::<BOOL>() as u32,
                )
            }
            .is_ok()
            && c.CreateHostBackdropBrush()
                .and_then(|b| root.SetBrush(&b))
                .is_ok();
        // Keep the native backdrop visible. A flat neutral veil maintains contrast on light surfaces.
        let tint = c.CreateColorBrushWithColor(if !glass {
            color(255, 21, 23, 27)
        } else {
            color(if backdrop { 76 } else { 101 }, 18, 21, 26)
        })?;
        let layer = |brush: CompositionBrush| -> Result<SpriteVisual> {
            let v = c.CreateSpriteVisual()?;
            v.SetSize(size)?;
            v.SetBrush(&brush)?;
            root.Children()?.InsertAtTop(&v)?;
            Ok(v)
        };
        layer(tint.cast()?)?;
        let optics = Optics::new(
            &g.d2d,
            size,
            size.X / width as f32,
            glass && motion && bottom == 0,
        )?;
        let surface = g.device.CreateDrawingSurface(
            Size {
                Width: size.X,
                Height: size.Y,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        layer(c.CreateSurfaceBrushWithSurface(&surface)?.cast()?)?;
        target.SetRoot(&root)?;
        Ok(Self {
            _target: target,
            surface,
            optics,
            lens: Cell::new((size.X * 0.5, 0., 0., Instant::now())),
            motion,
            radius,
            width,
            size,
            window,
        })
    }

    #[cfg(test)]
    pub fn preview(&self, device: &ID2D1Device) -> Result<()> {
        self.optics.preview(device)
    }
    pub fn follow(&self, x: f32) -> Result<()> {
        if !self.motion {
            return Ok(());
        }
        let (_, amount, target, time) = self.lens.get();
        self.lens.set((x, amount, target, time));
        self.present()
    }
    pub fn highlight(&self, x: Option<f32>, pressed: bool) -> Result<()> {
        if !self.motion {
            return Ok(());
        }
        let (last, amount, _, _) = self.lens.get();
        let target = if x.is_none() {
            0.
        } else if pressed {
            1.12
        } else {
            0.68
        };
        self.lens
            .set((x.unwrap_or(last), amount, target, Instant::now()));
        // SAFETY: the UI window owns this short-lived animation timer.
        unsafe {
            if x.is_none() && !IsWindowVisible(self.window.0).as_bool()
                || SetTimer(Some(self.window.0), 2, 10, None) == 0
            {
                self.lens.set((last, target, target, Instant::now()));
                let _ = KillTimer(Some(self.window.0), 2);
                return self.present();
            }
        }
        Ok(())
    }
    pub fn animate(&self) -> Result<()> {
        let (x, amount, target, last) = self.lens.get();
        let now = Instant::now();
        let mut value =
            target + (amount - target) * (-now.duration_since(last).as_secs_f32() * 27.).exp();
        if (value - target).abs() < 0.012 {
            value = target;
            // SAFETY: animation work stops as soon as the surface settles.
            unsafe {
                let _ = KillTimer(Some(self.window.0), 2);
            }
        }
        self.lens.set((x, value, target, now));
        self.present()
    }

    pub fn paint(
        &self,
        draw: impl FnOnce(&ID2D1DeviceContext, Vector2, Vector2) -> Result<()>,
    ) -> Result<()> {
        self.optics.update(draw)?;
        self.present()
    }
    fn present(&self) -> Result<()> {
        let surface: ICompositionDrawingSurfaceInterop = self.surface.cast()?;
        let mut offset = POINT::default();
        // SAFETY: end the same surface draw even if an effect fails.
        unsafe {
            let dc: ID2D1DeviceContext = surface.BeginDraw(None, &mut offset)?;
            let pos = Vector2 {
                X: offset.x as f32,
                Y: offset.y as f32,
            };
            dc.Clear(None);
            let (x, value, _, _) = self.lens.get();
            let result = (|| {
                self.optics.render(&dc, pos, x, value)?;
                if GetFocus() == self.window.0 {
                    let edge = dc.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.,
                            g: 1.,
                            b: 1.,
                            a: 0.75,
                        },
                        None,
                    )?;
                    dc.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: pos.X + 2.,
                                top: pos.Y + 2.,
                                right: pos.X + self.size.X - 2.,
                                bottom: pos.Y + self.size.Y - 2.,
                            },
                            radiusX: self.radius - 2.,
                            radiusY: self.radius - 2.,
                        },
                        &edge,
                        1.,
                        None,
                    );
                }
                Ok(())
            })();
            surface.EndDraw()?;
            result
        }
    }
}
