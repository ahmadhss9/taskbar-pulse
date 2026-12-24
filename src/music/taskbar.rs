use crate::music::{
    config::{CONFIG, Theme, wide},
    media::{self, Request, Snapshot},
    settings, tooltip, volume, widget,
};
use crate::taskbar_axis::Axis;
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
    sync::mpsc::{Receiver, Sender},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{GetDC, GetPixel, InvalidateRect, ReleaseDC},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::{
                KeyboardAndMouse::{ReleaseCapture, SetCapture},
                Touch::{
                    CloseGestureInfoHandle, GESTURECONFIG, GESTUREINFO, GID_ZOOM, GetGestureInfo,
                    SetGestureConfig,
                },
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

const CONTROLLER_CLASS: *const u16 = w!("TaskbarMediaNetSpeed.MediaController");
const WIDGET_CLASS: *const u16 = w!("TaskbarMediaNetSpeed.MediaWidget");
pub const APPLY: u32 = WM_APP + 3;
const VOLUME_FEEDBACK_TIMER: usize = 2;
const FIRST_THEME_COMMAND: usize = 10;
const GC_ZOOM: u32 = 1;

#[derive(Clone, Copy)]
struct Backdrop {
    bar: HWND,
    rect: RECT,
    rgb: Option<u32>,
}

#[derive(Clone, Copy)]
struct Press {
    start: POINT,
    grab: POINT,
    target: Option<widget::Target>,
    moved: bool,
    seek: Option<Seek>,
}

#[derive(Clone, Copy)]
struct Seek {
    key: usize,
    revision: u64,
    fraction: f64,
}

thread_local! {
    static AXIS: Cell<Axis> = const { Cell::new(Axis::Horizontal) };
    static WIDGET: Cell<HWND> = const { Cell::new(null_mut()) };
    static CONTROLLER: Cell<HWND> = const { Cell::new(null_mut()) };
    static SHELL_CREATED: Cell<u32> = const { Cell::new(0) };
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
    static PINCH_DISTANCE: Cell<Option<u64>> = const { Cell::new(None) };
    static BACKDROP: Cell<Option<Backdrop>> = const { Cell::new(None) };
    static MEDIA: RefCell<Option<(Sender<Request>, Receiver<Snapshot>)>> = const { RefCell::new(None) };
    pub static SNAPSHOT: RefCell<Snapshot> = RefCell::new(Snapshot::default());
}

pub fn create() -> HWND {
    unsafe {
        if !settings::register() {
            return null_mut();
        }
        let instance = GetModuleHandleW(null());
        let classes: [(*const u16, WNDPROC); 2] = [
            (CONTROLLER_CLASS, Some(controller)),
            (WIDGET_CLASS, Some(widget_proc)),
        ];
        for (name, proc) in classes {
            if RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: proc,
                lpszClassName: name,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            }) == 0
            {
                return null_mut();
            }
        }
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROLLER_CLASS,
            w!("Taskbar Music"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    }
}

pub fn open_settings() {
    let hwnd = CONTROLLER.get();
    if !hwnd.is_null() {
        settings::open(hwnd);
    }
}

pub fn close() {
    let hwnd = CONTROLLER.get();
    if !hwnd.is_null() {
        unsafe { DestroyWindow(hwnd) };
    }
}

pub fn axis() -> Axis {
    AXIS.get()
}

pub fn dragging() -> bool {
    PRESS.get().is_some_and(|press| press.moved)
}

