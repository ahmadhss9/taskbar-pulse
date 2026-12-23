use crate::net::network::{History, recent_samples};
use std::{ptr::null_mut, slice, sync::OnceLock, time::Duration};
use windows_sys::{
    Win32::{
        Foundation::{COLORREF, POINT, RECT},
        Graphics::Gdi::*,
    },
    w,
};

pub struct Surface {
    pub dc: HDC,
    bitmap: HBITMAP,
    original: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let original = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Self {
                dc,
                bitmap,
                original,
                pixels: pixels.cast(),
                width,
                height,
            })
        }
    }

    pub fn rounded_alpha(&mut self, radius: f32, border: COLORREF) {
        let pixels = unsafe {
            // Flush queued GDI drawing before accessing its bitmap memory.
            GdiFlush();
            slice::from_raw_parts_mut(self.pixels, self.width as usize * self.height as usize)
        };
        let radius = radius.min((self.width.min(self.height) as f32) / 2.0);
        for (row_index, row) in pixels.chunks_exact_mut(self.width as usize).enumerate() {
            let y = row_index as i32;
            let y = y.min(self.height - 1 - y) as f32;
            for (column, pixel) in row.iter_mut().enumerate() {
                let x = column as i32;
                let px = x.min(self.width - 1 - x) as f32;
                let edge = (radius - 0.5 - px)
                    .max(0.0)
                    .hypot((radius - 0.5 - y).max(0.0));
                let outer = (radius + 0.5 - edge).clamp(0.0, 1.0);
                let inner = (radius - 0.5 - edge)
                    .clamp(0.0, outer)
                    .min(px.min(y).clamp(0.0, 1.0));
                let base = *pixel;
                let channel = |shift: u32, border_shift: u32| {
                    let fill = ((base >> shift) & 255) as f32;
                    let rim = ((border >> border_shift) & 255) as f32;
                    (fill * inner + rim * (outer - inner)).round() as u32
                };
                *pixel = ((outer * 255.0).round() as u32) << 24
                    | channel(16, 0) << 16
                    | channel(8, 8) << 8
                    | channel(0, 16);
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.original);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | (g << 8) | (b << 16)
}

pub fn mix(from: COLORREF, to: COLORREF, weight: u32) -> COLORREF {
    let channel = |shift: u32| {
        let a = (from >> shift) & 255;
        let b = (to >> shift) & 255;
        ((a * (255 - weight) + b * weight + 127) / 255) << shift
    };
    channel(0) | channel(8) | channel(16)
}

pub fn bounds(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub fn fill(dc: HDC, area: RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &area, brush);
        DeleteObject(brush);
    }
}

pub fn font(size: i32, weight: u32) -> HFONT {
    create_font(size, weight, face(w!("Segoe UI Variable Text"), &BODY_FACE))
}

pub fn metric_font(size: i32, weight: u32) -> HFONT {
    create_font(
        size,
        weight,
        face(w!("Segoe UI Variable Display"), &METRIC_FACE),
    )
}

static BODY_FACE: OnceLock<bool> = OnceLock::new();
static METRIC_FACE: OnceLock<bool> = OnceLock::new();

fn face(preferred: *const u16, available: &OnceLock<bool>) -> *const u16 {
    if *available.get_or_init(|| {
        let Some(surface) = Surface::new(1, 1) else {
            return false;
        };
        let font = create_font(12, FW_NORMAL, preferred);
        if font.is_null() {
            return false;
        }
        unsafe {
            let previous = SelectObject(surface.dc, font);
            let mut name = [0; LF_FACESIZE as usize];
            let len = GetTextFaceW(surface.dc, name.len() as i32, name.as_mut_ptr());
            SelectObject(surface.dc, previous);
            DeleteObject(font);
            len > 0 && String::from_utf16_lossy(&name).starts_with("Segoe UI Variable")
        }
    }) {
        preferred
    } else {
        w!("Segoe UI")
    }
}

fn create_font(size: i32, weight: u32, face: *const u16) -> HFONT {
    unsafe {
        CreateFontW(
            -size.max(1),
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            DEFAULT_PITCH as u32,
            face,
        )
    }
}

pub fn text(dc: HDC, mut area: RECT, value: &str, color: COLORREF, align: u32) {
    if value.is_empty() || area.right <= area.left || area.bottom <= area.top {
        return;
    }
    let encoded: Vec<_> = value.encode_utf16().collect();
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            encoded.as_ptr(),
            encoded.len() as i32,
            &mut area,
            align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
}

pub struct ChartStyle {
    pub window: Duration,
    pub scale: f64,
    pub colors: [Option<COLORREF>; 2],
    pub shade: Option<u8>,
}

