use crate::net::{
    config::{CONFIG, Config, color},
    draw::{self, Surface, bounds, fill, mix, rgb, text},
    network::{MONITOR, Monitor, chart_peak},
    session::{self, Record, SESSION, Session},
};
use windows_sys::Win32::{
    Foundation::{COLORREF, HWND, RECT},
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED},
        WindowsAndMessaging::GetClientRect,
    },
};

pub const WIDTH: i32 = 360;
pub const HEIGHT: i32 = 420;
const GRAPH_BOUNDS: [i32; 4] = [16, 75, 344, 176];

pub fn chart_bounds(area: RECT) -> RECT {
    scaled_rect(area, GRAPH_BOUNDS)
}

fn scaled_rect(area: RECT, [left, top, right, bottom]: [i32; 4]) -> RECT {
    bounds(
        area.right * left / WIDTH,
        area.bottom * top / HEIGHT,
        area.right * right / WIDTH,
        area.bottom * bottom / HEIGHT,
    )
}

struct Palette {
    background: COLORREF,
    chart: COLORREF,
    line: COLORREF,
    primary: COLORREF,
    quiet: COLORREF,
    green: COLORREF,
    blue: COLORREF,
}

impl Palette {
    fn new(config: &Config) -> Self {
        let (background, chart, line, primary, quiet) = if config.light() {
            (
                rgb(245, 248, 248),
                rgb(233, 239, 239),
                rgb(207, 218, 218),
                rgb(25, 39, 39),
                rgb(63, 80, 80),
            )
        } else {
            (
                rgb(33, 38, 39),
                rgb(42, 50, 51),
                rgb(61, 70, 70),
                rgb(244, 248, 246),
                rgb(174, 187, 184),
            )
        };
        Self {
            background,
            chart,
            line,
            primary,
            quiet,
            green: color(config.down_color),
            blue: color(config.up_color),
        }
    }
}

pub fn paint(hwnd: HWND, archived: bool, confirming: bool, show_credit: bool) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut area = RECT::default();
        if !dc.is_null()
            && GetClientRect(hwnd, &mut area) != 0
            && let Some(surface) = Surface::new(area.right, area.bottom)
        {
            CONFIG.with_borrow(|config| {
                MONITOR.with_borrow(|monitor| {
                    SESSION.with_borrow(|session| {
                        View::new(surface.dc, area, &Palette::new(config)).render(
                            config,
                            monitor,
                            session,
                            archived,
                            confirming,
                            show_credit,
                        );
                    })
                });
            });
            BitBlt(dc, 0, 0, area.right, area.bottom, surface.dc, 0, 0, SRCCOPY);
        }
        EndPaint(hwnd, &ps);
    }
}

struct View<'a> {
    dc: HDC,
    area: RECT,
    colors: &'a Palette,
    regular: HFONT,
    heading: HFONT,
    figure: HFONT,
    original: HGDIOBJ,
}

impl<'a> View<'a> {
    fn new(dc: HDC, area: RECT, colors: &'a Palette) -> Self {
        let scale = |size| area.bottom * size / HEIGHT;
        let regular = draw::font(scale(12), FW_NORMAL);
        let heading = draw::font(scale(16), FW_SEMIBOLD);
        let figure = draw::metric_font(scale(24), FW_MEDIUM);
        let original = unsafe { SelectObject(dc, regular) };
        Self {
            dc,
            area,
            colors,
            regular,
            heading,
            figure,
            original,
        }
    }

    fn rect(&self, area: [i32; 4]) -> RECT {
        scaled_rect(self.area, area)
    }

    fn label(&self, area: [i32; 4], value: &str, color: COLORREF, align: u32) {
        text(self.dc, self.rect(area), value, color, align);
    }

    fn use_font(&self, font: HFONT) {
        unsafe { SelectObject(self.dc, font) };
    }

