//! Cached optical surfaces. Only the clock's own ink is connected to the displacement effect.
use windows::{
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    core::*,
};
use windows_numerics::Vector2;

pub(crate) fn bitmap(
    dc: &ID2D1DeviceContext,
    size: Vector2,
    flags: D2D1_BITMAP_OPTIONS,
    data: Option<&[u8]>,
) -> Result<ID2D1Bitmap1> {
    let (width, height) = (size.X as u32, size.Y as u32);
    if let Some(bytes) = data {
        assert_eq!(bytes.len(), (width * height * 4) as usize);
    }
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.,
        dpiY: 96.,
        bitmapOptions: flags,
        ..Default::default()
    };
    // SAFETY: the optional tightly packed pixel slice is validated and copied synchronously.
    unsafe {
        dc.CreateBitmap(
            D2D_SIZE_U { width, height },
            data.map(|d| d.as_ptr().cast()),
            width * 4,
            &props,
        )
    }
}

fn profile(x: f32, y: f32, w: f32, h: f32, r: f32) -> (f32, f32, f32) {
    let dx = x.abs() - w * 0.5 + r;
    let dy = y.abs() - h * 0.5 + r;
    let u = dx.max(0.);
    let v = dy.max(0.);
    let length = (u * u + v * v).sqrt();
    let d = r - length - dx.max(dy).min(0.);
    if length > 0. {
        (d, x.signum() * u / length, y.signum() * v / length)
    } else if dx > dy {
        (d, x.signum(), 0.)
    } else {
        (d, 0., y.signum())
    }
}

fn optics(size: Vector2, scale: f32, lens: bool) -> (Vec<u8>, Vec<u8>) {
    let (w, h) = (size.X / scale, size.Y / scale);
    let mut rim = Vec::with_capacity((size.X * size.Y * 4.) as usize);
    let mut map = Vec::with_capacity(if lens { rim.capacity() } else { 0 });
    for j in 0..size.Y as usize {
        for i in 0..size.X as usize {
            let x = (i as f32 + 0.5) / scale - w * 0.5;
            let y = (j as f32 + 0.5) / scale - h * 0.5;
            let (d, nx, ny) = profile(x, y, w, h, (h * 0.5).min(28.));
            let inside = (d * scale + 0.5).clamp(0., 1.);
            // Opposing arcs follow the surface normal, with a thin dark occlusion line
            // and a second internal reflection just inside the curved perimeter.
            let incidence = (nx * 0.59 + ny * 0.81).abs();
            let spec = incidence.powi(6);
            let line = |center: f32, width: f32| (1. - ((d - center) / width).abs()).max(0.);
            let glint = line(0.78, 0.92) * (0.19 + 0.78 * spec) + line(3.1, 2.3) * spec * 0.26;
            let shade =
                line(1.85, 1.2) * (0.32 - 0.19 * spec) + line(5.2, 4.1) * (1. - incidence) * 0.12;
            let alpha = (glint + shade + if lens { 0.055 } else { 0. }).min(1.) * inside;
            let white = (glint + if lens { 0.055 } else { 0. }) * inside;
            let channel = |val: f32| (val.min(alpha) * 255.).round() as u8;
            rim.extend([
                channel(white + 0.07 * spec * line(2.8, 1.6)),
                channel(white),
                channel(white * 0.98),
                channel(alpha),
            ]);
            if lens {
                // Fade to identity at the silhouette. The shoulder bends light more than the center.
                let edge = (d / 5.).clamp(0., 1.);
                let bend = 3.6 * edge * (1. - d / 14.).clamp(0., 1.);
                let encode = |offset: f32| (128. + offset * 16.).round() as u8;
                map.extend([
                    0,
                    encode(-y * 0.09 * edge - ny * bend),
                    encode(-x * 0.07 * edge - nx * bend),
                    255,
                ]);
            }
        }
    }
    (rim, map)
}

