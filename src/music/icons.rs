use windows_sys::Win32::{Foundation::POINT, Graphics::Gdi::*};

pub enum Glyph {
    Previous,
    Play,
    Pause,
    Next,
    Speaker(usize),
    Music,
}

enum Segment {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    Close,
}

use Segment::{Close as Z, Curve as C, Line as L, Move as M};

// Each icon uses the same 24 × 24 coordinate system and rounded vector contours.
const PLAY: &[Segment] = &[
    M(6.6, 5.0),
    C([6.6, 3.8, 7.9, 3.1, 8.9, 3.7]),
    L(20.2, 10.8),
    C([21.1, 11.4, 21.1, 12.6, 20.2, 13.2]),
    L(8.9, 20.3),
    C([7.9, 20.9, 6.6, 20.2, 6.6, 19.0]),
    Z,
];
const PAUSE: &[Segment] = &[
    M(7.5, 4.2),
    L(9.0, 4.2),
    C([9.8, 4.2, 10.5, 4.9, 10.5, 5.7]),
    L(10.5, 18.3),
    C([10.5, 19.1, 9.8, 19.8, 9.0, 19.8]),
    L(7.5, 19.8),
    C([6.7, 19.8, 6.0, 19.1, 6.0, 18.3]),
    L(6.0, 5.7),
    C([6.0, 4.9, 6.7, 4.2, 7.5, 4.2]),
    Z,
    M(15.0, 4.2),
    L(16.5, 4.2),
    C([17.3, 4.2, 18.0, 4.9, 18.0, 5.7]),
    L(18.0, 18.3),
    C([18.0, 19.1, 17.3, 19.8, 16.5, 19.8]),
    L(15.0, 19.8),
    C([14.2, 19.8, 13.5, 19.1, 13.5, 18.3]),
    L(13.5, 5.7),
    C([13.5, 4.9, 14.2, 4.2, 15.0, 4.2]),
    Z,
];
const SKIP: &[Segment] = &[
    M(4.5, 5.9),
    C([4.5, 4.8, 5.7, 4.2, 6.6, 4.8]),
    L(16.0, 10.9),
    C([16.8, 11.4, 16.8, 12.6, 16.0, 13.1]),
    L(6.6, 19.2),
    C([5.7, 19.8, 4.5, 19.2, 4.5, 18.1]),
    Z,
    M(18.6, 4.6),
    L(19.6, 4.6),
    C([20.3, 4.6, 20.8, 5.1, 20.8, 5.8]),
    L(20.8, 18.2),
    C([20.8, 18.9, 20.3, 19.4, 19.6, 19.4]),
    L(18.6, 19.4),
    C([17.9, 19.4, 17.4, 18.9, 17.4, 18.2]),
    L(17.4, 5.8),
    C([17.4, 5.1, 17.9, 4.6, 18.6, 4.6]),
    Z,
];
const SPEAKER: &[Segment] = &[
    M(4.0, 8.7),
    L(7.1, 8.7),
    L(12.0, 4.9),
    C([12.6, 4.4, 13.2, 4.8, 13.2, 5.5]),
    L(13.2, 18.5),
    C([13.2, 19.2, 12.6, 19.6, 12.0, 19.1]),
    L(7.1, 15.3),
    L(4.0, 15.3),
    C([3.2, 15.3, 2.6, 14.7, 2.6, 13.9]),
    L(2.6, 10.1),
    C([2.6, 9.3, 3.2, 8.7, 4.0, 8.7]),
    Z,
];
const SPEAKER_WAVES: [[Segment; 2]; 3] = [
    [M(15.6, 9.3), C([16.8, 10.8, 16.8, 13.2, 15.6, 14.7])],
    [M(18.8, 7.2), C([20.0, 9.8, 20.0, 14.2, 18.8, 16.8])],
    [M(22.0, 5.1), C([23.2, 8.8, 23.2, 15.2, 22.0, 18.9])],
];
const MUSIC: &[Segment] = &[
    M(8.8, 6.0),
    C([8.8, 5.2, 9.3, 4.6, 10.1, 4.4]),
    L(19.0, 2.6),
    C([19.9, 2.4, 20.7, 3.1, 20.7, 4.0]),
    L(20.7, 16.0),
    C([20.7, 18.3, 18.9, 19.9, 16.6, 19.9]),
    C([14.8, 19.9, 13.4, 18.8, 13.4, 17.3]),
    C([13.4, 15.3, 15.4, 13.7, 18.5, 14.0]),
    L(18.5, 7.3),
    L(11.0, 8.8),
    L(11.0, 18.3),
    C([11.0, 20.5, 9.2, 22.0, 6.9, 22.0]),
    C([5.1, 22.0, 3.7, 20.9, 3.7, 19.4]),
    C([3.7, 17.4, 5.7, 15.8, 8.8, 16.1]),
    Z,
];

pub fn draw(dc: HDC, glyph: Glyph, x: i32, y: i32, size: i32, color: u32) {
    let outline = matches!(glyph, Glyph::Speaker(_));
    let waves = match glyph {
        Glyph::Speaker(waves) => &SPEAKER_WAVES[..waves.min(SPEAKER_WAVES.len())],
        _ => &[],
    };
    let (path, mirror, offset) = match glyph {
        Glyph::Previous => (SKIP, true, 0.0),
        Glyph::Next => (SKIP, false, 0.0),
        Glyph::Play => (PLAY, false, -0.5),
        Glyph::Pause => (PAUSE, false, 0.0),
        Glyph::Speaker(_) => (SPEAKER, false, [4.0, 2.3, 0.8, -0.5][waves.len()]),
        Glyph::Music => (MUSIC, false, 0.0),
    };
    let point = |px: f32, py: f32| {
        let px = if mirror { 24.0 - px } else { px };
        let scale = size as f32 / 24.0;
        POINT {
            x: x + ((px + offset - 12.0) * scale).round() as i32,
            y: y + ((py - 12.0) * scale).round() as i32,
        }
    };
    unsafe {
        if BeginPath(dc) == 0 {
            return;
        }
        for command in path.iter().chain(waves.iter().flatten()) {
            match *command {
                M(x, y) => {
                    let p = point(x, y);
                    MoveToEx(dc, p.x, p.y, std::ptr::null_mut());
                }
                L(x, y) => {
                    let p = point(x, y);
                    LineTo(dc, p.x, p.y);
                }
                C([x1, y1, x2, y2, x, y]) => {
                    let points = [point(x1, y1), point(x2, y2), point(x, y)];
                    PolyBezierTo(dc, points.as_ptr(), 3);
                }
                Z => {
                    CloseFigure(dc);
                }
            }
        }
        EndPath(dc);
        if outline {
            let brush = LOGBRUSH {
                lbStyle: BS_SOLID,
                lbColor: color,
                lbHatch: 0,
            };
            let width = (size * 7 / 100).max(1) as u32;
            let pen = ExtCreatePen(PS_GEOMETRIC as u32, width, &brush, 0, std::ptr::null());
            if !pen.is_null() {
                let previous = SelectObject(dc, pen);
                StrokePath(dc);
                SelectObject(dc, previous);
                DeleteObject(pen);
            }
        } else {
            let brush = CreateSolidBrush(color);
            let previous = SelectObject(dc, brush);
            FillPath(dc);
            SelectObject(dc, previous);
            DeleteObject(brush);
        }
    }
}
