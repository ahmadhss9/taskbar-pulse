use crate::music::{
    config::{CONFIG, Finish, wide},
    icons::{self, Glyph},
    media::Control,
    surface::{self, SAMPLES},
    taskbar::{self, SNAPSHOT},
    tooltip, volume,
};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::*,
        UI::{
            Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
            WindowsAndMessaging::*,
        },
    },
    w,
};

pub const HEIGHT: i32 = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Source,
    Transport(Control),
    Timeline,
    Volume,
}

const CONTROLS: [Target; 4] = [
    Target::Transport(Control::Previous),
    Target::Transport(Control::PlayPause),
    Target::Transport(Control::Next),
    Target::Volume,
];

struct Layout {
    height: i32,
    divider: i32,
    controls_left: i32,
    controls_right: i32,
    row: i32,
    rail_y: i32,
    rail_left: i32,
    rail_right: i32,
}

impl Layout {
    fn new(width: i32, height: i32, details: bool, unit: i32) -> Self {
        let divider = height + unit;
        let left = if details {
            (width - height * 3).max(divider + 4 * unit)
        } else {
            divider + 3 * unit
        };
        let right = (width - (height / 9).max(2 * unit)).max(left + 4 * unit);
        let transport = right - left;
        Self {
            height,
            divider,
            controls_left: left,
            controls_right: right,
            row: height * 39 / 100,
            rail_y: height * 80 / 100,

            rail_left: left + transport / 8,
            rail_right: left + transport * 5 / 8,
        }
    }

    fn center(&self, index: usize) -> i32 {
        self.controls_left + (self.controls_right - self.controls_left) * (2 * index as i32 + 1) / 8
    }

    fn target(&self, x: i32, y: i32) -> Target {
        if x < self.controls_left {
            Target::Source
        } else {
            let index = ((x - self.controls_left) * 4 / (self.controls_right - self.controls_left))
                .clamp(0, 3) as usize;
            if index < 3 && y >= (self.row + self.rail_y) / 2 + 2 {
                Target::Timeline
            } else {
                CONTROLS[index]
            }
        }
    }

    fn fraction(&self, x: i32) -> f64 {
        let track_width = (self.rail_right - self.rail_left).max(1);
        f64::from((x - self.rail_left).clamp(0, track_width)) / f64::from(track_width)
    }
}

thread_local! {
    static HOVER: Cell<Option<Target>> = const { Cell::new(None) };
}

pub fn target(hwnd: HWND, point: POINT) -> Option<Target> {
    let r = taskbar::rect(hwnd)?;
    if point.x < r.left || point.x >= r.right || point.y < r.top || point.y >= r.bottom {
        return None;
    }
    let details = CONFIG.with_borrow(|c| c.track_details);
    Some(
        Layout::new(r.right - r.left, r.bottom - r.top, details, 1)
            .target(point.x - r.left, point.y - r.top),
    )
}

pub fn seek_fraction(hwnd: HWND, screen_x: i32) -> Option<f64> {
    let r = taskbar::rect(hwnd)?;
    let details = CONFIG.with_borrow(|c| c.track_details);
    Some(Layout::new(r.right - r.left, r.bottom - r.top, details, 1).fraction(screen_x - r.left))
}