unsafe extern "system" fn controller(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                CONTROLLER.set(hwnd);
                SHELL_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
                MEDIA.replace(Some(media::connect(hwnd as usize)));
                if SetTimer(hwnd, 1, 1000, None) == 0 {
                    return -1;
                }
            }
            WM_TIMER => {
                let (playing, timeline) =
                    SNAPSHOT.with_borrow(|state| (state.playing, state.timeline.is_some()));
                if playing && !WIDGET.get().is_null() && IsWindowVisible(WIDGET.get()) != 0 {
                    let waves_changed = volume::refresh();
                    if waves_changed || timeline {
                        repaint();
                    }
                }
            }
            WM_DISPLAYCHANGE => crate::net::taskbar::relayout(),
            m if m != 0 && m == SHELL_CREATED.get() => {
                BACKDROP.set(None);
                crate::net::taskbar::relayout();
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED | APPLY => {
                BACKDROP.set(None);
                crate::net::taskbar::relayout();
                repaint();
            }
            media::READY => {
                let was_playing = SNAPSHOT.with_borrow(|state| state.playing);
                MEDIA.with_borrow(|media| {
                    if let Some((_, inbox)) = media {
                        SNAPSHOT.with_borrow_mut(|state| {
                            for mut next in inbox.try_iter() {
                                if next.selected == state.selected {
                                    std::mem::swap(&mut state.icon, &mut next.icon);
                                }
                                *state = next;
                            }
                        });
                    }
                });

                if !was_playing && SNAPSHOT.with_borrow(|state| state.playing) {
                    volume::refresh();
                }
                crate::net::taskbar::relayout();
                repaint();
            }
            WM_DESTROY => {
                CONTROLLER.set(null_mut());
                MEDIA.take();
                let widget = WIDGET.get();
                if !widget.is_null() {
                    DestroyWindow(widget);
                }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn repaint() {
    if !WIDGET.get().is_null() {
        unsafe { InvalidateRect(WIDGET.get(), null(), 0) };
    }
}

fn send(request: Request) {
    MEDIA.with_borrow(|media| {
        if let Some((outbox, _)) = media {
            let _ = outbox.send(request);
        }
    });
}

unsafe extern "system" fn widget_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let config = GESTURECONFIG {
                    dwID: GID_ZOOM,
                    dwWant: GC_ZOOM,
                    dwBlock: 0,
                };
                SetGestureConfig(hwnd, 0, 1, &config, std::mem::size_of_val(&config) as u32);
            }
            WM_PAINT => widget::paint(hwnd),
            WM_MOUSEWHEEL | WM_POINTERWHEEL => {
                if widget::target(hwnd, message_point(lp)) == Some(widget::Target::Volume) {
                    let delta = ((wp >> 16) as i16) as f32;
                    adjust_volume(hwnd, delta / f32::from(WHEEL_DELTA as u16) * 2.0);
                } else {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
            }
            WM_GESTURE => {
                if !handle_pinch(hwnd, lp) {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
            }
            WM_TIMER if wp == tooltip::TIMER => {
                KillTimer(hwnd, tooltip::TIMER);
                if PRESS.get().is_none()
                    && let Some(point) = cursor()
                {
                    widget::show_tooltip(hwnd, point);
                }
            }
            WM_TIMER if wp == VOLUME_FEEDBACK_TIMER => {
                if volume::feedback().is_none() {
                    KillTimer(hwnd, VOLUME_FEEDBACK_TIMER);
                    volume::clear_feedback();
                    repaint();
                }
            }
            WM_ERASEBKGND => return 1,
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_DPICHANGED => {
                PostMessageW(CONTROLLER.get(), WM_DISPLAYCHANGE, 0, 0);
            }
            WM_LBUTTONDOWN => {
                tooltip::hide(hwnd);
                if let Some(bounds) = rect(hwnd) {
                    let local = message_point(lp);
                    let cursor = POINT {
                        x: bounds.left + local.x,
                        y: bounds.top + local.y,
                    };
                    let target = widget::target(hwnd, cursor);
                    let seek = (target == Some(widget::Target::Timeline))
                        .then(|| begin_seek(hwnd, cursor))
                        .flatten();
                    PRESS.set(Some(Press {
                        start: cursor,
                        grab: local,
                        target,
                        moved: false,
                        seek,
                    }));
                    SetCapture(hwnd);
                    if seek.is_some() {
                        repaint();
                    }
                }
            }
            WM_MOUSEMOVE => {
                if let Some(cursor) = cursor() {
                    if let Some(mut press) = PRESS.get() {
                        if press.target == Some(widget::Target::Timeline) {
                            if let (Some(seek), Some(fraction)) =
                                (press.seek.as_mut(), widget::seek_fraction(hwnd, cursor))
                            {
                                seek.fraction = fraction;
                                PRESS.set(Some(press));
                                repaint();
                            }
                        } else {
                            let drag_threshold = match axis() {
                                Axis::Horizontal => GetSystemMetrics(SM_CXDRAG),
                                Axis::Vertical => GetSystemMetrics(SM_CYDRAG),
                            };
                            press.moved |= (axis().along(press.start) - axis().along(cursor)).abs()
                                >= drag_threshold;
                            PRESS.set(Some(press));
                            if press.moved {
                                crate::net::taskbar::drag_group(
                                    GetWindow(hwnd, GW_OWNER),
                                    cursor,
                                    press.grab,
                                    true,
                                    false,
                                );
                            }
                        }
                    }
                    widget::hover(hwnd, widget::target(hwnd, cursor));
                    if PRESS.get().is_none() && tooltip::active() {
                        widget::show_tooltip(hwnd, cursor);
                    }
                }
            }
            WM_MOUSELEAVE => widget::hover(hwnd, None),
            WM_LBUTTONUP => {
                let press = PRESS.replace(None);
                ReleaseCapture();
                if let (Some(press), Some(cursor)) = (press, cursor()) {
                    if let Some(seek) = press.seek {
                        if let Some(fraction) = widget::seek_fraction(hwnd, cursor) {
                            send(Request::Seek(seek.key, seek.revision, fraction));
                        }
                        repaint();
                    } else if press.moved {
                        crate::net::taskbar::drag_group(
                            GetWindow(hwnd, GW_OWNER),
                            cursor,
                            press.grab,
                            true,
                            true,
                        );
                        crate::net::taskbar::relayout();
                    } else if press.target == widget::target(hwnd, cursor) {
                        match press.target {
                            Some(widget::Target::Transport(action)) => {
                                SNAPSHOT.with_borrow(|state| {
                                    if let Some(key) = state.selected
                                        && state.enabled(action)
                                    {
                                        send(Request::Control(key, action));
                                    }
                                });
                            }
                            Some(widget::Target::Source) => source_menu(hwnd),
                            _ => {}
                        }
                    }
                }
            }
            WM_CAPTURECHANGED => {
                if let Some(press) = PRESS.replace(None) {
                    if press.seek.is_some() {
                        repaint();
                    }
                    if press.moved {
                        crate::net::taskbar::relayout();
                    }
                }
            }
            WM_RBUTTONUP => {
                tooltip::hide(hwnd);
                context_menu(hwnd);
            }
            WM_NCDESTROY => {
                if WIDGET.get() == hwnd {
                    WIDGET.set(null_mut());
                    PINCH_DISTANCE.set(None);
                    volume::clear();
                    widget::hover(hwnd, None);
                    tooltip::destroy(hwnd);
                }
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn message_point(value: LPARAM) -> POINT {
    POINT {
        x: i32::from(value as i16),
        y: i32::from((value >> 16) as i16),
    }
}

fn begin_seek(hwnd: HWND, cursor: POINT) -> Option<Seek> {
    let fraction = widget::seek_fraction(hwnd, cursor)?;
    SNAPSHOT.with_borrow(|state| {
        if !state.timeline.as_ref()?.seekable() {
            return None;
        }
        Some(Seek {
            key: state.selected?,
            revision: state.revision,
            fraction,
        })
    })
}

pub fn seek_preview() -> Option<f64> {
    let seek = PRESS.get()?.seek?;
    SNAPSHOT.with_borrow(|state| {
        (state.selected == Some(seek.key) && state.revision == seek.revision)
            .then_some(seek.fraction)
    })
}

fn adjust_volume(hwnd: HWND, delta: f32) {
    if PRESS.get().is_none() && volume::adjust(delta) {
        tooltip::hide(hwnd);
        unsafe { SetTimer(hwnd, VOLUME_FEEDBACK_TIMER, volume::FEEDBACK_MS, None) };
        repaint();
    }
}

fn handle_pinch(hwnd: HWND, lp: LPARAM) -> bool {
    let handle = lp as _;
    let mut info = GESTUREINFO {
        cbSize: std::mem::size_of::<GESTUREINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetGestureInfo(handle, &mut info) == 0 || info.dwID != GID_ZOOM {
            return false;
        }
        let distance = info.ullArguments;
        if info.dwFlags & GF_BEGIN != 0 {
            let center = POINT {
                x: i32::from(info.ptsLocation.x),
                y: i32::from(info.ptsLocation.y),
            };
            let over_speaker = widget::target(hwnd, center) == Some(widget::Target::Volume);
            PINCH_DISTANCE.set((over_speaker && distance > 0).then_some(distance));
            if PINCH_DISTANCE.get().is_none() {
                return false;
            }
        }
        let Some(previous) = PINCH_DISTANCE.get() else {
            return false;
        };
        if distance > 0 {
            let change = ((distance as f32 / previous as f32).ln() * 48.0).clamp(-15.0, 15.0);
            adjust_volume(hwnd, change);
            PINCH_DISTANCE.set(Some(distance));
        }
        if info.dwFlags & GF_END != 0 {
            PINCH_DISTANCE.set(None);
        }
        CloseGestureInfoHandle(handle);
    }
    true
}

fn source_menu(widget: HWND) {
    let (choices, selected, manual, ready) = SNAPSHOT.with_borrow(|state| {
        (
            state
                .sources
                .iter()
                .map(|source| (source.key, source.name.clone()))
                .collect::<Vec<_>>(),
            state.selected,
            state.manual,
            state.ready,
        )
    });
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        if choices.is_empty() {
            let label = if ready {
                w!("No controllable media apps")
            } else {
                w!("Connecting to Windows media")
            };
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, label);
        } else {
            AppendMenuW(
                menu,
                MF_STRING | if manual { 0 } else { MF_CHECKED },
                1,
                w!("Follow Windows"),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            for (index, (key, name)) in choices.iter().enumerate() {
                let duplicate = choices.iter().filter(|(_, other)| other == name).count() > 1;
                let text = if duplicate {
                    format!("{name} ({})", index + 1)
                } else {
                    name.clone()
                };
                let label = wide(text.replace('&', "&&"));
                AppendMenuW(
                    menu,
                    MF_STRING
                        | if Some(*key) == selected {
                            MF_CHECKED
                        } else {
                            0
                        },
                    index + 2,
                    label.as_ptr(),
                );
            }
        }
        let chosen = show_menu(menu, widget, true);
        if chosen == 1 {
            send(Request::Select(None));
        } else if chosen >= 2
            && let Some((key, _)) = choices.get(chosen as usize - 2)
        {
            send(Request::Select(Some(*key)));
        }
    }
}

fn context_menu(widget: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, 1, w!("Media Settings"));
        AppendMenuW(menu, MF_STRING, 5, w!("Combined Settings"));
        AppendMenuW(menu, MF_STRING, 2, w!("Media apps"));
        let themes = CreatePopupMenu();
        if !themes.is_null() {
            let selected = CONFIG.with_borrow(|c| c.theme);
            for (i, theme) in Theme::ALL.into_iter().enumerate() {
                let label = wide(theme.label());
                let flags = MF_STRING | if selected == theme { MF_CHECKED } else { 0 };
                AppendMenuW(themes, flags, FIRST_THEME_COMMAND + i, label.as_ptr());
            }
            if AppendMenuW(menu, MF_POPUP, themes as usize, w!("Theme")) == 0 {
                DestroyMenu(themes);
            }
        }
        AppendMenuW(menu, MF_STRING, 3, w!("Reset placement"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 4, w!("Exit"));
        let choice = show_menu(menu, widget, false);
        match choice {
            1 => settings::open(CONTROLLER.get()),
            2 => source_menu(widget),
            3 => crate::net::taskbar::reset_position(),
            4 | 5 => {
                let msg = if choice == 4 {
                    WM_CLOSE
                } else {
                    crate::net::taskbar::OPEN_SHARED_SETTINGS
                };
                PostMessageW(crate::net::taskbar::controller_window(), msg, 0, 0);
            }
            id if id as usize >= FIRST_THEME_COMMAND => {
                if let Some(&theme) = Theme::ALL.get(id as usize - FIRST_THEME_COMMAND) {
                    let mut next = CONFIG.with_borrow(Clone::clone);
                    next.theme = theme;
                    if let Err(error) = next.save() {
                        let message = wide(format!("Could not save the theme. {error}"));
                        MessageBoxW(
                            CONTROLLER.get(),
                            message.as_ptr(),
                            w!("Taskbar Music"),
                            MB_OK | MB_ICONWARNING,
                        );
                    } else {
                        CONFIG.replace(next);
                        repaint();
                    }
                }
            }
            _ => {}
        }
    }
}

unsafe fn show_menu(menu: HMENU, widget: HWND, anchored: bool) -> i32 {
    unsafe {
        let owner = CONTROLLER.get();
        SetForegroundWindow(owner);
        let point = if anchored {
            rect(widget).map(|r| POINT {
                x: r.left,
                y: r.top,
            })
        } else {
            cursor()
        }
        .unwrap_or_default();
        let y_flag = if anchored { TPM_BOTTOMALIGN } else { 0 };
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | y_flag,
            point.x,
            point.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(menu);
        choice
    }
}

pub fn group_size(axis: Axis, dpi: i32, cross_size: i32, visible: i32) -> Option<(i32, i32)> {
    if !SNAPSHOT.with_borrow(|state| state.playing) {
        return None;
    }
    let scale = |value: i32| (value * dpi + 48) / 96;
    let (width, percent) = CONFIG.with_borrow(|c| (i32::from(c.width), i32::from(c.scale)));
    let thickness = (scale(widget::HEIGHT) * percent / 100).min(cross_size - scale(6));
    let (length, minimum) = match axis {
        Axis::Horizontal => (scale(width) * percent / 100, scale(15)),
        Axis::Vertical => ((thickness * 4).max(scale(95)), scale(20)),
    };
    (thickness >= minimum && visible >= thickness).then_some((length, thickness))
}

pub fn place_in_group(placement: Option<(HWND, RECT, Axis)>) {
    unsafe {
        let mut hwnd = WIDGET.get();
        let Some((bar, bounds, axis)) = placement else {
            if !hwnd.is_null() && IsWindowVisible(hwnd) != 0 {
                widget::hover(hwnd, None);
                tooltip::hide(hwnd);
                ShowWindow(hwnd, SW_HIDE);
            }
            return;
        };
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if hwnd.is_null() || IsWindow(hwnd) == 0 || GetWindow(hwnd, GW_OWNER) != bar {
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                WIDGET_CLASS,
                w!("Taskbar Music"),
                WS_POPUP,
                0,
                0,
                width,
                height,
                bar,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return;
            }
            WIDGET.set(hwnd);
        }
        let changed_axis = AXIS.replace(axis) != axis;
        if changed_axis {
            widget::hover(hwnd, None);
            tooltip::hide(hwnd);
        }
        place(hwnd, bar, bounds, axis, changed_axis);
    }
}

pub fn background_color() -> Option<u32> {
    BACKDROP.get().and_then(|backdrop| backdrop.rgb)
}

fn update_backdrop(bar: HWND, widget_bounds: RECT, axis: Axis) {
    let Some(bounds) = rect(bar) else { return };
    if BACKDROP.get().is_some_and(|old| {
        old.bar == bar
            && old.rect.left == bounds.left
            && old.rect.right == bounds.right
            && old.rect.top == bounds.top
            && old.rect.bottom == bounds.bottom
    }) {
        return;
    }
    let mut colors = [0u32; 12];
    let mut count = 0;
    let (start, end) = axis.span(bounds);
    let (widget_start, widget_end) = axis.span(widget_bounds);
    let (cross_start, cross_end) = axis.across(bounds);
    let thickness = cross_end - cross_start;
    unsafe {
        let screen = GetDC(null_mut());
        if !screen.is_null() {
            let offsets = [thickness / 5, thickness * 2 / 5, thickness * 3 / 4];
            for offset in offsets {
                for sample in [
                    widget_start - offset,
                    widget_start - thickness - offset,
                    widget_end + offset,
                    widget_end + thickness + offset,
                ] {
                    if sample <= start || sample >= end {
                        continue;
                    }
                    let point = axis.point(sample, cross_start + thickness / 6);
                    let hit = WindowFromPoint(point);
                    if hit != bar && GetAncestor(hit, GA_ROOT) != bar {
                        continue;
                    }
                    let bgr = GetPixel(screen, point.x, point.y);
                    if bgr != u32::MAX {
                        colors[count] =
                            ((bgr & 255) << 16) | (bgr & 0x00ff00) | ((bgr >> 16) & 255);
                        count += 1;
                    }
                }
            }
            ReleaseDC(null_mut(), screen);
        }
    }
    let rgb = if count >= 2 {
        colors[..count]
            .sort_unstable_by_key(|rgb| (rgb >> 16) * 3 + (rgb >> 8 & 255) * 6 + (rgb & 255));
        Some(colors[count / 2])
    } else {
        None
    };
    BACKDROP.set(Some(Backdrop {
        bar,
        rect: bounds,
        rgb,
    }));
    repaint();
}

fn place(hwnd: HWND, bar: HWND, bounds: RECT, axis: Axis, changed_axis: bool) {
    update_backdrop(bar, bounds, axis);
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    unsafe {
        let existing = rect(hwnd);
        let same_size =
            existing.is_some_and(|r| r.right - r.left == width && r.bottom - r.top == height);
        let shown = IsWindowVisible(hwnd) != 0;
        if !changed_axis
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
        if !shown || !same_size || changed_axis {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

pub fn rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    (!hwnd.is_null() && unsafe { GetWindowRect(hwnd, &mut r) } != 0).then_some(r)
}

fn cursor() -> Option<POINT> {
    let mut p = POINT::default();
    (unsafe { GetCursorPos(&mut p) } != 0).then_some(p)
}

#[cfg(test)]
pub fn test_visible_widget() -> Option<RECT> {
    let hwnd = WIDGET.get();
    (unsafe { IsWindowVisible(hwnd) } != 0)
        .then(|| rect(hwnd))
        .flatten()
}
