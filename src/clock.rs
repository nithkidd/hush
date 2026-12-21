use crate::glass::Panel;
use windows::{
    Win32::{
        Foundation::*,
        Globalization::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
        System::SystemInformation::GetLocalTime,
        UI::WindowsAndMessaging::*,
    },
    core::*,
};
use windows_numerics::Vector2;

fn days(year: u16, month: u16) -> u16 {
    match month {
        2 if year.is_multiple_of(400) || (year.is_multiple_of(4) && !year.is_multiple_of(100)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn first_column(day: u16, weekday: u16) -> u16 {
    (weekday + 35 - day) % 7
}

fn delay(second: u16, millis: u16) -> u32 {
    60_000 - u32::from(second) * 1000 - u32::from(millis)
}

fn local_time(now: &SYSTEMTIME) -> String {
    let mut buffer = [0; 80];
    // SAFETY: use the current user's short time pattern and a bounded output slice.
    let n = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(now),
            PCWSTR::null(),
            Some(&mut buffer),
        )
    };
    if n > 0 {
        String::from_utf16_lossy(&buffer[..n as usize - 1])
    } else {
        format!("{:02}:{:02}", now.wHour, now.wMinute)
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEK: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub struct Clock {
    main: IDWriteTextFormat,
    label: IDWriteTextFormat,
    day: IDWriteTextFormat,
}
impl Clock {
    pub fn new(scale: f32) -> Result<Self> {
        // SAFETY: the shared factory owns the format resources. All strings are terminated.
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut families = None;
            factory.GetSystemFontCollection(&mut families, false)?;
            let mut index = 0;
            let mut found = BOOL(0);
            if let Some(families) = families {
                families.FindFamilyName(w!("Nunito"), &mut index, &mut found)?;
            }
            let family = if found.as_bool() {
                w!("Nunito")
            } else {
                w!("Segoe UI")
            };
            let format = |size: f32, weight| -> Result<IDWriteTextFormat> {
                let f = factory.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    w!("en-US"),
                )?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            Ok(Self {
                main: format(19., DWRITE_FONT_WEIGHT_BOLD)?,
                label: format(11., DWRITE_FONT_WEIGHT_BOLD)?,
                day: format(15., DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            })
        }
    }

    pub fn refresh(&self, dock: &Panel, popup: Option<&Panel>) -> Result<()> {
        // SAFETY: the clock is read once for the entire frame. Replacing timer 1 prevents drift.
        let now = unsafe { GetLocalTime() };
        let time = local_time(&now);
        let weekday = WEEK[((now.wDayOfWeek + 6) % 7) as usize];
        let month = MONTHS[now.wMonth as usize - 1];
        let date = format!("{weekday}, {month} {}, {}", now.wDay, now.wYear);
        unsafe {
            SetWindowTextW(
                dock.window.0,
                &HSTRING::from(format!("Hush · {time} · {date} · Toggle calendar")),
            )?;
            if SetTimer(
                Some(dock.window.0),
                1,
                delay(now.wSecond, now.wMilliseconds),
                None,
            ) == 0
            {
                return Err(Error::from_thread());
            }
        }
        self.draw(dock, &now, &time, false)?;
        if let Some(panel) = popup {
            // SAFETY: SetWindowText copies the caption synchronously.
            unsafe {
                SetWindowTextW(panel.window.0, &HSTRING::from(date))?;
            }
            self.draw(panel, &now, &format!("{month}  {}", now.wYear), true)?;
        }
        Ok(())
    }

    fn draw(&self, panel: &Panel, now: &SYSTEMTIME, title: &str, calendar: bool) -> Result<()> {
        panel.paint(|dc, origin, size| {
            let scale = size.X / if calendar { 294. } else { 152. };
            let point = |x: f32, y: f32| Vector2 {
                X: origin.X + x * scale,
                Y: origin.Y + y * scale,
            };
            // SAFETY: all brushes and drawing commands stay within this surface's draw scope.
            unsafe {
                dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let brush =
                    |r, g, b, a| dc.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None);
                let ink = brush(0.98, 0.99, 1., 1.)?;
                let blue = brush(0.039, 0.52, 1., 1.)?;
                let dim = brush(1., 1., 1., 0.86)?;

                let text = |s: &str,
                            x: f32,
                            y: f32,
                            width: f32,
                            font: &IDWriteTextFormat,
                            fill: &ID2D1SolidColorBrush| {
                    let a = point(x - width / 2., y - 16.);
                    let b = point(x + width / 2., y + 16.);
                    dc.DrawText(
                        &s.encode_utf16().collect::<Vec<_>>(),
                        font,
                        &D2D_RECT_F {
                            left: a.X,
                            top: a.Y,
                            right: b.X,
                            bottom: b.Y,
                        },
                        fill,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                };
                if !calendar {
                    text(title, 56., 23.5, 104., &self.main, &ink);
                    let separator = brush(1., 1., 1., 0.36)?;
                    dc.DrawLine(point(107., 13.), point(107., 35.), &separator, scale, None);
                    text(
                        &WEEK[((now.wDayOfWeek + 6) % 7) as usize].to_uppercase(),
                        125.,
                        15.5,
                        38.,
                        &self.label,
                        &dim,
                    );
                    text(&now.wDay.to_string(), 125., 30., 38., &self.day, &ink);
                    return Ok(());
                }
                text(title, 147., 30., 262., &self.main, &ink);
                for (i, label) in WEEK.iter().enumerate() {
                    text(label, 36. + 37. * i as f32, 65., 37., &self.label, &dim);
                }
                let first = first_column(now.wDay, now.wDayOfWeek);
                for day in 1..=days(now.wYear, now.wMonth) {
                    let index = first + day - 1;
                    let x = 36. + 37. * f32::from(index % 7);
                    let y = 99. + 35. * f32::from(index / 7);
                    let today = day == now.wDay;
                    if today {
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: point(x, y),
                                radiusX: 15. * scale,
                                radiusY: 15. * scale,
                            },
                            &blue,
                        );
                    }
                    text(&day.to_string(), x, y, 35., &self.day, &ink);
                }
                Ok(())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leap_years() {
        assert_eq!(days(2000, 2), 29);
        assert_eq!(days(2100, 2), 28);
        assert_eq!(days(2024, 2), 29);
        assert_eq!(days(2026, 12), 31);
    }
    #[test]
    fn monday_first() {
        assert_eq!(first_column(1, 0), 6);
        assert_eq!(first_column(21, 1), 1);
        assert_eq!(first_column(31, 3), 0);
    }
    #[test]
    fn minute_boundary() {
        assert_eq!(delay(0, 0), 60000);
        assert_eq!(delay(59, 999), 1);
    }
}