struct Lens {
    rim: ID2D1Bitmap1,
    field: ID2D1Bitmap1,
    map: ID2D1Bitmap1,
    effect: ID2D1Effect,
}

pub struct Optics {
    dc: ID2D1DeviceContext,
    ink: ID2D1Bitmap1,
    shadow: ID2D1Effect,
    rim: ID2D1Bitmap1,
    lens: Option<Lens>,
    size: Vector2,
}

impl Optics {
    pub fn new(device: &ID2D1Device, size: Vector2, scale: f32, interactive: bool) -> Result<Self> {
        // SAFETY: effects, bitmaps and the context share one device and UI thread.
        unsafe {
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let ink = bitmap(&dc, size, D2D1_BITMAP_OPTIONS_TARGET, None)?;
            let (reflection, _) = optics(size, scale, false);
            let rim = bitmap(&dc, size, D2D1_BITMAP_OPTIONS_NONE, Some(&reflection))?;
            let shadow = dc.CreateEffect(&CLSID_D2D1Shadow)?;
            shadow.SetValue(0, D2D1_PROPERTY_TYPE_FLOAT, &(1.6 * scale).to_ne_bytes())?;
            shadow.SetInput(0, &ink, true);
            let lens = if interactive {
                let extent = Vector2 {
                    X: (106. * scale).round(),
                    Y: (50. * scale).round(),
                };
                let (edge, field) = optics(extent, scale, true);
                let map = bitmap(&dc, size, D2D1_BITMAP_OPTIONS_TARGET, None)?;
                let effect = dc.CreateEffect(&CLSID_D2D1DisplacementMap)?;
                effect.SetValue(0, D2D1_PROPERTY_TYPE_FLOAT, &(16. * scale).to_ne_bytes())?;
                effect.SetValue(
                    1,
                    D2D1_PROPERTY_TYPE_ENUM,
                    &D2D1_CHANNEL_SELECTOR_R.0.to_ne_bytes(),
                )?;
                effect.SetValue(
                    2,
                    D2D1_PROPERTY_TYPE_ENUM,
                    &D2D1_CHANNEL_SELECTOR_G.0.to_ne_bytes(),
                )?;
                effect.SetInput(0, &ink, true);
                effect.SetInput(1, &map, true);
                Some(Lens {
                    rim: bitmap(&dc, extent, D2D1_BITMAP_OPTIONS_NONE, Some(&edge))?,
                    field: bitmap(&dc, extent, D2D1_BITMAP_OPTIONS_NONE, Some(&field))?,
                    map,
                    effect,
                })
            } else {
                None
            };
            Ok(Self {
                dc,
                ink,
                shadow,
                rim,
                lens,
                size,
            })
        }
    }

    pub fn update(
        &self,
        draw: impl FnOnce(&ID2D1DeviceContext, Vector2, Vector2) -> Result<()>,
    ) -> Result<()> {
        // SAFETY: the bitmap is detached before it is read by either effect.
        unsafe {
            self.dc.SetTarget(&self.ink);
            self.dc.BeginDraw();
            self.dc.Clear(None);
            let result = draw(&self.dc, Vector2::default(), self.size);
            let end = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            end?;
            self.shadow.SetInput(0, &self.ink, true);
            result
        }
    }

