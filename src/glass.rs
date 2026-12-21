use crate::platform::Window;
use windows::{
    Foundation::{Size, TimeSpan},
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
use windows_numerics::{Vector2, Vector3};

pub struct Graphics {
    pub compositor: Compositor,
    device: CompositionGraphicsDevice,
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
    light: SpriteVisual,
    motion: bool,
    radius: f32,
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
        let radius = size.Y.min(56. * size.X / width as f32) * 0.44;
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
        let tint = c.CreateLinearGradientBrush()?;
        tint.SetEndPoint(Vector2 { X: 0.32, Y: 1. })?;
        for (at, a, r, g, b) in [
            (0., 194, 57, 71, 86),
            (0.48, 206, 29, 35, 49),
            (1., 219, 20, 24, 37),
        ] {
            tint.ColorStops()?
                .Append(&c.CreateColorGradientStopWithOffsetAndColor(
                    at,
                    color(if backdrop { a } else { 255 }, r, g, b),
                )?)?;
        }
        let layer = |brush: CompositionBrush| -> Result<SpriteVisual> {
            let v = c.CreateSpriteVisual()?;
            v.SetSize(size)?;
            v.SetBrush(&brush)?;
            root.Children()?.InsertAtTop(&v)?;
            Ok(v)
        };
        layer(tint.cast()?)?;
        let glow = c.CreateRadialGradientBrush()?;
        for (at, a) in [(0., 88), (0.55, 42), (1., 0)] {
            glow.ColorStops()?.Append(
                &c.CreateColorGradientStopWithOffsetAndColor(at, color(a, 127, 235, 230))?,
            )?;
        }
        let light = layer(glow.cast()?)?;
        light.SetSize(Vector2 {
            X: size.Y * 2.,
            Y: size.Y * 1.5,
        })?;
        light.SetCenterPoint(Vector3 {
            X: size.Y,
            Y: size.Y * 0.75,
            Z: 0.,
        })?;
        light.SetOpacity(0.)?;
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
            light,
            motion,
            radius,
            size,
            window,
        })
    }

    pub fn follow(&self, x: f32) -> Result<()> {
        if !self.motion {
            return Ok(());
        }
        let h = self.size.Y;
        self.light.SetOffset(Vector3 {
            X: x - h,
            Y: -h * 0.35,
            Z: 0.,
        })
    }
    pub fn highlight(&self, x: Option<f32>, pressed: bool) -> Result<()> {
        let scale = if pressed { 1.32 } else { 1. };
        let opacity = if x.is_some() { 1. } else { 0. };
        if let Some(x) = x {
            self.follow(x)?;
        }
        let size = Vector3 {
            X: scale,
            Y: scale,
            Z: 1.,
        };
        if !self.motion {
            self.light.SetOffset(Vector3 {
                X: self.size.X / 2. - self.size.Y,
                Y: -self.size.Y * 0.25,
                Z: 0.,
            })?;
            return self.light.SetOpacity(opacity);
        }
        let c = self.light.Compositor()?;
        let fade = c.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(1., opacity)?;
        fade.SetDuration(TimeSpan {
            Duration: 1_400_000,
        })?;
        self.light
            .StartAnimation(&HSTRING::from("Opacity"), &fade)?;
        let pulse = c.CreateVector3KeyFrameAnimation()?;
        pulse.InsertKeyFrame(1., size)?;
        pulse.SetDuration(TimeSpan {
            Duration: 1_800_000,
        })?;
        self.light.StartAnimation(&HSTRING::from("Scale"), &pulse)
    }

    pub fn paint(
        &self,
        draw: impl FnOnce(&ID2D1DeviceContext, Vector2, Vector2) -> Result<()>,
    ) -> Result<()> {
        let surface: ICompositionDrawingSurfaceInterop = self.surface.cast()?;
        let mut offset = POINT::default();
        // SAFETY: one BeginDraw/EndDraw pair, including after a drawing failure.
        unsafe {
            let dc: ID2D1DeviceContext = surface.BeginDraw(None, &mut offset)?;
            let pos = Vector2 {
                X: offset.x as f32,
                Y: offset.y as f32,
            };
            dc.Clear(None);
            let result = (|| {
                let focused = GetFocus() == self.window.0;
                let edge = dc.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.81,
                        g: 0.95,
                        b: 1.,
                        a: if focused { 1. } else { 0.38 },
                    },
                    None,
                )?;
                let radius = self.radius;
                dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: pos.X + 0.65,
                            top: pos.Y + 0.65,
                            right: pos.X + self.size.X - 0.65,
                            bottom: pos.Y + self.size.Y - 0.65,
                        },
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &edge,
                    if focused { 3. } else { 1.3 },
                    None,
                );
                draw(&dc, pos, self.size)
            })();
            surface.EndDraw()?;
            result
        }
    }
}