    fn render(
        &self,
        config: &Config,
        monitor: &Monitor,
        session: &Session,
        archived: bool,
        confirming: bool,
        show_credit: bool,
    ) {
        let archive = session.previous.as_ref().filter(|_| archived);
        let record = archive.unwrap_or(&session.record);
        let archived = archive.is_some();
        let colors = self.colors;
        fill(self.dc, self.area, colors.background);

        self.use_font(self.heading);
        self.label(
            [16, 14, 245, 40],
            if archived {
                "Previous session"
            } else {
                "Network activity"
            },
            colors.primary,
            DT_LEFT,
        );
        self.use_font(self.regular);
        let status = if archived {
            "Archived".into()
        } else if monitor.paused {
            "Paused".into()
        } else if let Some(link) = &monitor.link {
            if link.bps == 0 || link.bps == u64::MAX {
                "Connected".into()
            } else if link.bps >= 1_000_000_000 {
                format!("{:.1} Gbps", link.bps as f64 / 1_000_000_000.0)
            } else {
                format!("{:.0} Mbps", link.bps as f64 / 1_000_000.0)
            }
        } else {
            "Disconnected".into()
        };
        self.label([240, 15, 344, 39], &status, colors.quiet, DT_RIGHT);
        let adapter = if archived {
            record
                .adapter
                .as_deref()
                .unwrap_or("No saved adapter")
                .to_owned()
        } else if let Some(link) = &monitor.link {
            format!("{} · {}", link.kind, link.description)
        } else {
            monitor
                .active
                .as_deref()
                .unwrap_or("No active adapter")
                .to_owned()
        };
        self.label([16, 42, 344, 62], &adapter, colors.quiet, DT_LEFT);

        self.chart(config, monitor, record, archived, show_credit);
        let current = |speed| {
            if archived || !monitor.connected || monitor.paused {
                "—".into()
            } else {
                config.present_speed(speed)
            }
        };
        for (x, tint, name, rate, peak, bytes) in [
            (
                16,
                colors.green,
                "↓  Download",
                monitor.rates.down,
                &record.peak_down,
                record.down,
            ),
            (
                188,
                colors.blue,
                "↑  Upload",
                monitor.rates.up,
                &record.peak_up,
                record.up,
            ),
        ] {
            self.use_font(self.heading);
            self.label([x, 190, x + 156, 215], name, tint, DT_LEFT);
            self.use_font(self.figure);
            self.label(
                [x, 215, x + 156, 250],
                &current(rate),
                colors.primary,
                DT_LEFT,
            );
            self.use_font(self.regular);
            let peak_speed = config.present_speed(peak.speed);
            self.stat(x, 253, x + 156, "Peak", &peak_speed);
            self.stat(x, 277, x + 156, "Session", &session::bytes(bytes));
        }
        let line = self.rect([16, 307, 344, 309]);
        fill(
            self.dc,
            bounds(line.left, line.top, line.right, line.top + 1),
            colors.line,
        );

        let ping = if archived { None } else { monitor.latency };
        let latency = ping.map_or("—".into(), |ms| format!("{ms} ms"));
        self.stat(16, 316, 174, "Ping", &latency);
        self.stat(
            188,
            316,
            344,
            "Total",
            &session::bytes(record.down.saturating_add(record.up)),
        );

        let average = record.ping.average().map_or("—".into(), |ms| {
            format!("{} / {ms:.0} / {}", record.ping.min, record.ping.max)
        });
        self.stat(16, 337, 174, "Min/avg/max", &average);
        let d = record.duration;
        self.stat(
            188,
            337,
            344,
            "Duration",
            &format!("{:02}:{:02}:{:02}", d / 3600, d / 60 % 60, d % 60),
        );

        let detail = if confirming {
            "Archive this session and start a new one?".into()
        } else if session.storage_error {
            "Unable to save statistics".into()
        } else {
            format!("Started {}", session::time(record.started, "%d %b · %H:%M"))
        };
        self.label(
            [16, 359, 344, 380],
            &detail,
            if confirming {
                colors.primary
            } else {
                colors.quiet
            },
            DT_LEFT,
        );
    }

