use crate::net::{
    config::{
        self, CONFIG, MAX_GRAPH_SECONDS, MAX_WIDGET_PERCENT, MIN_GRAPH_SECONDS, MIN_WIDGET_PERCENT,
        Theme, Unit, wide,
    },
    draw,
    network::MONITOR,
    taskbar,
};
use std::{
    cell::{Cell, RefCell},
    ptr::null_mut,
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            COLOR_BTNFACE, COLOR_BTNTEXT, DFC_BUTTON, DFCS_BUTTONPUSH, DFCS_PUSHED, DT_LEFT,
            DeleteObject, DrawFocusRect, DrawFrameControl, FW_NORMAL, GetMonitorInfoW, GetSysColor,
            HFONT, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, SelectObject,
            SetBkMode, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED},
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Shell::ShellExecuteW,
            WindowsAndMessaging::*,
        },
    },
    w,
};

pub const APPLY: u32 = WM_APP + 3;
const SAVE: usize = 1;
const CANCEL: usize = 2;
const RESET: usize = 3;
const SUPPORT: usize = 4;
const SUPPORT_LABEL: &str = "Support on GitHub";
const SILENT: usize = 11;
const SHOW: usize = 12;
const RECOVER: usize = 13;
const ADAPTER: usize = 20;
const DOWN: usize = 21;
const UP: usize = 22;
const PING: usize = 23;
const HOST: usize = 24;
const THEME: usize = 30;
const OPACITY: usize = 31;
const GRAPH: usize = 32;
const DOWN_COLOR: usize = 33;
const UP_COLOR: usize = 34;
const TEXT_SIZE: usize = 35;
const WIDTH: usize = 36;
const WIDGET_SIZE: usize = 37;
const SAMPLE: usize = 40;
const UNIT: usize = 41;
const PING_INTERVAL: usize = 42;
const PAUSE: usize = 43;
const WIDGET_GRAPH_SECONDS: usize = 44;
const FULL_GRAPH_SECONDS: usize = 45;

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static ADAPTER_IDS: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
    static CONTROLS: RefCell<Vec<ControlLayout>> = const { RefCell::new(Vec::new()) };
    static FONT: Cell<HFONT> = const { Cell::new(null_mut()) };
}

pub fn register() -> bool {
    unsafe {
        RegisterClassW(&WNDCLASSW {
            hInstance: GetModuleHandleW(null_mut()),
            lpszClassName: w!("NetSpeed.Settings"),
            lpfnWndProc: Some(window_proc),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            ..Default::default()
        }) != 0
    }
}

pub fn handle_keys(msg: &MSG) -> bool {
    let window = WINDOW.get();
    !window.is_null()
        && unsafe { IsWindowVisible(window) != 0 && IsDialogMessageW(window, msg) != 0 }
}

