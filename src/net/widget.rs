use crate::net::{
    config::{CONFIG, Unit, color},
    draw::{self, Surface, bounds, fill, rgb, text},
    network::{MONITOR, chart_peak},
    taskbar::{self, NetworkStyle},
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
};

pub fn render(hwnd: HWND) {
    let Some(rect) = taskbar::rect(hwnd) else {
        return;
    };
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let Some(mut surface) = Surface::new(width, height) else {
        return;
    };
    CONFIG.with_borrow(|config| {
        let (background, border, primary, muted) = if config.light() {
            (
                rgb(242, 246, 247),
                rgb(174, 189, 192),
                rgb(26, 36, 38),
                rgb(67, 83, 87),
            )
        } else {
            (
                rgb(40, 48, 47),
                rgb(67, 78, 75),
                rgb(245, 248, 247),
                rgb(173, 188, 184),
            )
        };
        let colors = [color(config.down_color), color(config.up_color)];
        fill(surface.dc, bounds(0, 0, width, height), background);
        let y = |value| value * height / 40;
        let style = taskbar::network_style();
        let compact = style == NetworkStyle::Compact;
        let metric_right = if config.ping {
            width * 106 / 150
        } else {
            width - y(5)
        };
        if style == NetworkStyle::Side {
            draw_tile(surface.dc, width, height, colors, primary);
        } else {
            MONITOR.with_borrow(|monitor| {
                if config.graph {
                    let window = config.widget_window();
                    draw::chart(
                        surface.dc,
                        bounds(1, y(17), width - 2, height - y(2)),
                        &monitor.history,
                        draw::ChartStyle {
                            window,
                            scale: (chart_peak(&monitor.history, window) * 1.06).max(1.0),
                            colors: [
                                config.down.then(|| draw::mix(background, colors[0], 164)),
                                config.up.then(|| draw::mix(background, colors[1], 164)),
                            ],
                            shade: Some(70),
                        },
                    );
                }

                let dc = surface.dc;
                let prominent = draw::font(y(i32::from(config.text_size) + 2), FW_MEDIUM);
                let quiet = draw::font(y(i32::from(config.text_size).saturating_sub(1)), FW_NORMAL);
                let row_height = y(17);
                let original = unsafe { SelectObject(dc, prominent) };
                let number_baseline = centered_baseline(dc, row_height);
                unsafe { SelectObject(dc, quiet) };
                let unit_shift = number_baseline - centered_baseline(dc, row_height);
                for (i, (enabled, arrow, value)) in [
                    (config.down, "↓", monitor.rates.down),
                    (config.up, "↑", monitor.rates.up),
                ]
                .into_iter()
                .enumerate()
                {
                    if !enabled {
                        continue;
                    }
                    let top = if i == 0 { y(3) } else { y(20) };
                    let bottom = top + row_height;
                    let shown = if monitor.connected && !monitor.paused {
                        config.present_speed(value)
                    } else {
                        "—".into()
                    };
                    let (value, unit) = shown.split_once(' ').unwrap_or((&shown, ""));
                    unsafe { SelectObject(dc, prominent) };
                    let arrow_left = if compact { y(2) } else { y(8) };
                    let arrow_right = if compact { y(15) } else { y(27) };
                    text(
                        dc,
                        bounds(arrow_left, top, arrow_right, bottom),
                        arrow,
                        colors[i],
                        DT_CENTER,
                    );
                    text(
                        dc,
                        bounds(
                            arrow_right - y(2),
                            top,
                            metric_right - y(if compact { 31 } else { 36 }),
                            bottom,
                        ),
                        value,
                        primary,
                        DT_RIGHT,
                    );
                    unsafe { SelectObject(dc, quiet) };
                    text(
                        dc,
                        bounds(
                            metric_right - y(if compact { 29 } else { 32 }),
                            top + unit_shift,
                            metric_right - y(if compact { 2 } else { 5 }),
                            bottom + unit_shift,
                        ),
                        unit,
                        muted,
                        DT_LEFT,
                    );
                }
                if config.ping {
                    fill(
                        dc,
                        bounds(metric_right, y(9), metric_right + 1, y(31)),
                        draw::mix(background, muted, 50),
                    );
                    let ping = monitor
                        .latency
                        .map_or("—".into(), |value| value.to_string());
                    unsafe { SelectObject(dc, prominent) };
                    text(
                        dc,
                        bounds(metric_right + 1, y(3), width - y(4), y(21)),
                        &ping,
                        colors[0],
                        DT_CENTER,
                    );
                    unsafe { SelectObject(dc, quiet) };
                    text(
                        dc,
                        bounds(metric_right + 1, y(20), width - y(4), y(36)),
                        "ping",
                        muted,
                        DT_CENTER,
                    );
                }
                unsafe {
                    SelectObject(dc, original);
                    DeleteObject(prominent);
                    DeleteObject(quiet);
                }
            });
        }

        surface.rounded_alpha(height as f32 * 0.23, border);
        let origin = POINT::default();
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (u16::from(config.opacity) * 255 / 100) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                null(),
                &size,
                surface.dc,
                &origin,
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    });
}

