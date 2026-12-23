use crate::music::{
    config::{CONFIG, Config, Finish, Theme, wide},
    taskbar,
};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            COLOR_BTNFACE, CreateFontW, DEFAULT_CHARSET, DeleteObject, FW_NORMAL, GetMonitorInfoW,
            HFONT, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            WindowsAndMessaging::*,
        },
    },
    w,
};

const CLASS: *const u16 = w!("TaskbarMusic.Settings");
const THEME: i32 = 11;
const SIZE: i32 = 12;
const WIDTH: i32 = 13;
const TEXT: i32 = 14;
const OPACITY: i32 = 15;
const ACCENT: i32 = 16;
const DETAILS: i32 = 18;
const DEFAULTS: usize = 21;
const FINISH: i32 = 22;
const THEME_ACCENT: i32 = 23;
const HOVER_DETAILS: i32 = 24;

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static FONT: Cell<HFONT> = const { Cell::new(null_mut()) };
}

pub fn register() -> bool {
    unsafe {
        RegisterClassW(&WNDCLASSW {
            hInstance: GetModuleHandleW(null()),
            lpfnWndProc: Some(proc),
            lpszClassName: CLASS,
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        }) != 0
    }
}

pub fn handle_keys(message: &MSG) -> bool {
    let hwnd = WINDOW.get();
    !hwnd.is_null() && unsafe { IsDialogMessageW(hwnd, message) != 0 }
}