    fn stat(&self, x: i32, y: i32, right: i32, name: &str, value: &str) {
        self.label([x, y, x + 82, y + 19], name, self.colors.quiet, DT_LEFT);
        self.label(
            [x + 52, y, right, y + 19],
            value,
            self.colors.primary,
            DT_RIGHT,
        );
    }

    fn chart(
        &self,
        config: &Config,
        monitor: &Monitor,
        record: &Record,
        archived: bool,
        show_credit: bool,
    ) {
        let area = chart_bounds(self.area);
        let radius = (self.area.bottom * 13 / HEIGHT).max(4);
        rounded_fill(self.dc, area, radius, self.colors.chart, self.colors.chart);
        if archived {
            self.label(
                [24, 89, 336, 114],
                "Session period",
                self.colors.quiet,
                DT_LEFT,
            );
            let span = format!(
                "{}  –  {}",
                session::time(record.started, "%d %b · %H:%M"),
                session::time(
                    record.started.saturating_add(record.duration as i64),
                    "%d %b · %H:%M"
                )
            );
            self.label([24, 115, 336, 143], &span, self.colors.primary, DT_LEFT);
            return;
        }
        if show_credit {
            text(
                self.dc,
                area,
                "Made by Ahmad Hassan",
                self.colors.primary,
                DT_CENTER,
            );
            return;
        }
        let window = config.full_window();
        let peak = chart_peak(&monitor.history, window);
        self.label(
            [24, 80, 270, 99],
            &format!("Peak {}", config.present_speed(peak)),
            self.colors.quiet,
            DT_LEFT,
        );
        self.label(
            [280, 80, 336, 99],
            &format!("{} s", window.as_secs()),
            self.colors.quiet,
            DT_RIGHT,
        );
        for y in [101, 124, 147, 170] {
            let line = self.rect([22, y, 338, y + 1]);
            fill(
                self.dc,
                bounds(line.left, line.top, line.right, line.top + 1),
                self.colors.line,
            );
        }
        draw::chart(
            self.dc,
            self.rect([23, 102, 337, 170]),
            &monitor.history,
            draw::ChartStyle {
                window,
                scale: (peak * 1.06).max(1.0),
                colors: [Some(self.colors.green), Some(self.colors.blue)],
                shade: None,
            },
        );
    }
}

impl Drop for View<'_> {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.original);
            DeleteObject(self.regular);
            DeleteObject(self.heading);
            DeleteObject(self.figure);
        }
    }
}

fn rounded_fill(dc: HDC, rect: RECT, diameter: i32, color: COLORREF, stroke: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let pen = CreatePen(PS_SOLID, 1, stroke);
        let previous_brush = SelectObject(dc, brush);
        let previous_pen = SelectObject(dc, pen);
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            diameter,
            diameter,
        );
        SelectObject(dc, previous_brush);
        SelectObject(dc, previous_pen);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

pub fn button(item: &DRAWITEMSTRUCT, value: &str, destructive: bool) {
    CONFIG.with_borrow(|config| {
        let palette = Palette::new(config);
        let state = item.itemState;
        let muted = state & ODS_DISABLED != 0;
        let base = if destructive {
            mix(palette.chart, rgb(218, 98, 86), 47)
        } else {
            palette.chart
        };
        let color = if state & ODS_SELECTED != 0 {
            mix(base, palette.primary, 21)
        } else {
            base
        };
        fill(item.hDC, item.rcItem, palette.background);
        let stroke = if state & ODS_FOCUS != 0 {
            palette.blue
        } else {
            palette.line
        };
        let rect = item.rcItem;
        let height = rect.bottom - rect.top;
        rounded_fill(item.hDC, rect, height / 2, color, stroke);
        let font = draw::font(height * 12 / 26, FW_SEMIBOLD);
        unsafe {
            let original = SelectObject(item.hDC, font);
            SetBkMode(item.hDC, TRANSPARENT as i32);
            text(
                item.hDC,
                rect,
                value,
                if muted {
                    mix(palette.quiet, palette.background, 90)
                } else {
                    palette.primary
                },
                DT_CENTER,
            );
            SelectObject(item.hDC, original);
            DeleteObject(font);
        }
    });
}