pub fn hover(hwnd: HWND, next: Option<Target>) {
    if HOVER.replace(next) != next {
        tooltip::arm(
            hwnd,
            next.is_some() && CONFIG.with_borrow(|c| c.hover_details),
        );
        unsafe {
            if next.is_some() {
                let mut event = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut event);
            }
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

pub fn show_tooltip(hwnd: HWND, point: POINT) {
    if !CONFIG.with_borrow(|c| c.hover_details) {
        return;
    }
    let Some(target) = target(hwnd, point) else {
        return;
    };
    if Some(target) != HOVER.get() {
        return;
    }
    let time_hint = if target == Target::Timeline {
        seek_fraction(hwnd, point.x)
    } else {
        None
    };
    let text = SNAPSHOT.with_borrow(|state| {
        let limit = |value: &str, max| {
            value
                .chars()
                .filter(|ch| !ch.is_control())
                .take(max)
                .collect::<String>()
        };
        match target {
            Target::Source if !state.track.title.is_empty() => {
                let title = limit(&state.track.title, 110);
                let subtitle = if state.track.artist.is_empty() {
                    limit(&state.name, 54)
                } else {
                    format!(
                        "{} · {}",
                        limit(&state.track.artist, 65),
                        limit(&state.name, 42)
                    )
                };
                format!("{title}\r\n{subtitle}")
            }
            Target::Source if state.selected.is_some() => limit(&state.name, 90),
            Target::Source => "Choose a media app".to_owned(),
            Target::Transport(Control::Previous) => "Previous track".to_owned(),
            Target::Transport(Control::PlayPause) if state.playing => "Pause".to_owned(),
            Target::Transport(Control::PlayPause) => "Play".to_owned(),
            Target::Transport(Control::Next) => "Next track".to_owned(),
            Target::Volume => "Scroll or pinch to adjust volume".to_owned(),
            Target::Timeline => {
                let Some((position, duration)) = state
                    .timeline
                    .as_ref()
                    .zip(time_hint)
                    .map(|(line, fraction)| line.display_times(fraction))
                else {
                    return String::new();
                };
                format!("{} / {}", timestamp(position), timestamp(duration))
            }
        }
    });
    if !text.is_empty() {
        tooltip::show(hwnd, point, &text);
    }
}

fn timestamp(seconds: u64) -> String {
    let hours = seconds / 3600;
    if hours == 0 {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60)
    }
}

pub fn paint(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let mut r = RECT::default();
    unsafe {
        BeginPaint(hwnd, &mut paint);
        GetClientRect(hwnd, &mut r);
    }
    if r.right > 0 && r.bottom > 0 {
        let (opacity, panel, accent, borderless) = CONFIG.with_borrow(|c| {
            let borderless = matches!(c.finish, Finish::Borderless);
            let preset = match c.finish {
                Finish::Solid | Finish::Borderless => 100,
                Finish::Glass => 91,
                Finish::Translucent => 77,
            };
            let (panel, accent) = c.colors(taskbar::background_color());
            (
                (u16::from(c.opacity) * preset / 100).max(1) as u8,
                panel,
                accent,
                borderless,
            )
        });
        let radius = if borderless {
            0
        } else {
            (r.bottom * 22 / 100).max(4)
        };
        let preview = taskbar::seek_preview();
        let progress = SNAPSHOT
            .with_borrow(|state| preview.or_else(|| state.timeline.as_ref().map(|t| t.fraction())));
        let volume = volume::feedback();
        let hover = HOVER.get();
        surface::present(
            hwnd,
            r.right,
            r.bottom,
            radius,
            opacity,
            borderless.then_some(panel),
            |dc, width, height, matte| {
                draw(
                    dc,
                    width,
                    height,
                    radius * SAMPLES,
                    Palette::new(panel, accent),
                    matte,
                    progress,
                    preview.is_some(),
                    volume,
                    hover,
                );
            },
        );
    }
    unsafe { EndPaint(hwnd, &paint) };
}

fn rgb(value: u32) -> u32 {
    ((value & 0xff) << 16) | (value & 0x00ff00) | ((value >> 16) & 0xff)
}

fn mix(base: u32, tint: u32, amount: u32) -> u32 {
    [0, 8, 16].into_iter().fold(0, |value, shift| {
        let a = (base >> shift) & 255;
        let b = (tint >> shift) & 255;
        value | (((a * (100 - amount) + b * amount) / 100) << shift)
    })
}

struct Palette {
    panel: u32,
    border: u32,
    text: u32,
    quiet: u32,
    disabled: u32,
    divider: u32,
    track: u32,
    hover: u32,
    play: u32,
    accent: u32,
}

impl Palette {
    fn new(panel: u32, accent: u32) -> Self {
        let luminance = |color: u32| (color >> 16) * 3 + (color >> 8 & 255) * 6 + (color & 255);
        let text = if luminance(panel) >= 1400 {
            0x202020
        } else {
            0xf4f4f4
        };
        let accent = if luminance(panel).abs_diff(luminance(accent)) < 850 {
            mix(accent, text, 48)
        } else {
            accent
        };
        Self {
            panel,
            text,
            border: mix(panel, text, 13),
            quiet: mix(panel, text, 71),
            disabled: mix(panel, text, 44),
            divider: mix(panel, text, 16),
            track: mix(panel, text, 25),
            hover: mix(panel, text, 12),
            play: mix(panel, accent, 21),
            accent,
        }
    }
}

fn draw(
    dc: HDC,
    width: i32,
    height: i32,
    radius: i32,
    p: Palette,
    matte: Option<u32>,
    progress: Option<f64>,
    scrubbing: bool,
    volume: Option<u8>,
    status: Option<Target>,
) {
    CONFIG.with_borrow(|cfg| {
        SNAPSHOT.with_borrow(|state| unsafe {
            let unit = SAMPLES;
            let bounds = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            fill(dc, bounds, rgb(matte.unwrap_or(p.border)));
            if matte.is_none() {
                rounded(
                    dc,
                    RECT {
                        left: unit,
                        top: unit,
                        right: width - unit,
                        bottom: height - unit,
                    },
                    ((radius - unit) * 2).max(1),
                    rgb(p.panel),
                );
            }

            let layout = Layout::new(width, height, cfg.track_details, unit);
            let sx = height / 2 + unit / 2;
            let sy = height / 2;
            if status == Some(Target::Source) {
                let r = height * 35 / 100;
                rounded(
                    dc,
                    RECT {
                        left: sx - r,
                        top: sy - r,
                        right: sx + r,
                        bottom: sy + r,
                    },
                    height * 28 / 100,
                    rgb(p.hover),
                );
            }
            if state.selected.is_none() {
                icons::draw(dc, Glyph::Music, sx, sy, height * 48 / 100, rgb(p.text));
            } else if state.icon.0 != 0 {
                let size = height * 66 / 100;
                DrawIconEx(
                    dc,
                    sx - size / 2,
                    sy - size / 2,
                    state.icon.0 as _,
                    size,
                    size,
                    0,
                    null_mut(),
                    DI_NORMAL,
                );
            } else {
                let letter = state
                    .name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .unwrap_or('A');
                let text = letter.to_uppercase().collect::<String>();
                let r = height / 4;
                let bounds = RECT {
                    left: sx - r,
                    top: sy - r,
                    right: sx + r,
                    bottom: sy + r,
                };
                rounded(dc, bounds, height * 21 / 100, rgb(p.hover));
                label(
                    dc,
                    &text,
                    rgb(p.text),
                    height * 33 / 100,
                    FW_SEMIBOLD,
                    DT_CENTER,
                    bounds,
                );
            }
            if matte.is_none() {
                fill(
                    dc,
                    RECT {
                        left: layout.divider,
                        right: layout.divider + unit,
                        top: height * 26 / 100,
                        bottom: height * 74 / 100,
                    },
                    rgb(p.divider),
                );
            }

            let y = layout.row;
            for (index, &target) in CONTROLS.iter().enumerate() {
                let x = layout.center(index);
                let enabled = match target {
                    Target::Transport(action) => state.enabled(action),
                    _ => true,
                };
                let primary = target == Target::Transport(Control::PlayPause);
                let hot = status == Some(target) && enabled;
                if hot || (enabled && primary && matte.is_none()) {
                    let fill = if primary && hot {
                        mix(p.play, p.accent, 22)
                    } else if primary {
                        p.play
                    } else {
                        p.hover
                    };
                    circle(
                        dc,
                        x,
                        y,
                        height * if primary { 26 } else { 23 } / 100,
                        rgb(fill),
                    );
                }
                let ink = rgb(if enabled { p.text } else { p.disabled });
                let icon_size = if target == Target::Volume {
                    // At compact scales, reserve a little extra space for distinct wave strokes.
                    let slot = (layout.controls_right - layout.controls_left) / 4;
                    let compact_size = (height * 54 / 100).min(22 * unit).min(slot - 2 * unit);
                    (height * 39 / 100).max(compact_size)
                } else {
                    height * if primary { 41 } else { 39 } / 100
                };
                let glyph = match target {
                    Target::Transport(Control::Previous) => Glyph::Previous,
                    Target::Transport(Control::Next) => Glyph::Next,
                    Target::Transport(Control::PlayPause) if state.playing => Glyph::Pause,
                    Target::Transport(Control::PlayPause) => Glyph::Play,
                    Target::Volume => {
                        if let Some(level) = volume {
                            let half = (layout.controls_right - layout.controls_left) / 8;
                            let size = (height * 29 / 100)
                                .min(half * 5 / 4)
                                .clamp(4 * unit, 20 * unit);
                            label(
                                dc,
                                &format!("{level}%"),
                                ink,
                                size,
                                FW_SEMIBOLD,
                                DT_CENTER,
                                RECT {
                                    left: x - half,
                                    top: y - size,
                                    right: x + half,
                                    bottom: y + size,
                                },
                            );
                            continue;
                        }
                        Glyph::Speaker(volume::waves(state.playing))
                    }
                    _ => continue,
                };
                icons::draw(dc, glyph, x, y, icon_size, ink);
            }

            let time = state.timeline.as_ref();
            let seekable = time.is_some_and(|time| time.seekable());
            let active = seekable && (scrubbing || status == Some(Target::Timeline));
            timeline(dc, &layout, &p, progress, seekable, active, unit);

            if cfg.track_details {
                let left = layout.divider + (height / 5).max(5 * unit);
                let right = layout.controls_left - 4 * unit;
                if right > left + 8 * unit {
                    let title = if !state.track.title.is_empty() {
                        &state.track.title
                    } else if state.selected.is_some() {
                        &state.name
                    } else if state.ready {
                        "Nothing playing"
                    } else {
                        "Connecting…"
                    };
                    let byline = if state.track.artist.is_empty() {
                        &state.name
                    } else {
                        &state.track.artist
                    };
                    let size =
                        (height * i32::from(cfg.text_size) / HEIGHT).clamp(8 * unit, 23 * unit);
                    let split = height >= 27 * unit && !byline.is_empty() && byline != title;
                    label(
                        dc,
                        title,
                        rgb(p.text),
                        size,
                        FW_SEMIBOLD,
                        DT_LEFT,
                        RECT {
                            left,
                            right,
                            top: if split { height / 2 - size - unit } else { 0 },
                            bottom: if split { height / 2 + unit } else { height },
                        },
                    );
                    if split {
                        label(
                            dc,
                            byline,
                            rgb(p.quiet),
                            (size - 2 * unit).max(8 * unit),
                            FW_NORMAL,
                            DT_LEFT,
                            RECT {
                                left,
                                right,
                                top: height / 2 + unit,
                                bottom: (height / 2 + size + 2 * unit).min(height),
                            },
                        );
                    }
                }
            }
        })
    });
}

unsafe fn timeline(
    dc: HDC,
    layout: &Layout,
    p: &Palette,
    fraction: Option<f64>,
    seekable: bool,
    active: bool,
    unit: i32,
) {
    let left = layout.rail_left;
    let right = layout.rail_right;
    let y = layout.rail_y;
    let thickness = (layout.height / 19).max(unit) + i32::from(active) * unit;
    let top = y - thickness / 2;
    let bottom = top + thickness;
    let base = if fraction.is_some() {
        p.track
    } else {
        mix(p.track, p.panel, 35)
    };
    unsafe {
        rounded(
            dc,
            RECT {
                left,
                top,
                right,
                bottom,
            },
            thickness,
            rgb(base),
        );
        if let Some(fraction) = fraction {
            let x = left + (f64::from(right - left) * fraction).round() as i32;
            let color = rgb(if seekable { p.accent } else { p.quiet });
            if x > left {
                rounded(
                    dc,
                    RECT {
                        left,
                        top,
                        right: x,
                        bottom,
                    },
                    thickness,
                    color,
                );
            }
            if seekable {
                let radius = (layout.height / 14).max(2 * unit) + i32::from(active) * unit;
                circle(dc, x, y, radius, color);
            }
        }
    }
}

unsafe fn fill(dc: HDC, bounds: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &bounds, brush);
        DeleteObject(brush);
    }
}

unsafe fn circle(dc: HDC, x: i32, y: i32, radius: i32, color: u32) {
    unsafe {
        rounded(
            dc,
            RECT {
                left: x - radius,
                top: y - radius,
                right: x + radius,
                bottom: y + radius,
            },
            radius * 2,
            color,
        );
    }
}

unsafe fn rounded(dc: HDC, bounds: RECT, round: i32, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(
            dc,
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.bottom,
            round,
            round,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

unsafe fn label(
    dc: HDC,
    text: &str,
    ink: u32,
    size: i32,
    weight: u32,
    alignment: u32,
    mut bounds: RECT,
) {
    unsafe {
        let font = CreateFontW(
            -size,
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
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink);
        let mut text = wide(text);
        DrawTextW(
            dc,
            text.as_mut_ptr(),
            -1,
            &mut bounds,
            alignment | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}