pub fn open(owner: HWND) {
    unsafe {
        let mut window = WINDOW.get();
        if window.is_null() {
            let shell = FindWindowW(w!("Shell_TrayWnd"), null_mut());
            let dpi = GetDpiForWindow(shell).max(96);
            let monitor = MonitorFromWindow(shell, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
            let mut bounds = windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: s(dpi, 560),
                bottom: s(dpi, 505),
            };
            AdjustWindowRectExForDpi(
                &mut bounds,
                style,
                0,
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                dpi,
            );
            let width = bounds.right - bounds.left;
            let height = bounds.bottom - bounds.top;
            let (mut x, mut y) = (CW_USEDEFAULT, CW_USEDEFAULT);
            if GetMonitorInfoW(monitor, &mut info) != 0 {
                let work = info.rcWork;
                x = (work.left + (work.right - work.left - width) / 2).max(work.left);
                y = (work.top + (work.bottom - work.top - height) / 2).max(work.top);
            }
            window = CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                w!("NetSpeed.Settings"),
                w!("NetSpeed Settings"),
                style,
                x,
                y,
                width,
                height,
                owner,
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            WINDOW.set(window);
        }
        if !window.is_null() {
            ShowWindow(window, SW_SHOWNORMAL);
            SetForegroundWindow(window);
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                FONT.set(draw::font(s(GetDpiForWindow(hwnd).max(96), 12), FW_NORMAL));
                create_controls(hwnd);
            }
            WM_DPICHANGED => {
                let suggested = &*(lp as *const RECT);
                let dpi = (wp >> 16) as u16;
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                scale_controls(u32::from(dpi));
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
            }
            WM_COMMAND => match wp & 0xffff {
                SAVE => match save_controls(hwnd) {
                    Ok(()) => {
                        PostMessageW(GetWindow(hwnd, GW_OWNER), APPLY, 0, 0);
                        DestroyWindow(hwnd);
                    }
                    Err(message) => error(hwnd, &message),
                },
                CANCEL => {
                    DestroyWindow(hwnd);
                }
                RESET => taskbar::reset_position(),
                SUPPORT => {
                    let launched = ShellExecuteW(
                        hwnd,
                        w!("open"),
                        w!("https://github.com/ahmadhss9"),
                        null_mut(),
                        null_mut(),
                        SW_SHOWNORMAL,
                    );
                    if launched as isize <= 32 {
                        error(hwnd, "Could not open the GitHub profile.");
                    }
                }
                _ => {}
            },
            WM_DRAWITEM if wp == SUPPORT => {
                draw_support_button(&*(lp as *const DRAWITEMSTRUCT));
                return 1;
            }
            WM_NCDESTROY => {
                WINDOW.set(null_mut());
                CONTROLS.with_borrow_mut(Vec::clear);
                DeleteObject(FONT.replace(null_mut()));
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn draw_support_button(item: &DRAWITEMSTRUCT) {
    unsafe {
        let mut frame = item.rcItem;
        let pressed = item.itemState & ODS_SELECTED != 0;
        DrawFrameControl(
            item.hDC,
            &mut frame,
            DFC_BUTTON,
            DFCS_BUTTONPUSH | if pressed { DFCS_PUSHED } else { 0 },
        );
        let height = frame.bottom - frame.top;
        let size = height * 16 / 27;
        let shift = i32::from(pressed);
        let x = frame.left + height / 3 + shift;
        let y = frame.top + (height - size) / 2 + shift;
        let icon = support_icon(size);
        if !icon.is_null() {
            DrawIconEx(item.hDC, x, y, icon, size, size, 0, null_mut(), DI_NORMAL);
            DestroyIcon(icon);
        }
        let prior = SelectObject(item.hDC, FONT.get());
        let mode = SetBkMode(item.hDC, TRANSPARENT as i32);
        draw::text(
            item.hDC,
            draw::bounds(
                x + size + height / 4,
                frame.top + shift,
                frame.right - height / 4,
                frame.bottom + shift,
            ),
            SUPPORT_LABEL,
            GetSysColor(COLOR_BTNTEXT),
            DT_LEFT,
        );
        SetBkMode(item.hDC, mode);
        SelectObject(item.hDC, prior);
        if item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS {
            let focus = draw::bounds(
                frame.left + 3,
                frame.top + 3,
                frame.right - 3,
                frame.bottom - 3,
            );
            DrawFocusRect(item.hDC, &focus);
        }
    }
}

fn support_icon(size: i32) -> HICON {
    let mut data = include_bytes!("../../assets/github-mark.ico")[22..].to_vec();
    unsafe {
        CreateIconFromResourceEx(
            data.as_mut_ptr(),
            data.len() as u32,
            1,
            0x00030000,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }
}

fn error(hwnd: HWND, message: &str) {
    let message = wide(message.as_ref());
    unsafe {
        MessageBoxW(
            hwnd,
            message.as_ptr(),
            w!("NetSpeed settings"),
            MB_OK | MB_ICONERROR,
        )
    };
}

fn s(dpi: u32, value: i32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

#[derive(Clone, Copy)]
struct ControlLayout {
    hwnd: HWND,
    bounds: [i32; 4],
    dropdown: bool,
}

fn scale_controls(dpi: u32) {
    let font = draw::font(s(dpi, 12), FW_NORMAL);
    let old = FONT.replace(font);
    CONTROLS.with_borrow(|controls| {
        for &ControlLayout {
            hwnd,
            bounds: [x, y, width, height],
            dropdown,
        } in controls
        {
            unsafe {
                SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 0);
                if dropdown {
                    SendMessageW(hwnd, CB_SETDROPPEDWIDTH, s(dpi, 235) as WPARAM, 0);
                }
                MoveWindow(hwnd, s(dpi, x), s(dpi, y), s(dpi, width), s(dpi, height), 1);
            }
        }
    });
    unsafe { DeleteObject(old) };
}

struct Form {
    hwnd: HWND,
    dpi: u32,
}

impl Form {
    fn control(
        &self,
        class: *const u16,
        id: usize,
        caption: &str,
        style: u32,
        [x, y, width, height]: [i32; 4],
    ) -> HWND {
        let label = wide(caption.as_ref());
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class,
                label.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                s(self.dpi, x),
                s(self.dpi, y),
                s(self.dpi, width),
                s(self.dpi, height),
                self.hwnd,
                id as HMENU,
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            if !hwnd.is_null() {
                CONTROLS.with_borrow_mut(|controls| {
                    controls.push(ControlLayout {
                        hwnd,
                        bounds: [x, y, width, height],
                        dropdown: false,
                    })
                });
                SendMessageW(hwnd, WM_SETFONT, FONT.get() as WPARAM, 1);
            }
            hwnd
        }
    }

    fn heading(&self, caption: &str, x: i32, y: i32) {
        self.control(w!("STATIC"), 0, caption, 0, [x, y, 250, 20]);
    }

    fn checkbox(&self, id: usize, caption: &str, x: i32, y: i32, value: bool) {
        let hwnd = self.control(
            w!("BUTTON"),
            id,
            caption,
            BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
            [x, y, 253, 22],
        );
        unsafe { SendMessageW(hwnd, BM_SETCHECK, usize::from(value), 0) };
    }

    fn field(&self, id: usize, caption: &str, x: i32, y: i32, value: &str) {
        self.control(w!("STATIC"), 0, caption, 0, [x, y + 4, 126, 18]);
        let hwnd = self.control(
            w!("EDIT"),
            id,
            value,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            [x + 126, y, 125, 23],
        );
        unsafe { SendMessageW(hwnd, EM_SETLIMITTEXT, 253, 0) };
    }

    fn combo(&self, id: usize, caption: &str, x: i32, y: i32, values: &[&str], selected: usize) {
        self.control(w!("STATIC"), 0, caption, 0, [x, y + 4, 126, 18]);
        let hwnd = self.control(
            w!("COMBOBOX"),
            id,
            "",
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
            [x + 126, y, 125, 220],
        );
        CONTROLS.with_borrow_mut(|controls| {
            if let Some(control) = controls.last_mut().filter(|control| control.hwnd == hwnd) {
                control.dropdown = true;
            }
        });
        unsafe {
            for value in values {
                let label = wide(value.as_ref());
                SendMessageW(hwnd, CB_ADDSTRING, 0, label.as_ptr() as LPARAM);
            }
            SendMessageW(hwnd, CB_SETCURSEL, selected, 0);
            SendMessageW(hwnd, CB_SETDROPPEDWIDTH, s(self.dpi, 235) as WPARAM, 0);
        }
    }
}

fn create_controls(hwnd: HWND) {
    let form = Form {
        hwnd,
        dpi: unsafe { GetDpiForWindow(hwnd) }.max(96),
    };
    CONFIG.with_borrow(|c| {
        let (left, right) = (16, 291);
        form.heading("GENERAL", left, 16);
        form.checkbox(SILENT, "Launch silently", left, 42, c.silent);
        form.checkbox(SHOW, "Show widget on startup", left, 66, c.show_widget);
        form.checkbox(
            RECOVER,
            "Recover widget after Explorer restarts",
            left,
            90,
            c.recover,
        );
        form.heading("NETWORK", left, 162);

        let mut adapters = vec![(None, "Automatic".to_string())];
        MONITOR.with_borrow(|monitor| {
            adapters.extend(
                monitor
                    .adapters
                    .iter()
                    .map(|adapter| (Some(adapter.id.clone()), adapter.name.clone())),
            )
        });
        if c.adapter.is_some() && !adapters.iter().any(|(id, _)| id == &c.adapter) {
            adapters.push((c.adapter.clone(), "Unavailable adapter".into()));
        }
        let selected = adapters
            .iter()
            .position(|(id, _)| id == &c.adapter)
            .unwrap_or(0);
        let names: Vec<_> = adapters.iter().map(|(_, name)| name.as_str()).collect();
        form.combo(ADAPTER, "Network adapter", left, 189, &names, selected);
        ADAPTER_IDS.with_borrow_mut(|ids| *ids = adapters.into_iter().map(|(id, _)| id).collect());
        form.checkbox(DOWN, "Show download", left, 221, c.down);
        form.checkbox(UP, "Show upload", left, 245, c.up);
        form.checkbox(PING, "Enable and show ping", left, 269, c.ping);
        form.field(HOST, "Ping host (IPv4)", left, 300, &c.host);
        form.heading("GRAPH HISTORY", left, 349);
        form.field(
            WIDGET_GRAPH_SECONDS,
            "Widget graph (s)",
            left,
            376,
            &c.widget_graph_seconds.to_string(),
        );
        form.field(
            FULL_GRAPH_SECONDS,
            "Full graph (s)",
            left,
            406,
            &c.full_graph_seconds.to_string(),
        );

        form.heading("APPEARANCE", right, 16);
        form.combo(
            THEME,
            "Theme",
            right,
            42,
            &["Dark", "Light", "System"],
            c.theme as usize,
        );
        form.field(
            OPACITY,
            "Opacity (30–100%)",
            right,
            72,
            &c.opacity.to_string(),
        );
        form.checkbox(GRAPH, "Show graph", right, 101, c.graph);
        form.field(
            DOWN_COLOR,
            "Download color",
            right,
            130,
            &format!("#{:06X}", c.down_color),
        );
        form.field(
            UP_COLOR,
            "Upload color",
            right,
            160,
            &format!("#{:06X}", c.up_color),
        );
        form.field(
            TEXT_SIZE,
            "Text size (9–13)",
            right,
            190,
            &c.text_size.to_string(),
        );
        form.field(WIDTH, "Base width (px)", right, 220, &c.width.to_string());
        form.field(
            WIDGET_SIZE,
            "Widget size (%)",
            right,
            247,
            &c.widget_percent.to_string(),
        );
        form.control(
            w!("BUTTON"),
            RESET,
            "Reset position",
            WS_TABSTOP,
            [right, 274, 125, 25],
        );

        form.heading("MONITORING", right, 314);
        form.combo(
            SAMPLE,
            "Sample interval",
            right,
            338,
            &["500 ms", "1 second", "2 seconds", "5 seconds"],
            [500, 1000, 2000, 5000]
                .iter()
                .position(|&ms| ms == c.sample_ms)
                .unwrap_or(1),
        );
        form.combo(
            UNIT,
            "Speed unit",
            right,
            368,
            &["Automatic", "KB/s", "MB/s", "Mbps"],
            c.unit as usize,
        );
        form.field(
            PING_INTERVAL,
            "Ping interval (s)",
            right,
            398,
            &c.ping_seconds.to_string(),
        );
        form.checkbox(PAUSE, "Pause monitoring", right, 428, c.paused);
        form.control(
            w!("BUTTON"),
            SUPPORT,
            SUPPORT_LABEL,
            WS_TABSTOP | BS_OWNERDRAW as u32,
            [left, 463, 145, 27],
        );
        form.control(
            w!("BUTTON"),
            SAVE,
            "Save",
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            [365, 463, 82, 27],
        );
        form.control(
            w!("BUTTON"),
            CANCEL,
            "Cancel",
            WS_TABSTOP,
            [460, 463, 82, 27],
        );
    });
}

fn read_controls(hwnd: HWND) -> Result<config::Config, String> {
    let child = |id| unsafe { GetDlgItem(hwnd, id as i32) };
    let checked = |id| unsafe { SendMessageW(child(id), BM_GETCHECK, 0, 0) == 1 };
    let index = |id| unsafe { SendMessageW(child(id), CB_GETCURSEL, 0, 0) as usize };
    let text = |id| {
        let mut utf16 = [0u16; 254];
        let len = unsafe { GetWindowTextW(child(id), utf16.as_mut_ptr(), utf16.len() as i32) };
        String::from_utf16_lossy(&utf16[..len.max(0) as usize])
            .trim()
            .to_owned()
    };
    let number = |id, min, max, label| {
        text(id)
            .parse::<u32>()
            .ok()
            .filter(|value| (min..=max).contains(value))
            .ok_or_else(|| format!("{label} must be between {min} and {max}."))
    };
    let color = |id, label| {
        let value = text(id);
        let value = value.trim_start_matches('#');
        u32::from_str_radix(value, 16)
            .ok()
            .filter(|_| value.len() == 6)
            .ok_or_else(|| format!("Enter {label} as a six-digit RGB color such as #49E390."))
    };
    let host = text(HOST);
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
    {
        return Err("Enter an IPv4 address or DNS hostname for ping.".into());
    }
    let next = config::Config {
        silent: checked(SILENT),
        show_widget: checked(SHOW),
        recover: checked(RECOVER),
        adapter: ADAPTER_IDS.with_borrow(|ids| ids.get(index(ADAPTER)).cloned().flatten()),
        down: checked(DOWN),
        up: checked(UP),
        ping: checked(PING),
        host,
        theme: [Theme::Dark, Theme::Light, Theme::System]
            .get(index(THEME))
            .copied()
            .unwrap_or_default(),
        opacity: number(OPACITY, 30, 100, "Opacity")? as u8,
        graph: checked(GRAPH),
        widget_graph_seconds: number(
            WIDGET_GRAPH_SECONDS,
            MIN_GRAPH_SECONDS,
            MAX_GRAPH_SECONDS,
            "Widget graph duration",
        )?,
        full_graph_seconds: number(
            FULL_GRAPH_SECONDS,
            MIN_GRAPH_SECONDS,
            MAX_GRAPH_SECONDS,
            "Full graph duration",
        )?,
        down_color: color(DOWN_COLOR, "download color")?,
        up_color: color(UP_COLOR, "upload color")?,
        text_size: number(TEXT_SIZE, 9, 13, "Text size")? as u16,
        width: number(WIDTH, 140, 360, "Widget width")? as u16,
        widget_percent: number(
            WIDGET_SIZE,
            u32::from(MIN_WIDGET_PERCENT),
            u32::from(MAX_WIDGET_PERCENT),
            "Widget size",
        )? as u16,
        sample_ms: [500, 1000, 2000, 5000]
            .get(index(SAMPLE))
            .copied()
            .unwrap_or(1000),
        unit: [Unit::Auto, Unit::Kilobytes, Unit::Megabytes, Unit::Megabits]
            .get(index(UNIT))
            .copied()
            .unwrap_or_default(),
        ping_seconds: number(PING_INTERVAL, 2, 120, "Ping interval")?,
        paused: checked(PAUSE),
    };
    Ok(next)
}

fn save_controls(hwnd: HWND) -> Result<(), String> {
    let next = read_controls(hwnd)?;
    next.save()
        .map_err(|error| format!("Could not save settings. {error}"))?;
    CONFIG.with_borrow_mut(|config| *config = next);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::storage::TestRoot;

    #[test]
    fn native_settings_accept_widget_and_graph_preferences() {
        let _root = TestRoot::new();
        assert!(register());
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                w!("NetSpeed.Settings"),
                w!("Settings test"),
                WS_OVERLAPPED,
                0,
                0,
                560,
                505,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            assert!(!hwnd.is_null());
            for (id, value) in [
                (WIDGET_SIZE, w!("90")),
                (WIDGET_GRAPH_SECONDS, w!("12")),
                (FULL_GRAPH_SECONDS, w!("110")),
            ] {
                assert_ne!(SetWindowTextW(GetDlgItem(hwnd, id as i32), value), 0);
            }
            let next = read_controls(hwnd).unwrap();
            assert_eq!(next.widget_percent, 90);
            assert_eq!(next.widget_window().as_secs(), 12);
            assert_eq!(next.full_window().as_secs(), 110);
            SetWindowTextW(GetDlgItem(hwnd, FULL_GRAPH_SECONDS as i32), w!("121"));
            assert!(read_controls(hwnd).is_err());
            assert!(!GetDlgItem(hwnd, SUPPORT as i32).is_null());
            let icon = support_icon(16);
            assert!(!icon.is_null());
            DestroyIcon(icon);
            DestroyWindow(hwnd);
        }
    }
}
