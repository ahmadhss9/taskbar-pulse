use crate::net::{
    network::MONITOR,
    panel_view::{self, HEIGHT, WIDTH},
    session::SESSION,
    taskbar,
};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::DRAWITEMSTRUCT,
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{EnableWindow, SetFocus},
            WindowsAndMessaging::*,
        },
    },
    w,
};

const RESET: usize = 100;
const PREVIOUS: usize = 101;
const REANCHOR: u32 = WM_APP + 6;

thread_local! {
    static PANEL: Cell<HWND> = const { Cell::new(null_mut()) };
    static HISTORY: Cell<bool> = const { Cell::new(false) };
    static SHOW_CREDIT: Cell<bool> = const { Cell::new(false) };
    static CONFIRMING: Cell<bool> = const { Cell::new(false) };
    static FOLLOW_WIDGET: Cell<bool> = const { Cell::new(false) };
    static NATIVE_CORNERS: Cell<bool> = const { Cell::new(false) };
}

pub fn register() -> bool {
    unsafe {
        RegisterClassW(&WNDCLASSW {
            hInstance: GetModuleHandleW(null_mut()),
            lpszClassName: w!("NetSpeed.Statistics"),
            lpfnWndProc: Some(window_proc),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        }) != 0
    }
}

pub fn toggle(owner: HWND, anchor: HWND) {
    if visible() {
        hide();
        return;
    }
    open(owner, anchor);
}

pub fn open(owner: HWND, anchor: HWND) {
    unsafe {
        let mut panel = PANEL.get();
        if panel.is_null() {
            panel = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("NetSpeed.Statistics"),
                w!("NetSpeed statistics"),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                WIDTH,
                HEIGHT,
                owner,
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            if panel.is_null() {
                return;
            }
            NATIVE_CORNERS.set(
                DwmSetWindowAttribute(
                    panel,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    (&DWMWCP_ROUND as *const i32).cast(),
                    size_of::<i32>() as u32,
                ) >= 0,
            );
            PANEL.set(panel);
        }
        CONFIRMING.set(false);
        show_history(false);
        FOLLOW_WIDGET.set(!anchor.is_null());
        layout(panel, anchor, true);
        SetForegroundWindow(panel);
        refresh();
    }
}

pub fn follow(anchor: HWND) {
    if visible() && FOLLOW_WIDGET.get() {
        unsafe {
            let panel = PANEL.get();
            if anchor.is_null() {
                hide();
            } else {
                layout(panel, anchor, false);
            }
        }
    }
}

pub fn refresh() {
    if visible() {
        unsafe {
            EnableWindow(
                GetDlgItem(PANEL.get(), PREVIOUS as i32),
                (CONFIRMING.get() || SESSION.with_borrow(|s| s.previous.is_some())) as i32,
            );
            InvalidateRect(PANEL.get(), null_mut(), 0);
        }
    }
}

fn visible() -> bool {
    let panel = PANEL.get();
    !panel.is_null() && unsafe { IsWindowVisible(panel) } != 0
}

pub fn request_reset(owner: HWND, anchor: HWND) {
    if !visible() {
        open(owner, anchor);
    }
    if visible() {
        set_confirmation(true);
        unsafe { SetFocus(GetDlgItem(PANEL.get(), PREVIOUS as i32)) };
    }
}

fn finish_reset() {
    if SESSION.with_borrow_mut(|session| session.reset()) {
        MONITOR.with_borrow_mut(|monitor| {
            monitor.reset_baseline();
            monitor.history.clear();
        });
        HISTORY.set(false);
    }
    set_confirmation(false);
}

fn show_history(previous: bool) {
    HISTORY.set(previous);
    SHOW_CREDIT.set(false);
    update_buttons();
}

fn set_confirmation(confirming: bool) {
    CONFIRMING.set(confirming);
    update_buttons();
    refresh();
}

fn hide() {
    CONFIRMING.set(false);
    unsafe { ShowWindow(PANEL.get(), SW_HIDE) };
}

pub fn handle_keys(message: &MSG) -> bool {
    let panel = PANEL.get();
    if !(WM_KEYFIRST..=WM_KEYLAST).contains(&message.message) || !visible() {
        return false;
    }
    unsafe {
        if message.hwnd != panel && IsChild(panel, message.hwnd) == 0 {
            return false;
        }
        if message.message == WM_KEYDOWN && message.wParam == 27 {
            if CONFIRMING.get() {
                set_confirmation(false);
            } else {
                hide();
            }
            return true;
        }
        IsDialogMessageW(panel, message) != 0
    }
}