pub fn chart(dc: HDC, area: RECT, history: &History, style: ChartStyle) {
    let Some(last) = history.back() else {
        return;
    };
    let width = area.right - area.left;
    let height = area.bottom - area.top;
    if width <= 0 || height <= 0 || style.window.is_zero() {
        return;
    }
    let traces: [Vec<POINT>; 2] = std::array::from_fn(|direction| {
        if style.colors[direction].is_none() {
            return Vec::new();
        }
        let mut points: Vec<_> = recent_samples(history, style.window)
            .map(|sample| {
                let age = last.at.saturating_duration_since(sample.at);
                let rate = if direction == 0 {
                    sample.rates.down
                } else {
                    sample.rates.up
                };
                POINT {
                    x: area.right
                        - (age.as_secs_f64() / style.window.as_secs_f64() * f64::from(width))
                            .round() as i32,
                    y: area.bottom
                        - ((rate / style.scale).clamp(0.0, 1.0) * f64::from(height)).round() as i32,
                }
            })
            .collect();
        if style.shade.is_some()
            && let [current] = points.as_slice()
        {
            let current = *current;
            points.insert(
                0,
                POINT {
                    x: (current.x - 1).max(area.left),
                    y: current.y,
                },
            );
        }
        points
    });
    if let Some(opacity) = style.shade
        && let Some(swatch) = Surface::new(1, 1)
    {
        for (points, color) in traces.iter().zip(style.colors) {
            if let (Some(color), [_, _, ..]) = (color, points.as_slice()) {
                shade_trace(dc, swatch.dc, area, points, color, opacity);
            }
        }
    }
    for (points, color) in traces.iter().zip(style.colors) {
        let (Some(color), [_, _, ..]) = (color, points.as_slice()) else {
            continue;
        };
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, color);
            let original = SelectObject(dc, pen);
            Polyline(dc, points.as_ptr(), points.len() as i32);
            SelectObject(dc, original);
            DeleteObject(pen);
        }
    }
}

fn shade_trace(dc: HDC, swatch: HDC, area: RECT, trace: &[POINT], color: COLORREF, opacity: u8) {
    let mut polygon = trace.to_vec();
    polygon.push(POINT {
        x: trace[trace.len() - 1].x,
        y: area.bottom,
    });
    polygon.push(POINT {
        x: trace[0].x,
        y: area.bottom,
    });
    unsafe {
        let region = CreatePolygonRgn(polygon.as_ptr(), polygon.len() as i32, WINDING);
        if region.is_null() {
            return;
        }
        let saved = SaveDC(dc);
        if saved != 0 {
            if ExtSelectClipRgn(dc, region, RGN_AND) != ERROR {
                fill(swatch, bounds(0, 0, 1, 1), color);
                GdiAlphaBlend(
                    dc,
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    swatch,
                    0,
                    0,
                    1,
                    1,
                    BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        SourceConstantAlpha: opacity,
                        ..Default::default()
                    },
                );
            }
            RestoreDC(dc, saved);
        }
        DeleteObject(region);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_chart_excludes_stale_samples_and_blends_both_shades() {
        use crate::net::network::{Rates, Sample, chart_peak};
        use std::time::Instant;

        let at = Instant::now();
        let history: History = [(0, 900.0, 900.0), (16, 60.0, 20.0), (30, 60.0, 20.0)]
            .into_iter()
            .map(|(seconds, down, up)| Sample {
                at: at + Duration::from_secs(seconds),
                rates: Rates { down, up },
            })
            .collect();
        let window = Duration::from_secs(15);
        assert_eq!(chart_peak(&history, window), 60.0);
        let surface = Surface::new(100, 40).unwrap();
        fill(surface.dc, bounds(0, 0, 100, 40), rgb(0, 0, 0));
        chart(
            surface.dc,
            bounds(0, 0, 100, 40),
            &history,
            ChartStyle {
                window,
                scale: 100.0,
                colors: [Some(rgb(0, 255, 0)), Some(rgb(0, 0, 255))],
                shade: Some(80),
            },
        );
        unsafe { GdiFlush() };
        let pixels = unsafe { slice::from_raw_parts(surface.pixels, 4000) };
        let pixel = |x: usize, y: usize| pixels[y * 100 + x] & 0x00ff_ffff;
        assert_eq!(pixel(1, 36), 0, "stale activity spilled into the chart");
        assert!(
            (78..=81).contains(&(pixel(50, 25) >> 8)),
            "missing green shade"
        );
        assert!(
            pixel(50, 36) & 0x0000_ff00 != 0,
            "green disappeared where the shades overlap"
        );
        assert!(
            (78..=81).contains(&(pixel(50, 36) & 0xff)),
            "missing blue shade"
        );
    }

    #[test]
    fn rounded_card_draws_with_partial_alpha_and_accepts_empty_labels() {
        let mut surface = Surface::new(30, 20).unwrap();
        fill(surface.dc, bounds(0, 0, 30, 20), rgb(25, 35, 45));
        text(
            surface.dc,
            bounds(2, 2, 20, 12),
            "",
            rgb(255, 255, 255),
            DT_LEFT,
        );
        surface.rounded_alpha(7.0, rgb(45, 55, 65));
        let pixels = unsafe { slice::from_raw_parts(surface.pixels, 600) };
        assert_eq!(pixels[0] >> 24, 0);
        assert_eq!(pixels[10 * 30 + 15] >> 24, 255);
        assert!(pixels.iter().any(|pixel| (1..255).contains(&(pixel >> 24))));
    }
}
