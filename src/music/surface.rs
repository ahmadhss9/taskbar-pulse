use std::{
    ptr::{null, null_mut},
    slice,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
};

pub const SAMPLES: i32 = 3;

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
}

impl Dib {
    fn new(width: i32, height: i32) -> Option<Self> {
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
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Self {
                dc,
                bitmap,
                previous,
                pixels: pixels.cast(),
            })
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub fn present(
    hwnd: HWND,
    width: i32,
    height: i32,
    radius: i32,
    opacity: u8,
    transparent: Option<u32>,
    draw: impl Fn(HDC, i32, i32, Option<u32>),
) {
    let (hi_width, hi_height) = (width * SAMPLES, height * SAMPLES);
    let Some(high) = Dib::new(hi_width, hi_height) else {
        return;
    };
    let Some(output) = Dib::new(width, height) else {
        return;
    };
    let white = if transparent.is_some() {
        let Some(white) = Dib::new(hi_width, hi_height) else {
            return;
        };
        draw(white.dc, hi_width, hi_height, Some(0xffffff));
        Some(white)
    } else {
        None
    };
    draw(high.dc, hi_width, hi_height, transparent.map(|_| 0));
    unsafe {
        GdiFlush();
        let source = slice::from_raw_parts(high.pixels, (hi_width * hi_height) as usize);
        let target = slice::from_raw_parts_mut(output.pixels, (width * height) as usize);
        let second = white
            .as_ref()
            .zip(transparent)
            .map(|(dib, bg)| (slice::from_raw_parts(dib.pixels, source.len()), bg));
        downsample(source, target, width, height, radius, second);
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let origin = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: (u16::from(opacity) * 255 / 100) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            null(),
            &size,
            output.dc,
            &origin,
            0,
            &blend,
            ULW_ALPHA,
        );
    }
}

fn channels(rgb: u32) -> (u32, u32, u32) {
    (rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255)
}

fn downsample(
    source: &[u32],
    target: &mut [u32],
    width: i32,
    height: i32,
    radius: i32,
    transparent: Option<(&[u32], u32)>,
) {
    let stride = width * SAMPLES;
    let samples = (SAMPLES * SAMPLES) as u32;
    // Double the supersampled coordinates to test each subpixel at its center.
    let radius = radius.min(width / 2).min(height / 2) * SAMPLES * 2;
    let right = stride * 2 - radius;
    let bottom = height * SAMPLES * 2 - radius;
    for (index, out) in target.iter_mut().enumerate() {
        let x = index as i32 % width;
        let y = index as i32 / width;
        let (mut red, mut green, mut blue, mut coverage) = (0, 0, 0, 0);
        for sy in y * SAMPLES..(y + 1) * SAMPLES {
            let dy = (radius - sy * 2 - 1).max(sy * 2 + 1 - bottom).max(0);
            for sx in x * SAMPLES..(x + 1) * SAMPLES {
                let dx = (radius - sx * 2 - 1).max(sx * 2 + 1 - right).max(0);
                if dx * dx + dy * dy <= radius * radius {
                    let sample = (sy * stride + sx) as usize;
                    let dark = source[sample];
                    let (r, g, b) = channels(dark);
                    if let Some((white, backdrop)) = transparent {
                        // Drawing against black and white recovers the alpha of GDI text and app icons.
                        let (wr, wg, wb) = channels(white[sample]);
                        let alpha = 255
                            - (wr.saturating_sub(r) + wg.saturating_sub(g) + wb.saturating_sub(b))
                                / 3;
                        let hit_area = 3u32.saturating_sub(alpha);
                        let (br, bg, bb) = channels(backdrop);
                        red += r + br * hit_area / 255;
                        green += g + bg * hit_area / 255;
                        blue += b + bb * hit_area / 255;
                        coverage += alpha + hit_area;
                    } else {
                        red += r;
                        green += g;
                        blue += b;
                        coverage += 255;
                    }
                }
            }
        }
        *out = (coverage / samples) << 24
            | (red / samples) << 16
            | (green / samples) << 8
            | (blue / samples);
    }
}
