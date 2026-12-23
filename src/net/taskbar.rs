use crate::net::network::{MONITOR, PING_READY};
use crate::net::{config::CONFIG, menu, panel, session::SESSION, settings, storage};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFOEXW, MonitorFromWindow,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
    w,
};

const REFRESH: usize = 1;
const SAMPLE: usize = 2;
const WIDGET_HEIGHT: i32 = 40;
pub const CONTROLLER_CLASS: *const u16 = w!("TaskbarMediaNetSpeed.Controller");
const WIDGET_CLASS: *const u16 = w!("TaskbarMediaNetSpeed.NetworkWidget");
pub const OPEN_STATS: u32 = WM_APP + 2;
pub const OPEN_NET_SETTINGS: u32 = WM_APP + 5;
pub const OPEN_SHARED_SETTINGS: u32 = WM_APP + 6;
pub const OPEN_MEDIA_SETTINGS: u32 = WM_APP + 7;

#[derive(Clone, Copy)]
struct Area {
    bar: HWND,
    screen: RECT,
    first: i32,
    last: i32,
    top: i32,
    width: i32,
    height: i32,
    device: [u16; 32],
    media: Option<(i32, i32, i32)>,
    gap: i32,
}

#[derive(Clone, Copy)]
struct Drag {
    start: POINT,
    grab: i32,
    moved: bool,
}

thread_local! {
    static WIDGET: Cell<HWND> = const { Cell::new(null_mut()) };
    static CONTROLLER: Cell<HWND> = const { Cell::new(null_mut()) };
    static SHELL_CREATED: Cell<u32> = const { Cell::new(0) };
    static SHELL: Cell<HWND> = const { Cell::new(null_mut()) };
    static SUSPENDED: Cell<bool> = const { Cell::new(false) };
    static RECOVERY_BLOCKED: Cell<bool> = const { Cell::new(false) };
    static POSITION: Cell<Option<([u16; 32], u16)>> = const { Cell::new(None) };
    static COMPACT: Cell<bool> = const { Cell::new(false) };
    static DRAG: Cell<Option<Drag>> = const { Cell::new(None) };
}

pub fn create() -> HWND {
    unsafe {
        if !panel::register() || !settings::register() {
            return null_mut();
        }
        let instance = GetModuleHandleW(null_mut());
        let classes: [(*const u16, WNDPROC); 2] = [
            (CONTROLLER_CLASS, Some(controller)),
            (WIDGET_CLASS, Some(widget_proc)),
        ];
        for (name, proc) in classes {
            let class = WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: proc,
                lpszClassName: name,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return null_mut();
            }
        }

        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROLLER_CLASS,
            w!("Taskbar Pulse"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        )
    }
}

pub fn handle_keys(message: &MSG) -> bool {
    settings::handle_keys(message) || panel::handle_keys(message)
}

pub fn show_startup_panel() {
    if !CONFIG.with_borrow(|config| config.silent) {
        panel::open(CONTROLLER.get(), visible_widget());
    }
}

pub fn controller_window() -> HWND {
    CONTROLLER.get()
}

pub fn relayout() {
    if !CONTROLLER.get().is_null() && DRAG.get().is_none() && !crate::music::taskbar::dragging() {
        sync_widget(None);
    }
}

pub fn compact() -> bool {
    COMPACT.get()
}