    pub fn render(&self, dc: &ID2D1DeviceContext, pos: Vector2, x: f32, amount: f32) -> Result<()> {
        let rect = |p: Vector2| D2D_RECT_F {
            left: p.X,
            top: p.Y,
            right: p.X + self.size.X,
            bottom: p.Y + self.size.Y,
        };
        // SAFETY: the field is drawn into a separate target, never sampled while bound for writes.
        unsafe {
            let blit = |ctx: &ID2D1DeviceContext, b: &ID2D1Bitmap1, r: D2D_RECT_F, a: f32| {
                ctx.DrawBitmap(b, Some(&r), a, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
            };
            let mut image: ID2D1Image = self.ink.cast()?;
            let mut overlay = None;
            if let Some(lens) = &self.lens
                && amount > 0.001
            {
                let h = self.size.Y * (0.74 + 0.18 * amount);
                let w = (h * 2.12).min(self.size.X - 5.);
                let center = x.clamp(w / 2. + 2., self.size.X - w / 2. - 2.);
                let left = center - w / 2.;
                let top = (self.size.Y - h) * 0.5;
                let bounds = |p: Vector2| D2D_RECT_F {
                    left: p.X + left,
                    top: p.Y + top,
                    right: p.X + left + w,
                    bottom: p.Y + top + h,
                };
                self.dc.SetTarget(&lens.map);
                self.dc.BeginDraw();
                self.dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.5,
                    g: 0.5,
                    b: 0.,
                    a: 1.,
                }));
                self.dc.DrawBitmap(
                    &lens.field,
                    Some(&bounds(Vector2::default())),
                    amount.min(1.),
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
                let end = self.dc.EndDraw(None, None);
                self.dc.SetTarget(None);
                end?;
                lens.effect.SetInput(1, &lens.map, true);
                lens.effect.SetInput(0, &self.ink, true);
                image = lens.effect.GetOutput()?;
                overlay = Some((&lens.rim, bounds(pos)));
            }
            self.shadow.SetInput(0, &image, true);
            let source = rect(Vector2::default());
            dc.DrawImage(
                &self.shadow.GetOutput()?,
                Some(&pos),
                Some(&source),
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            dc.DrawImage(
                &image,
                Some(&pos),
                Some(&source),
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            if let Some((edge, r)) = overlay {
                blit(dc, edge, r, amount.min(1.));
            }
            blit(dc, &self.rim, rect(pos), 1.);
            Ok(())
        }
    }
}
#[cfg(test)]
impl Optics {
    pub fn preview(&self, device: &ID2D1Device) -> Result<()> {
        // SAFETY: read back only this test's private offscreen target, row by row before Unmap.
        unsafe {
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let output = bitmap(&dc, self.size, D2D1_BITMAP_OPTIONS_TARGET, None)?;
            let read = bitmap(
                &dc,
                self.size,
                D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                None,
            )?;
            let mut frames = vec![];
            for amount in [0., 1.] {
                dc.SetTarget(&output);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.22,
                    g: 0.35,
                    b: 0.48,
                    a: 1.,
                }));
                self.render(&dc, Vector2::default(), self.size.X * 0.46, amount)?;
                dc.EndDraw(None, None)?;
                dc.SetTarget(None);
                read.CopyFromBitmap(None, &output, None)?;
                let pixels = read.Map(D2D1_MAP_OPTIONS_READ)?;
                let mut frame = vec![];
                for y in 0..self.size.Y as usize {
                    frame.extend_from_slice(std::slice::from_raw_parts(
                        pixels.bits.add(y * pixels.pitch as usize),
                        4 * self.size.X as usize,
                    ));
                }
                read.Unmap()?;
                if let Ok(path) = std::env::var("HUSH_PREVIEW") {
                    std::fs::write(
                        format!("{path}-{}-{}-{amount}.bgra", self.size.X, self.size.Y),
                        &frame,
                    )
                    .unwrap();
                }
                assert!(
                    frame
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[2] > 235 && p[1] > 235)
                );
                frames.push(frame);
            }
            if self.lens.is_some() {
                assert!(frames[0] != frames[1]);
            }
            Ok(())
        }
    }
}
#[test]
fn optical_profile_is_clear_and_premultiplied() {
    let (rim, map) = optics(Vector2 { X: 106., Y: 50. }, 1., true);
    assert!(
        rim.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3].iter().all(|c| *c <= p[3]))
    );
    assert!(rim[(25 * 106 + 53) * 4 + 3] < 20);
    assert!(map.as_chunks::<4>().0.iter().any(|p| p[2] > 165));
    assert!(map.as_chunks::<4>().0.iter().any(|p| p[2] < 91));
}