pub fn open(owner: HWND) {
    unsafe {
        let mut hwnd = WINDOW.get();
        if hwnd.is_null() {
            let bar = FindWindowW(w!("Shell_TrayWnd"), null());
            let dpi = GetDpiForWindow(bar).max(96);
            let scale = |v| v * dpi as i32 / 96;
            let style = WS_CAPTION | WS_SYSMENU;
            let ex = WS_EX_TOOLWINDOW | WS_EX_CONTROLPARENT;
            let mut bounds = RECT {
                left: 0,
                top: 0,
                right: scale(400),
                bottom: scale(392),
            };
            AdjustWindowRectExForDpi(&mut bounds, style, 0, ex, dpi);
            let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
            let monitor = MonitorFromWindow(bar, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (x, y) = if GetMonitorInfoW(monitor, &mut info) != 0 {
                let r = info.rcWork;
                (
                    ((r.left + r.right - width) / 2).max(r.left),
                    ((r.top + r.bottom - height) / 2).max(r.top),
                )
            } else {
                (CW_USEDEFAULT, CW_USEDEFAULT)
            };
            hwnd = CreateWindowExW(
                ex,
                CLASS,
                w!("Media Settings"),
                style,
                x,
                y,
                width,
                height,
                owner,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            WINDOW.set(hwnd);
        }
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => build(hwnd),
            WM_COMMAND => match wp & 0xffff {
                1 => {
                    if let Err(message) = save(hwnd) {
                        MessageBoxW(
                            hwnd,
                            wide(message).as_ptr(),
                            w!("Media Settings"),
                            MB_OK | MB_ICONWARNING,
                        );
                    } else {
                        PostMessageW(GetWindow(hwnd, GW_OWNER), taskbar::APPLY, 0, 0);
                        DestroyWindow(hwnd);
                    }
                }
                2 => {
                    DestroyWindow(hwnd);
                }
                DEFAULTS => fill(hwnd, &Config::default()),
                _ => {}
            },
            WM_DESTROY => {
                WINDOW.set(null_mut());
                let font = FONT.replace(null_mut());
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn build(hwnd: HWND) {
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let s = |x| x * dpi / 96;
        let font = CreateFontW(
            -s(15),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            0,
            0,
            w!("Segoe UI"),
        );
        FONT.set(font);
        let add = |class, caption, style, x, y, width, height, id: i32| {
            let child = CreateWindowExW(
                0,
                class,
                caption,
                WS_CHILD | WS_VISIBLE | style,
                s(x),
                s(y),
                s(width),
                s(height),
                hwnd,
                id as usize as _,
                GetModuleHandleW(null()),
                null(),
            );
            SendMessageW(child, WM_SETFONT, font as _, 1);
            child
        };
        let left = 20;
        let names = Theme::ALL.map(|theme| wide(theme.label()));
        let theme_options = names.each_ref().map(|name| name.as_ptr());
        for (label, y, id, options) in [
            (w!("Theme"), 16, THEME, &theme_options[..]),
            (
                w!("Finish"),
                47,
                FINISH,
                &[
                    w!("Solid"),
                    w!("Glass"),
                    w!("Translucent"),
                    w!("Borderless"),
                ][..],
            ),
        ] {
            add(w!("STATIC"), label, 0, left, y + 3, 150, 23, 0);
            let combo = add(
                w!("COMBOBOX"),
                w!(""),
                WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
                212,
                y,
                167,
                202,
                id,
            );
            for &option in options {
                SendMessageW(combo, CB_ADDSTRING, 0, option as _);
            }
        }
        for (index, (name, id)) in [
            (w!("Widget scale (%)"), SIZE),
            (w!("Width (px at 100%)"), WIDTH),
            (w!("Track text size (px)"), TEXT),
            (w!("Opacity (%)"), OPACITY),
            (w!("Custom accent color"), ACCENT),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 80 + index as i32 * 31;
            add(w!("STATIC"), name, 0, left, y + 3, 180, 22, 0);
            let style = WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32;
            add(w!("EDIT"), w!(""), style, 212, y, 167, 24, id);
        }
        for (index, (label, id)) in [
            (w!("Use theme accent color"), THEME_ACCENT),
            (w!("Show track and seek details on hover"), HOVER_DETAILS),
            (w!("Show track title and artist"), DETAILS),
        ]
        .into_iter()
        .enumerate()
        {
            add(
                w!("BUTTON"),
                label,
                WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                left,
                242 + index as i32 * 29,
                355,
                24,
                id,
            );
        }
        add(
            w!("BUTTON"),
            w!("Defaults"),
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            left,
            344,
            83,
            30,
            DEFAULTS as i32,
        );
        add(
            w!("BUTTON"),
            w!("Cancel"),
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            215,
            344,
            78,
            30,
            2,
        );
        add(
            w!("BUTTON"),
            w!("Save"),
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            301,
            344,
            78,
            30,
            1,
        );
        CONFIG.with_borrow(|c| fill(hwnd, c));
    }
}

fn fill(hwnd: HWND, c: &Config) {
    unsafe {
        let theme = c.theme as usize;
        let finish = match c.finish {
            Finish::Solid => 0,
            Finish::Glass => 1,
            Finish::Translucent => 2,
            Finish::Borderless => 3,
        };
        SendDlgItemMessageW(hwnd, THEME, CB_SETCURSEL, theme, 0);
        SendDlgItemMessageW(hwnd, FINISH, CB_SETCURSEL, finish, 0);
        for (id, value) in [
            (SIZE, c.scale.to_string()),
            (WIDTH, c.width.to_string()),
            (TEXT, c.text_size.to_string()),
            (OPACITY, c.opacity.to_string()),
            (ACCENT, format!("#{:06X}", c.accent)),
        ] {
            SetDlgItemTextW(hwnd, id, wide(value).as_ptr());
        }
        for (id, enabled) in [
            (THEME_ACCENT, c.uses_theme_accent()),
            (HOVER_DETAILS, c.hover_details),
            (DETAILS, c.track_details),
        ] {
            SendDlgItemMessageW(hwnd, id, BM_SETCHECK, usize::from(enabled), 0);
        }
    }
}

fn save(hwnd: HWND) -> Result<(), String> {
    let mut next = CONFIG.with_borrow(Clone::clone);
    let text = |id| {
        let mut buffer = [0u16; 32];
        let len = unsafe { GetDlgItemTextW(hwnd, id, buffer.as_mut_ptr(), buffer.len() as i32) };
        String::from_utf16_lossy(&buffer[..len as usize])
    };
    let number = |id, min: u16, max: u16, name| {
        text(id)
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|x| (min..=max).contains(x))
            .ok_or_else(|| format!("{name} must be between {min} and {max}."))
    };
    let checked = |id| unsafe { SendDlgItemMessageW(hwnd, id, BM_GETCHECK, 0, 0) == 1 };
    next.scale = number(SIZE, 50, 150, "Widget scale")?;
    next.width = number(WIDTH, 144, 400, "Width")?;
    next.text_size = number(TEXT, 9, 15, "Track text size")?;
    next.opacity = number(OPACITY, 40, 100, "Opacity")? as u8;
    let value = text(ACCENT);
    let hex = value.trim().trim_start_matches('#');
    next.accent = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| hex.len() == 6)
        .ok_or("Enter an accent color with six hex digits, such as #80C9EA.")?;
    let theme = unsafe { SendDlgItemMessageW(hwnd, THEME, CB_GETCURSEL, 0, 0) };
    next.theme = Theme::ALL.get(theme as usize).copied().unwrap_or_default();
    next.theme_accent = Some(checked(THEME_ACCENT));
    next.hover_details = checked(HOVER_DETAILS);
    next.finish = match unsafe { SendDlgItemMessageW(hwnd, FINISH, CB_GETCURSEL, 0, 0) } {
        1 => Finish::Glass,
        2 => Finish::Translucent,
        3 => Finish::Borderless,
        _ => Finish::Solid,
    };
    next.track_details = checked(DETAILS);
    next.save()
        .map_err(|err| format!("Could not save your settings. {err}"))?;
    CONFIG.replace(next);
    Ok(())
}