fn update_buttons() {
    let panel = PANEL.get();
    if !panel.is_null() {
        unsafe {
            SetWindowTextW(
                GetDlgItem(panel, PREVIOUS as i32),
                if CONFIRMING.get() {
                    w!("Keep session")
                } else if HISTORY.get() {
                    w!("Current session")
                } else {
                    w!("Previous session")
                },
            );
            SetWindowTextW(
                GetDlgItem(panel, RESET as i32),
                if CONFIRMING.get() {
                    w!("Reset now")
                } else {
                    w!("Reset session")
                },
            );
        }
    }
}

unsafe fn layout(panel: HWND, anchor: HWND, reveal: bool) {
    unsafe {
        let monitor = MonitorFromWindow(anchor, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        let work = info.rcWork;
        let dpi = if anchor.is_null() {
            GetDpiForWindow(FindWindowW(w!("Shell_TrayWnd"), null_mut()))
        } else {
            GetDpiForWindow(anchor)
        }
        .max(96);
        let scale = |value| value * dpi as i32 / 96;
        let width = scale(WIDTH).min(work.right - work.left);
        let height = scale(HEIGHT).min(work.bottom - work.top);
        if width <= 0 || height <= 0 {
            return;
        }
        let rect = taskbar::rect(anchor).unwrap_or(RECT {
            left: work.right - scale(12),
            right: work.right - scale(12),
            top: work.bottom,
            bottom: work.bottom,
        });
        let bar = taskbar::rect(GetWindow(anchor, GW_OWNER));
        let side = bar.filter(|bar| {
            crate::taskbar_axis::Axis::of(*bar) == crate::taskbar_axis::Axis::Vertical
        });
        let gap = scale(8);
        let (x, y) = if let Some(bar) = side {
            let left = bar.left + bar.right < info.rcMonitor.left + info.rcMonitor.right;
            let x = if left {
                bar.right + gap
            } else {
                bar.left - gap - width
            };
            (x, rect.top + (rect.bottom - rect.top - height) / 2)
        } else {
            let x = rect.left + (rect.right - rect.left - width) / 2;
            let above = rect.top - gap - height;
            (
                x,
                if above >= work.top {
                    above
                } else {
                    rect.bottom + gap
                },
            )
        };
        let x = x.clamp(work.left, work.right - width);
        let y = y.clamp(work.top, work.bottom - height);
        let resized = taskbar::rect(panel)
            .is_none_or(|old| old.right - old.left != width || old.bottom - old.top != height);
        SetWindowPos(
            panel,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | if reveal { SWP_SHOWWINDOW } else { SWP_NOZORDER },
        );
        if resized || reveal {
            resize_controls(panel, width, height, dpi);
        }
    }
}

fn resize_controls(panel: HWND, width: i32, height: i32, dpi: u32) {
    unsafe {
        if !NATIVE_CORNERS.get() {
            let corner = (18 * dpi / 96) as i32;
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, corner, corner);
            if SetWindowRgn(panel, region, 1) == 0 {
                DeleteObject(region);
            }
        }
        for (id, button_x, button_w) in [(PREVIOUS, 16, 132), (RESET, 228, 116)] {
            MoveWindow(
                GetDlgItem(panel, id as i32),
                width * button_x / WIDTH,
                height * 383 / HEIGHT,
                width * button_w / WIDTH,
                height * 26 / HEIGHT,
                1,
            );
        }
    }
}