fn draw_tile(dc: HDC, width: i32, height: i32, colors: [u32; 2], primary: u32) {
    let font = draw::font((height * 30 / 100).max(6), FW_MEDIUM);
    let old = unsafe { SelectObject(dc, font) };
    CONFIG.with_borrow(|config| {
        MONITOR.with_borrow(|monitor| {
            let rows = i32::from(config.down) + i32::from(config.up);
            let row = height * 42 / 100;
            let mut top = (height - rows * row) / 2;
            let arrow_width = width * 27 / 100;
            for (i, (enabled, arrow, rate)) in [
                (config.down, "↓", monitor.rates.down),
                (config.up, "↑", monitor.rates.up),
            ]
            .into_iter()
            .enumerate()
            {
                if !enabled {
                    continue;
                }
                let value = if monitor.connected && !monitor.paused {
                    tile_rate(rate, config.unit)
                } else {
                    "—".into()
                };
                text(
                    dc,
                    bounds(1, top, arrow_width, top + row),
                    arrow,
                    colors[i],
                    DT_CENTER,
                );
                text(
                    dc,
                    bounds(arrow_width, top, width - 2, top + row),
                    &value,
                    primary,
                    DT_CENTER,
                );
                top += row;
            }
            if rows == 0 {
                text(
                    dc,
                    bounds(1, 0, width - 1, height),
                    "NET",
                    primary,
                    DT_CENTER,
                );
            }
        });
    });
    unsafe {
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

fn tile_rate(bytes: f64, unit: Unit) -> String {
    let (rate, suffix) = match unit {
        Unit::Megabits if bytes >= 125_000_000.0 => (bytes * 8.0 / 1_000_000_000.0, "g"),
        Unit::Megabits => (bytes * 8.0 / 1_000_000.0, "m"),
        _ if bytes >= 1_000_000_000.0 => (bytes / 1_000_000_000.0, "G"),
        _ if bytes >= 1_000_000.0 => (bytes / 1_000_000.0, "M"),
        _ => (bytes / 1000.0, "K"),
    };
    if (0.1..9.95).contains(&rate) {
        format!("{rate:.1}{suffix}")
    } else {
        format!("{:.0}{suffix}", rate.min(999.0))
    }
}

fn centered_baseline(dc: HDC, row_height: i32) -> i32 {
    let mut metrics = TEXTMETRICW::default();
    if unsafe { GetTextMetricsW(dc, &mut metrics) } == 0 {
        return row_height / 2;
    }
    (row_height - metrics.tmHeight) / 2 + metrics.tmAscent
}

pub fn validate(hwnd: HWND) {
    unsafe {
        ValidateRect(hwnd, null());
    }
}
