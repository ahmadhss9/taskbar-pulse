use crate::net::network::{MONITOR, PING_READY};
use crate::net::{config::CONFIG, menu, panel, session::SESSION, settings, storage};
use crate::taskbar_axis::Axis;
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
    axis: Axis,
    network: Option<Block>,
    media: Option<Block>,
    device: [u16; 32],
    gap: i32,
}

#[derive(Clone, Copy)]
struct Block {
    across: i32,
    length: i32,
    thickness: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NetworkStyle {
    Full,
    Compact,
    Side,
}

#[derive(Clone, Copy)]
struct Drag {
    start: POINT,
    grab: POINT,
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
    static STYLE: Cell<NetworkStyle> = const { Cell::new(NetworkStyle::Full) };
    static DRAG: Cell<Option<Drag>> = const { Cell::new(None) };
}

pub fn create() -> HWND {
    unsafe {
        if !panel::register() || !settings::register() {
            return null_mut();
        }
        let instance = GetModuleHandleW(null_mut());
        if !register_windows(instance) {
            return null_mut();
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

fn register_windows(instance: windows_sys::Win32::Foundation::HINSTANCE) -> bool {
    let classes: [(*const u16, WNDPROC); 2] = [
        (CONTROLLER_CLASS, Some(controller)),
        (WIDGET_CLASS, Some(widget_proc)),
    ];
    classes.into_iter().all(|(name, proc)| unsafe {
        RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: proc,
            lpszClassName: name,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        }) != 0
    })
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

pub fn network_style() -> NetworkStyle {
    STYLE.get()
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
                        grab: POINT {
                            x: cursor.x - bounds.left,
                            y: cursor.y - bounds.top,
                        },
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

pub fn drag_group(bar: HWND, cursor: POINT, grab: POINT, media: bool, commit: bool) {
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
    let position =
        (area.axis.along(cursor) - area.axis.along(grab) - offset).clamp(area.first, area.last);
    if commit {
        let range = i64::from((area.last - area.first).max(1));
        let fraction = (i64::from(position - area.first) * i64::from(u16::MAX) / range) as u16;
        let position = (area.device, fraction);
        POSITION.set(Some(position));
        save_position(position);
    }
    place_group(area, position);
}

impl Area {
    fn media_offset(self) -> i32 {
        self.network.map_or(0, |block| block.length + self.gap)
    }

    fn bounds(self, block: Block, position: i32) -> RECT {
        self.axis
            .rect(position, block.across, block.length, block.thickness)
    }
}

fn place_group(area: Area, position: i32) {
    if let Some(block) = area.network {
        let style = match (area.axis, area.media.is_some()) {
            (Axis::Vertical, _) => NetworkStyle::Side,
            (_, true) => NetworkStyle::Compact,
            (_, false) => NetworkStyle::Full,
        };
        place_network(area.bar, area.bounds(block, position), style);
    } else {
        hide_network();
    }
    crate::music::taskbar::place_in_group(area.media.map(|block| {
        (
            area.bar,
            area.bounds(block, position + area.media_offset()),
            area.axis,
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

fn place_network(bar: HWND, bounds: RECT, style: NetworkStyle) {
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    unsafe {
        let mut hwnd = WIDGET.get();
        if hwnd.is_null() || IsWindow(hwnd) == 0 || GetWindow(hwnd, GW_OWNER) != bar {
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
                width,
                height,
                bar,
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }
            WIDGET.set(hwnd);
        }
        let shown = IsWindowVisible(hwnd) != 0;
        let existing = rect(hwnd);
        let same_size =
            existing.is_some_and(|r| r.right - r.left == width && r.bottom - r.top == height);
        let changed_style = STYLE.replace(style) != style;
        if !changed_style
            && shown
            && same_size
            && existing.is_some_and(|r| r.left == bounds.left && r.top == bounds.top)
        {
            return;
        }
        SetWindowPos(
            hwnd,
            HWND_TOP,
            bounds.left,
            bounds.top,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        if !shown || !same_size || changed_style {
            crate::net::widget::render(hwnd);
        }
        panel::follow(hwnd);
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
    unsafe {
        if IsWindowVisible(bar) == 0 {
            return None;
        }
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of_val(&info) as u32;
        if GetMonitorInfoW(
            MonitorFromWindow(bar, MONITOR_DEFAULTTONULL),
            &mut info.monitorInfo,
        ) == 0
        {
            return None;
        }
        let axis = Axis::of(screen);
        let tray = [
            w!("TrayNotifyWnd"),
            w!("ClockButton"),
            w!("TrayClockWClass"),
        ]
        .into_iter()
        .filter_map(|class| {
            let child = FindWindowExW(bar, null_mut(), class, null_mut());
            (IsWindowVisible(child) != 0).then(|| rect(child)).flatten()
        })
        .filter_map(|r| crate::net::tray_bounds::leading_edge(axis, screen, r))
        .min()
        .or_else(|| crate::net::tray_bounds::tray_edge(bar, screen))?;
        let dpi = GetDpiForWindow(bar).max(96) as i32;
        let (width, percent, show_network) = CONFIG.with_borrow(|c| {
            (
                i32::from(c.width),
                i32::from(c.widget_percent),
                c.show_widget,
            )
        });
        let monitor = info.monitorInfo.rcMonitor;
        let (cross_start, cross_end) = axis.across(screen);
        let (monitor_start, monitor_end) = axis.across(monitor);
        let visible = cross_end.min(monitor_end) - cross_start.max(monitor_start);
        let media = crate::music::taskbar::group_size(axis, dpi, cross_end - cross_start, visible);
        let network = (show_network && !RECOVERY_BLOCKED.get()).then_some((width, percent));
        let (start, _) = axis.span(screen);
        let measure = |slot| {
            layout_area(
                bar,
                screen,
                monitor,
                info.szDevice,
                slot,
                dpi,
                network,
                media,
            )
        };
        if axis == Axis::Vertical
            && let Some((task_start, task_end)) = side_task_buttons(bar, screen)
        {
            let trailing = measure((task_end, tray));
            if trailing.is_some_and(|area| area.media.is_some()) {
                return trailing;
            }
            let leading = measure((start, task_start.min(tray)));
            if leading.is_some_and(|area| area.media.is_some()) {
                return leading;
            }
            return trailing.or(leading);
        }
        measure((start, tray))
    }
}

fn side_task_buttons(bar: HWND, screen: RECT) -> Option<(i32, i32)> {
    let axis = Axis::Vertical;
    let (start, end) = axis.span(screen);
    let (left, right) = axis.across(screen);
    [w!("ReBarWindow32"), w!("MSTaskListWClass"), w!("Start")]
        .into_iter()
        .filter_map(|class| unsafe {
            let child = FindWindowExW(bar, null_mut(), class, null_mut());
            if IsWindowVisible(child) == 0 {
                return None;
            }
            let bounds = rect(child)?;
            let (top, bottom) = axis.span(bounds);
            let (child_left, child_right) = axis.across(bounds);
            let top = top.max(start);
            let bottom = bottom.min(end);
            (top < bottom && child_left < right && child_right > left).then_some((top, bottom))
        })
        .reduce(|(top, bottom), (next_top, next_bottom)| {
            (top.min(next_top), bottom.max(next_bottom))
        })
}

// Length runs along the taskbar and thickness runs across it.
fn layout_area(
    bar: HWND,
    screen: RECT,
    monitor: RECT,
    device: [u16; 32],
    slot: (i32, i32),
    dpi: i32,
    network: Option<(i32, i32)>,
    media: Option<(i32, i32)>,
) -> Option<Area> {
    let axis = Axis::of(screen);
    let scale = |value| (value * dpi + 48) / 96;
    let (start, end) = axis.span(screen);
    let (monitor_start, monitor_end) = axis.span(monitor);
    let first = slot.0.max(start).max(monitor_start) + scale(6);
    let edge = slot.1.min(end).min(monitor_end) - scale(6);
    let gap = scale(4);

    let (cross_start, cross_end) = axis.across(screen);
    let (monitor_start, monitor_end) = axis.across(monitor);
    let visible_start = cross_start.max(monitor_start);
    let visible_end = cross_end.min(monitor_end);
    let bar_thickness = cross_end - cross_start;
    let block = |length, thickness| Block {
        length,
        thickness,
        across: (cross_start + (bar_thickness - thickness) / 2)
            .clamp(visible_start, visible_end - thickness),
    };

    let network = network.and_then(|(width, percent)| {
        let widget_scale = |value| (value * dpi * percent + 4_800) / 9_600;
        let (length, thickness) = match axis {
            Axis::Horizontal => (
                widget_scale(width),
                widget_scale(WIDGET_HEIGHT).min(bar_thickness - scale(4)),
            ),
            Axis::Vertical => {
                let tile = scale(32).min(bar_thickness - scale(6));
                (tile, tile)
            }
        };
        (thickness >= scale(18) && thickness <= visible_end - visible_start)
            .then(|| block(length, thickness))
    });
    let compact_length = network.map_or(0, |block| match axis {
        Axis::Horizontal => block.length * 4 / 5,
        Axis::Vertical => block.length,
    });
    let media = media.and_then(|(preferred_length, thickness)| {
        let space = edge - first - network.map_or(0, |_| compact_length + gap);
        let length = match axis {
            Axis::Horizontal if preferred_length <= space => preferred_length,
            Axis::Vertical if space >= scale(95) => preferred_length.min(space),
            _ => return None,
        };
        (thickness <= visible_end - visible_start).then(|| block(length, thickness))
    });
    let network = network.map(|mut block| {
        if media.is_some() {
            block.length = compact_length;
        }
        block
    });
    let total = network.map_or(0, |block| block.length)
        + media.map_or(0, |block| block.length)
        + if network.is_some() && media.is_some() {
            gap
        } else {
            0
        };
    let last = edge - total;
    (total > 0 && last >= first).then_some(Area {
        bar,
        screen,
        axis,
        first,
        last,
        network,
        media,
        device,
        gap,
    })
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
            axis: Axis::Horizontal,
            network: None,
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

    #[test]
    fn top_and_bottom_keep_horizontal_sizes_and_clear_the_tray() {
        let monitor = Axis::Horizontal.rect(0, 0, 1440, 900);
        for top in [0, 852] {
            let bar = Axis::Horizontal.rect(0, top, 1440, 48);
            let idle = layout_area(
                null_mut(),
                bar,
                monitor,
                [0; 32],
                (0, 1250),
                96,
                Some((150, 75)),
                None,
            )
            .unwrap();
            let playing = layout_area(
                null_mut(),
                bar,
                monitor,
                [0; 32],
                (0, 1250),
                96,
                Some((150, 75)),
                Some((196, 40)),
            )
            .unwrap();
            let normal = idle.bounds(idle.network.unwrap(), idle.last);
            let compact = playing.bounds(playing.network.unwrap(), playing.last);
            let controls = playing.bounds(
                playing.media.unwrap(),
                playing.last + playing.media_offset(),
            );
            assert_eq!(normal.right - normal.left, 113);
            assert_eq!(compact.right - compact.left, 90);
            assert_eq!(controls.left - compact.right, 4);
            assert_eq!(controls.right, normal.right);
            assert_eq!(controls.right, 1244);
            assert!(normal.top >= bar.top && normal.bottom <= bar.bottom);
        }
    }

    #[test]
    fn side_taskbars_fit_the_square_tile_and_stacked_player_at_both_edges() {
        let monitor = Axis::Horizontal.rect(-1440, -100, 1440, 900);
        for left in [-1440, -50] {
            let bar = Axis::Vertical.rect(-100, left, 900, 50);
            let idle = layout_area(
                null_mut(),
                bar,
                monitor,
                [1; 32],
                (-100, 630),
                96,
                Some((320, 150)),
                None,
            )
            .unwrap();
            let active = layout_area(
                null_mut(),
                bar,
                monitor,
                [1; 32],
                (-100, 630),
                96,
                Some((320, 150)),
                Some((200, 40)),
            )
            .unwrap();
            assert_eq!(active.axis, Axis::Vertical);
            let tile = active.bounds(active.network.unwrap(), active.last);
            let controls =
                active.bounds(active.media.unwrap(), active.last + active.media_offset());
            assert_eq!(tile.right - tile.left, 32);
            assert_eq!(tile.bottom - tile.top, 32);
            assert_eq!(controls.top - tile.bottom, 4);
            assert_eq!(controls.bottom, idle.last + 32);
            assert_eq!(controls.bottom, 624);
            assert!(controls.left >= bar.left && controls.right <= bar.right);
            assert_eq!(position_in(active, Some((active.device, 0))), active.first);
        }
    }

    #[test]
    fn a_short_vertical_slot_keeps_the_network_tile() {
        let monitor = Axis::Horizontal.rect(0, 0, 800, 500);
        let bar = Axis::Vertical.rect(0, 0, 500, 48);
        let area = layout_area(
            null_mut(),
            bar,
            monitor,
            [0; 32],
            (0, 120),
            96,
            Some((150, 75)),
            Some((200, 40)),
        )
        .unwrap();
        assert!(area.media.is_none());
        assert_eq!(area.network.unwrap().length, 32);
    }

    #[test]
    fn a_side_player_shortens_to_fit_between_apps_and_the_tray() {
        let monitor = Axis::Horizontal.rect(0, 0, 1440, 800);
        let bar = Axis::Vertical.rect(0, 0, 800, 48);
        let area = layout_area(
            null_mut(),
            bar,
            monitor,
            [0; 32],
            (434, 580),
            96,
            Some((150, 75)),
            Some((160, 40)),
        )
        .unwrap();
        let media = area.bounds(area.media.unwrap(), area.last + area.media_offset());
        assert_eq!(media.top, 476);
        assert_eq!(media.bottom, 574);
        assert_eq!(area.last, 440);
    }

    #[test]
    fn native_windows_reflow_through_all_taskbar_edges() {
        use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MONITORINFO};

        struct Fixture(HWND);
        impl Drop for Fixture {
            fn drop(&mut self) {
                crate::music::taskbar::close();
                unsafe { DestroyWindow(self.0) };
            }
        }

        unsafe {
            let instance = GetModuleHandleW(null_mut());
            assert!(register_windows(instance));
            assert!(!crate::music::taskbar::create().is_null());
            let host = Fixture(CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                null_mut(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            ));
            assert!(!host.0.is_null());
            let tray_class = WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(DefWindowProcW),
                lpszClassName: w!("TrayNotifyWnd"),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&tray_class), 0);
            let tray = CreateWindowExW(
                0,
                w!("TrayNotifyWnd"),
                null_mut(),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                1,
                1,
                host.0,
                null_mut(),
                instance,
                null_mut(),
            );
            assert!(!tray.is_null());
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            assert_ne!(
                GetMonitorInfoW(
                    MonitorFromWindow(host.0, MONITOR_DEFAULTTOPRIMARY),
                    &mut info
                ),
                0
            );
            let screen = info.rcMonitor;
            let thickness = (48 * GetDpiForWindow(host.0).max(96) as i32 + 48) / 96;
            for (axis, far_edge) in [
                (Axis::Horizontal, true),
                (Axis::Horizontal, false),
                (Axis::Vertical, false),
                (Axis::Vertical, true),
            ] {
                let (start, end) = axis.span(screen);
                let (near, far) = axis.across(screen);
                let cross = if far_edge { far - thickness } else { near };
                let bar = axis.rect(start, cross, end - start, thickness);
                assert_ne!(
                    SetWindowPos(
                        host.0,
                        HWND_BOTTOM,
                        bar.left,
                        bar.top,
                        bar.right - bar.left,
                        bar.bottom - bar.top,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW
                    ),
                    0
                );
                let tray_bounds =
                    axis.rect(end - start - thickness * 2, 0, thickness * 2, thickness);
                assert_ne!(
                    SetWindowPos(
                        tray,
                        null_mut(),
                        tray_bounds.left,
                        tray_bounds.top,
                        tray_bounds.right - tray_bounds.left,
                        tray_bounds.bottom - tray_bounds.top,
                        SWP_NOACTIVATE | SWP_NOZORDER
                    ),
                    0
                );
                crate::music::taskbar::SNAPSHOT.with_borrow_mut(|state| state.playing = false);
                let idle = area(host.0).unwrap();
                place_group(idle, idle.last);
                let idle_widget = rect(visible_widget()).unwrap();
                crate::music::taskbar::SNAPSHOT.with_borrow_mut(|state| state.playing = true);
                let active = area(host.0).unwrap();
                place_group(active, active.last);
                let network = rect(visible_widget()).unwrap();
                let media = crate::music::taskbar::test_visible_widget().unwrap();
                let (a, b) = axis.span(network);
                let (idle_a, idle_b) = axis.span(idle_widget);
                assert_eq!(axis.span(media).0 - b, active.gap);
                assert!(axis.span(media).1 < end - thickness * 2);
                assert_eq!(crate::music::taskbar::axis(), axis);
                match axis {
                    Axis::Horizontal => assert!(b - a < idle_b - idle_a),
                    Axis::Vertical => {
                        assert_eq!(b - a, idle_b - idle_a);
                        assert_eq!(network.right - network.left, network.bottom - network.top);
                        assert!(media.bottom - media.top > media.right - media.left);
                    }
                }
                for widget in [network, media] {
                    let (a, b) = axis.across(widget);
                    assert!(a >= cross && b <= cross + thickness);
                }
                crate::music::taskbar::SNAPSHOT.with_borrow_mut(|state| state.playing = false);
                place_group(idle, idle.last);
                assert!(crate::music::taskbar::test_visible_widget().is_none());
            }
        }
    }
}