fn chart_at(hwnd: HWND, x: i32, y: i32) -> Option<RECT> {
    if HISTORY.get() || CONFIRMING.get() {
        return None;
    }
    let mut client = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
        return None;
    }
    let graph = panel_view::chart_bounds(client);
    ((graph.left..graph.right).contains(&x) && (graph.top..graph.bottom).contains(&y))
        .then_some(graph)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                for (id, label) in [
                    (RESET, w!("Reset session")),
                    (PREVIOUS, w!("Previous session")),
                ] {
                    let button = CreateWindowExW(
                        0,
                        w!("BUTTON"),
                        label,
                        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                        0,
                        0,
                        0,
                        0,
                        hwnd,
                        id as HMENU,
                        GetModuleHandleW(null_mut()),
                        null_mut(),
                    );
                    SendMessageW(
                        button,
                        WM_SETFONT,
                        GetStockObject(DEFAULT_GUI_FONT) as WPARAM,
                        1,
                    );
                }
            }
            WM_PAINT => panel_view::paint(hwnd, HISTORY.get(), CONFIRMING.get(), SHOW_CREDIT.get()),
            WM_LBUTTONUP => {
                if let Some(graph) =
                    chart_at(hwnd, i32::from(lp as i16), i32::from((lp >> 16) as i16))
                {
                    SHOW_CREDIT.set(!SHOW_CREDIT.get());
                    InvalidateRect(hwnd, &graph, 0);
                }
            }
            WM_SETCURSOR if wp == hwnd as WPARAM && (lp as u16) == HTCLIENT as u16 => {
                let mut point = POINT::default();
                if GetCursorPos(&mut point) != 0
                    && ScreenToClient(hwnd, &mut point) != 0
                    && chart_at(hwnd, point.x, point.y).is_some()
                {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                    return 1;
                }
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_DPICHANGED => {
                let suggested = &*(lp as *const RECT);
                let width = suggested.right - suggested.left;
                let height = suggested.bottom - suggested.top;
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    suggested.left,
                    suggested.top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                resize_controls(hwnd, width, height, (wp >> 16) as u16 as u32);
                if FOLLOW_WIDGET.get() {
                    PostMessageW(hwnd, REANCHOR, 0, 0);
                }
            }
            REANCHOR => follow(taskbar::visible_widget()),
            WM_DRAWITEM if matches!(wp, PREVIOUS | RESET) => {
                let item = &*(lp as *const DRAWITEMSTRUCT);
                let label = if wp == RESET {
                    if CONFIRMING.get() {
                        "Reset now"
                    } else {
                        "Reset session"
                    }
                } else if CONFIRMING.get() {
                    "Keep session"
                } else if HISTORY.get() {
                    "Current session"
                } else {
                    "Previous session"
                };
                panel_view::button(item, label, wp == RESET && CONFIRMING.get());
                return 1;
            }
            WM_ACTIVATE if wp & 0xffff == WA_INACTIVE as usize => hide(),
            WM_CLOSE => hide(),
            WM_COMMAND => match wp & 0xffff {
                RESET if CONFIRMING.get() => finish_reset(),
                RESET => request_reset(GetWindow(hwnd, GW_OWNER), null_mut()),
                PREVIOUS if CONFIRMING.get() => set_confirmation(false),
                PREVIOUS => {
                    show_history(!HISTORY.get());
                    refresh();
                }
                _ => {}
            },
            WM_NCDESTROY => {
                PANEL.set(null_mut());
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{
        network::{Bytes, Rates},
        session::Record,
        storage::{self, TestRoot},
    };

    #[test]
    fn reset_controls_cancel_or_archive_a_live_session() {
        let _root = TestRoot::new();
        assert!(register());
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("NetSpeed.Statistics"),
                w!("NetSpeed reset test"),
                WS_POPUP,
                0,
                0,
                WIDTH,
                HEIGHT,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            )
        };
        assert!(!hwnd.is_null());
        PANEL.set(hwnd);
        unsafe {
            layout(hwnd, null_mut(), true);
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow(hwnd);
        }
        SESSION.with_borrow_mut(|session| {
            session.traffic(
                Bytes { down: 412, up: 981 },
                Rates {
                    down: 412.0,
                    up: 981.0,
                },
                Some("Wi-Fi"),
            );
            session.ping(24);
            session.save();
        });
        let select = |id| unsafe { SendMessageW(GetDlgItem(hwnd, id as i32), BM_CLICK, 0, 0) };

        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        let graph = panel_view::chart_bounds(client);
        let x = (graph.left + graph.right) / 2;
        let y = (graph.top + graph.bottom) / 2;
        let click_graph =
            || unsafe { SendMessageW(hwnd, WM_LBUTTONUP, 0, ((y << 16) | x) as LPARAM) };
        assert!(!SHOW_CREDIT.get());
        click_graph();
        assert!(SHOW_CREDIT.get());
        click_graph();
        assert!(!SHOW_CREDIT.get());

        select(RESET);
        assert!(CONFIRMING.get());
        select(PREVIOUS);
        assert!(!CONFIRMING.get());
        assert!(storage::read::<Record>("previous-session.json").is_none());
        assert_eq!(storage::read::<Record>("session.json").unwrap().down, 412);

        select(RESET);
        select(RESET);
        assert!(!CONFIRMING.get());
        let archived: Record = storage::read("previous-session.json").unwrap();
        assert_eq!(
            (archived.down, archived.up, archived.ping.count),
            (412, 981, 1)
        );
        let fresh: Record = storage::read("session.json").unwrap();
        assert_eq!((fresh.down, fresh.up, fresh.ping.count), (0, 0, 0));
        assert_eq!((fresh.peak_down.speed, fresh.peak_up.speed), (0.0, 0.0));
        unsafe { DestroyWindow(hwnd) };
    }
}