unsafe extern "system" fn controller(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                CONTROLLER.set(hwnd);
                SHELL_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
                POSITION.set(read_position());
                sync_shell();
                apply_monitor_config(hwnd);
                sync_widget(None);
                sample(hwnd);
                SESSION.with_borrow_mut(|session| session.save());
                if SetTimer(hwnd, REFRESH, 750, None) == 0 {
                    return -1;
                }
            }
            WM_TIMER if wp == SAMPLE => {
                if !SUSPENDED.get() {
                    sample(hwnd);
                }
            }
            PING_READY => {
                if let Some(ping) = MONITOR.with_borrow_mut(|monitor| monitor.receive_ping()) {
                    SESSION.with_borrow_mut(|session| session.ping(ping));
                }
                repaint_widget();
                panel::refresh();
            }
            OPEN_STATS => panel::open(hwnd, visible_widget()),
            OPEN_NET_SETTINGS => settings::open(hwnd),
            OPEN_SHARED_SETTINGS => crate::shared_settings::open(hwnd),
            OPEN_MEDIA_SETTINGS => crate::music::taskbar::open_settings(),
            settings::APPLY => {
                if CONFIG.with_borrow(|c| c.recover) {
                    RECOVERY_BLOCKED.set(false);
                }
                apply_monitor_config(hwnd);
                sync_widget(None);
                sample(hwnd);
            }
            m if m != 0 && m == SHELL_CREATED.get() => {
                sync_shell();
                sync_widget(None);
            }
            WM_POWERBROADCAST => {
                match wp as u32 {
                    PBT_APMSUSPEND => {
                        SUSPENDED.set(true);
                        MONITOR.with_borrow_mut(|monitor| monitor.reset_baseline());
                        SESSION.with_borrow_mut(|session| session.save());
                    }
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
                        if SUSPENDED.replace(false) || wp as u32 == PBT_APMRESUMEAUTOMATIC =>
                    {
                        MONITOR.with_borrow_mut(|monitor| monitor.reset_baseline());
                        sync_shell();
                        sync_widget(None);
                        sample(hwnd);
                    }
                    _ => {}
                }
                return 1;
            }
            WM_ENDSESSION if wp != 0 => SESSION.with_borrow_mut(|session| session.save()),
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED | WM_TIMER => {
                if msg == WM_TIMER {
                    sync_shell();
                }
                relayout();
            }
            WM_DESTROY => {
                CONTROLLER.set(null_mut());
                crate::music::taskbar::close();
                SESSION.with_borrow_mut(|session| session.save());
                WIDGET.with(|window| DestroyWindow(window.replace(null_mut())));
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn sync_shell() {
    let shell = unsafe { FindWindowW(w!("Shell_TrayWnd"), null_mut()) };
    if !shell.is_null() {
        let previous = SHELL.replace(shell);
        if !previous.is_null() && previous != shell && !CONFIG.with_borrow(|config| config.recover)
        {
            RECOVERY_BLOCKED.set(true);
        }
    }
}

fn apply_monitor_config(hwnd: HWND) {
    CONFIG.with_borrow(|config| {
        MONITOR.with_borrow_mut(|monitor| {
            if monitor.selected != config.adapter || monitor.paused != config.paused {
                monitor.reset_baseline();
            } else if monitor.ping_enabled != config.ping
                || monitor.ping_host != config.host
                || monitor.ping_interval.as_secs() != u64::from(config.ping_seconds)
            {
                monitor.invalidate_ping();
            }
            monitor.selected = config.adapter.clone();
            monitor.paused = config.paused;
            monitor.ping_enabled = config.ping;
            monitor.ping_host.clone_from(&config.host);
            monitor.ping_interval = std::time::Duration::from_secs(u64::from(config.ping_seconds));
        });
        unsafe { SetTimer(hwnd, SAMPLE, config.sample_ms, None) };
    });
}

pub fn visible_widget() -> HWND {
    let widget = WIDGET.get();
    if !widget.is_null() && unsafe { IsWindowVisible(widget) } != 0 {
        widget
    } else {
        null_mut()
    }
}

pub fn reset_position() {
    POSITION.set(None);
    for name in ["position.json", "position"] {
        if let Some(path) = storage::path(name) {
            let _ = std::fs::remove_file(path);
        }
    }
    sync_widget(None);
}

fn sample(hwnd: HWND) {
    MONITOR.with_borrow_mut(|monitor| {
        let delta = monitor.sample(hwnd);
        SESSION.with_borrow_mut(|session| {
            session.traffic(delta, monitor.rates, monitor.active.as_deref());
        });
    });
    repaint_widget();
    panel::refresh();
}

fn repaint_widget() {
    let widget = WIDGET.get();
    if !widget.is_null() && unsafe { IsWindowVisible(widget) } != 0 {
        crate::net::widget::render(widget);
    }
}

unsafe extern "system" fn widget_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => crate::net::widget::validate(hwnd),
            WM_DPICHANGED => {
                PostMessageW(CONTROLLER.get(), WM_DISPLAYCHANGE, 0, 0);
            }
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_LBUTTONDOWN => {
                if let (Some(cursor), Some(bounds)) = (cursor(), rect(hwnd)) {
                    DRAG.set(Some(Drag {
                        start: cursor,
                        grab: cursor.x - bounds.left,
                        moved: false,
                    }));
                    SetCapture(hwnd);
                }
            }
            WM_MOUSEMOVE => {
                if let (Some(mut drag), Some(cursor)) = (DRAG.get(), cursor()) {
                    drag.moved |= (cursor.x - drag.start.x).abs() >= GetSystemMetrics(SM_CXDRAG)
                        || (cursor.y - drag.start.y).abs() >= GetSystemMetrics(SM_CYDRAG);
                    DRAG.set(Some(drag));
                    if drag.moved {
                        drag_group(GetWindow(hwnd, GW_OWNER), cursor, drag.grab, false, false);
                    }
                }
            }
            WM_LBUTTONUP => {
                let drag = DRAG.replace(None);
                ReleaseCapture();
                if drag.is_some_and(|drag| !drag.moved) {
                    panel::toggle(CONTROLLER.get(), hwnd);
                }
                if let (Some(drag), Some(cursor)) = (drag, cursor())
                    && drag.moved
                {
                    drag_group(GetWindow(hwnd, GW_OWNER), cursor, drag.grab, false, true);
                }
                relayout();
            }
            WM_CAPTURECHANGED => {
                if DRAG.replace(None).is_some() {
                    relayout();
                }
            }
            WM_RBUTTONUP => {
                if let Some(point) = cursor() {
                    menu::open(CONTROLLER.get(), point);
                }
            }
            WM_NCDESTROY => {
                if WIDGET.get() == hwnd {
                    WIDGET.set(null_mut());
                }
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn sync_widget(preferred: Option<Area>) {
    let saved = POSITION.get();
    let area = preferred.or_else(|| choose_area(&areas(), saved));

    if let Some(area) = area {
        place_group(area, position_in(area, saved));
    } else {
        hide_network();
        crate::music::taskbar::place_in_group(None);
    }
}

pub fn drag_group(bar: HWND, cursor: POINT, grab: i32, media: bool, commit: bool) {
    let available = areas();
    let current = || available.iter().find(|area| area.bar == bar);
    let target = if commit {
        available
            .iter()
            .find(|area| contains(area.screen, cursor))
            .or_else(current)
    } else {
        current()
    };
    let Some(&area) = target else { return };
    let offset = if media { area.media_offset() } else { 0 };
    let x = (cursor.x - grab - offset).clamp(area.first, area.last);
    if commit {
        let range = i64::from((area.last - area.first).max(1));
        let fraction = (i64::from(x - area.first) * i64::from(u16::MAX) / range) as u16;
        let position = (area.device, fraction);
        POSITION.set(Some(position));
        save_position(position);
    }
    place_group(area, x);
}

impl Area {
    fn media_offset(self) -> i32 {
        if self.width == 0 {
            0
        } else {
            self.width + self.gap
        }
    }
}

fn place_group(area: Area, x: i32) {
    if area.width == 0 {
        hide_network();
    } else {
        place_network(area, x);
    }
    crate::music::taskbar::place_in_group(area.media.map(|(top, width, height)| {
        let left = x + area.media_offset();
        (
            area.bar,
            RECT {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
        )
    }));
}

fn hide_network() {
    unsafe {
        if !WIDGET.get().is_null() {
            ShowWindow(WIDGET.get(), SW_HIDE);
        }
    }
    panel::follow(null_mut());
}

fn place_network(area: Area, x: i32) {
    unsafe {
        let mut hwnd = WIDGET.get();
        if hwnd.is_null() || IsWindow(hwnd) == 0 || GetWindow(hwnd, GW_OWNER) != area.bar {
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                WIDGET_CLASS,
                w!("NetSpeed"),
                WS_POPUP,
                0,
                0,
                area.width,
                area.height,
                area.bar,
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }
            WIDGET.set(hwnd);
        }
        place(hwnd, area, x);
    }
}

fn choose_area(available: &[Area], saved: Option<([u16; 32], u16)>) -> Option<Area> {
    saved
        .and_then(|(device, _)| available.iter().find(|area| area.device == device))
        .or_else(|| available.first())
        .copied()
}

fn position_in(area: Area, saved: Option<([u16; 32], u16)>) -> i32 {
    let fraction = saved
        .filter(|(device, _)| *device == area.device)
        .map_or(u16::MAX, |(_, fraction)| fraction);
    area.first
        + (i64::from(area.last - area.first) * i64::from(fraction) / i64::from(u16::MAX)) as i32
}

fn place(hwnd: HWND, area: Area, x: i32) {
    let at = POINT {
        x: x.clamp(area.first, area.last),
        y: area.top,
    };
    unsafe {
        let shown = IsWindowVisible(hwnd) != 0;
        let existing = rect(hwnd);
        let same_size = existing
            .is_some_and(|r| r.right - r.left == area.width && r.bottom - r.top == area.height);
        let changed_layout = COMPACT.replace(area.media.is_some()) != area.media.is_some();
        if !changed_layout
            && shown
            && same_size
            && existing.is_some_and(|r| r.left == at.x && r.top == at.y)
        {
            return;
        }
        SetWindowPos(
            hwnd,
            HWND_TOP,
            at.x,
            at.y,
            area.width,
            area.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        if !shown || !same_size || changed_layout {
            crate::net::widget::render(hwnd);
        }
        panel::follow(hwnd);
    }
}

fn areas() -> Vec<Area> {
    let mut result = Vec::new();
    unsafe {
        let primary = FindWindowW(w!("Shell_TrayWnd"), null_mut());
        result.extend(area(primary));
        let mut secondary = null_mut();
        loop {
            secondary = FindWindowExW(
                null_mut(),
                secondary,
                w!("Shell_SecondaryTrayWnd"),
                null_mut(),
            );
            if secondary.is_null() {
                break;
            }
            result.extend(area(secondary));
        }
    }
    result
}

fn area(bar: HWND) -> Option<Area> {
    let screen = rect(bar)?;
    let bar_width = screen.right - screen.left;
    let bar_height = screen.bottom - screen.top;
    unsafe {
        if IsWindowVisible(bar) == 0 || bar_width <= bar_height {
            return None;
        }
        let monitor = MonitorFromWindow(bar, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of_val(&info) as u32;
        if GetMonitorInfoW(monitor, &mut info.monitorInfo) == 0 {
            return None;
        }
        let screen_y = screen.top.max(info.monitorInfo.rcMonitor.top);
        let visible = screen.bottom.min(info.monitorInfo.rcMonitor.bottom) - screen_y;
        let dpi = GetDpiForWindow(bar).max(96) as i32;
        let scale = |value| (value * dpi + 48) / 96;
        let (width, percent) =
            CONFIG.with_borrow(|c| (i32::from(c.width), i32::from(c.widget_percent)));
        let widget_scale = |value| (value * dpi * percent + 4_800) / 9_600;
        let normal_width = widget_scale(width);
        let height = widget_scale(WIDGET_HEIGHT).min(bar_height - scale(4));
        let show_network = height >= scale(18)
            && visible >= height
            && !RECOVERY_BLOCKED.get()
            && CONFIG.with_borrow(|config| config.show_widget);
        let tray = [
            w!("TrayNotifyWnd"),
            w!("ClockButton"),
            w!("TrayClockWClass"),
        ]
        .into_iter()
        .filter_map(|class| rect(FindWindowExW(bar, null_mut(), class, null_mut())))
        .filter(|r| r.left > screen.left && r.left < screen.right && r.right > r.left)
        .map(|r| r.left)
        .min()
        .or_else(|| crate::net::tray_bounds::tray_left(bar, screen))?;
        let first = screen.left.max(info.monitorInfo.rcMonitor.left) + scale(6);
        let edge = tray.min(info.monitorInfo.rcMonitor.right) - scale(6);
        let gap = scale(4);
        let compact_width = normal_width * 4 / 5;
        let media = crate::music::taskbar::group_size(dpi, bar_height, visible)
            .filter(|&(width, _)| {
                width + if show_network { compact_width + gap } else { 0 } <= edge - first
            })
            .map(|(width, height)| {
                let top = (screen.top + (bar_height - height) / 2)
                    .clamp(screen_y, screen_y + visible - height);
                (top, width, height)
            });
        let width = if !show_network {
            0
        } else if media.is_some() {
            compact_width
        } else {
            normal_width
        };
        let total = width
            + media.map_or(0, |(_, width, _)| {
                width + if show_network { gap } else { 0 }
            });
        let last = edge - total;
        (total > 0 && last >= first).then(|| Area {
            bar,
            screen,
            first,
            last,
            width,
            height,
            device: info.szDevice,
            top: if show_network {
                (screen.top + (bar_height - height) / 2)
                    .clamp(screen_y, screen_y + visible - height)
            } else {
                screen_y
            },
            media,
            gap,
        })
    }
}

fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

pub fn rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    (!hwnd.is_null() && unsafe { GetWindowRect(hwnd, &mut r) } != 0).then_some(r)
}

fn cursor() -> Option<POINT> {
    let mut at = POINT::default();
    (unsafe { GetCursorPos(&mut at) } != 0).then_some(at)
}

fn read_position() -> Option<([u16; 32], u16)> {
    let (name, fraction): (String, u16) = storage::read("position.json").or_else(|| {
        let text = std::fs::read_to_string(storage::path("position")?).ok()?;
        let (name, fraction) = text.trim_end().split_once('\n')?;
        Some((name.to_owned(), fraction.parse().ok()?))
    })?;
    let mut device = [0; 32];
    let name: Vec<_> = name.encode_utf16().collect();
    device.get_mut(..name.len())?.copy_from_slice(&name);
    Some((device, fraction))
}

fn save_position((device, fraction): ([u16; 32], u16)) {
    let name = String::from_utf16_lossy(&device);
    let _ = storage::write("position.json", &(name.trim_end_matches('\0'), fraction));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_returning_secondary_display_recovers_its_relative_position() {
        let primary = Area {
            media: None,
            gap: 0,
            bar: null_mut(),
            screen: RECT::default(),
            first: 6,
            last: 1200,
            top: 1040,
            width: 150,
            height: 40,
            device: [1; 32],
        };
        let secondary = Area {
            first: -1914,
            last: -360,
            device: [2; 32],
            ..primary
        };
        let saved = Some((secondary.device, u16::MAX / 2));
        assert_eq!(
            choose_area(&[primary], saved).unwrap().device,
            primary.device
        );
        assert_eq!(position_in(primary, saved), primary.last);
        let restored = choose_area(&[primary, secondary], saved).unwrap();
        assert_eq!(restored.device, secondary.device);
        assert_eq!(position_in(restored, saved), -1138);

        let resized = Area {
            first: -1594,
            last: -250,
            ..secondary
        };
        assert_eq!(position_in(resized, saved), -923);
    }
}
