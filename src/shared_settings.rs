use crate::net::taskbar;
use std::{cell::Cell, ffi::OsStr, io, os::windows::ffi::OsStrExt, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{COLOR_BTNFACE, DEFAULT_GUI_FONT, GetStockObject},
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            WindowsAndMessaging::*,
        },
    },
    w,
};

const CLASS: *const u16 = w!("TaskbarMediaNetSpeed.Settings");
const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: *const u16 = w!("TaskbarMediaNetSpeed");
const NET: i32 = 100;
const MEDIA: i32 = 101;
const STARTUP: i32 = 102;
const RESET: i32 = 103;
const EXIT: i32 = 104;
const STYLE: u32 = WS_CAPTION | WS_SYSMENU;
const EX_STYLE: u32 = WS_EX_CONTROLPARENT;

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
}

pub fn register() -> bool {
    unsafe {
        RegisterClassW(&WNDCLASSW {
            hInstance: GetModuleHandleW(null_mut()),
            lpszClassName: CLASS,
            lpfnWndProc: Some(window_proc),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            ..Default::default()
        }) != 0
    }
}

pub fn open(owner: HWND) {
    unsafe {
        let mut hwnd = WINDOW.get();
        if hwnd.is_null() {
            let dpi = GetDpiForWindow(owner).max(96);
            let mut bounds = RECT {
                right: scaled(324, dpi),
                bottom: scaled(224, dpi),
                ..Default::default()
            };
            AdjustWindowRectExForDpi(&mut bounds, STYLE, 0, EX_STYLE, dpi);
            hwnd = CreateWindowExW(
                EX_STYLE,
                CLASS,
                w!("Taskbar Pulse Settings"),
                STYLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                owner,
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
    }
}

pub fn handle_keys(message: &MSG) -> bool {
    let hwnd = WINDOW.get();
    !hwnd.is_null()
        && unsafe {
            (message.hwnd == hwnd || IsChild(hwnd, message.hwnd) != 0)
                && IsDialogMessageW(hwnd, message) != 0
        }
}

fn scaled(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

const CONTROLS: [(i32, *const u16, u32, i32, i32); 5] = [
    (NET, w!("NetSpeed Settings"), BS_PUSHBUTTON as u32, 16, 32),
    (MEDIA, w!("Media Settings"), BS_PUSHBUTTON as u32, 56, 32),
    (
        STARTUP,
        w!("Start with Windows"),
        BS_AUTOCHECKBOX as u32,
        103,
        27,
    ),
    (
        RESET,
        w!("Reset Widget Position"),
        BS_PUSHBUTTON as u32,
        136,
        32,
    ),
    (
        EXIT,
        w!("Exit Taskbar Pulse"),
        BS_PUSHBUTTON as u32,
        176,
        32,
    ),
];

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let dpi = GetDpiForWindow(hwnd).max(96);
                for (id, caption, style, y, height) in CONTROLS {
                    let control = CreateWindowExW(
                        0,
                        w!("BUTTON"),
                        caption,
                        WS_CHILD | WS_VISIBLE | WS_TABSTOP | style,
                        scaled(16, dpi),
                        scaled(y, dpi),
                        scaled(292, dpi),
                        scaled(height, dpi),
                        hwnd,
                        id as _,
                        GetModuleHandleW(null_mut()),
                        null_mut(),
                    );
                    if control.is_null() {
                        return -1;
                    }
                    SendMessageW(
                        control,
                        WM_SETFONT,
                        GetStockObject(DEFAULT_GUI_FONT) as WPARAM,
                        1,
                    );
                }
                WINDOW.set(hwnd);
                update_startup(hwnd);
            }
            WM_DPICHANGED => {
                let bounds = &*(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    bounds.left,
                    bounds.top,
                    bounds.right - bounds.left,
                    bounds.bottom - bounds.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let dpi = (wp & 0xffff) as u32;
                for (id, _, _, y, height) in CONTROLS {
                    MoveWindow(
                        GetDlgItem(hwnd, id),
                        scaled(16, dpi),
                        scaled(y, dpi),
                        scaled(292, dpi),
                        scaled(height, dpi),
                        1,
                    );
                }
            }
            WM_COMMAND => {
                let owner = taskbar::controller_window();
                match (wp & 0xffff) as i32 {
                    NET => {
                        PostMessageW(owner, taskbar::OPEN_NET_SETTINGS, 0, 0);
                    }
                    MEDIA => {
                        PostMessageW(owner, taskbar::OPEN_MEDIA_SETTINGS, 0, 0);
                    }
                    STARTUP => {
                        let checked = SendDlgItemMessageW(hwnd, STARTUP, BM_GETCHECK, 0, 0) == 1;
                        if let Err(error) = set_startup(checked) {
                            let text = wide(OsStr::new(&format!(
                                "Could not change sign-in startup. {error}"
                            )));
                            MessageBoxW(
                                hwnd,
                                text.as_ptr(),
                                w!("Taskbar Pulse"),
                                MB_OK | MB_ICONERROR,
                            );
                            update_startup(hwnd);
                        }
                    }
                    RESET => taskbar::reset_position(),
                    EXIT => {
                        PostMessageW(owner, WM_CLOSE, 0, 0);
                    }
                    IDCANCEL => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
            }
            WM_NCDESTROY => {
                WINDOW.set(null_mut());
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn update_startup(hwnd: HWND) {
    let mut size = 0;
    unsafe {
        let enabled = RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            RUN_NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) == 0;
        SendDlgItemMessageW(hwnd, STARTUP, BM_SETCHECK, usize::from(enabled), 0);
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

fn set_startup(enabled: bool) -> io::Result<()> {
    let result = if enabled {
        let mut command = std::ffi::OsString::from("\"");
        command.push(std::env::current_exe()?);
        command.push("\" --startup");
        let command = wide(&command);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                RUN_NAME,
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME) }
    };
    if result == 0 || (!enabled && result == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}
