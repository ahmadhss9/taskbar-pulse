use crate::net::{
    config::{self, CONFIG, wide},
    network::MONITOR,
    panel, settings, taskbar,
};
use std::ptr::null_mut;
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        UI::WindowsAndMessaging::*,
    },
    w,
};

const STATS: usize = 100;
const SETTINGS: usize = 101;
const POSITION: usize = 102;
const SESSION: usize = 103;
const SHARED: usize = 104;
const MEDIA: usize = 108;
const PAUSE: usize = 105;
const ABOUT: usize = 106;
const EXIT: usize = 107;
const ADAPTER: usize = 1000;
pub fn open(hwnd: HWND, point: POINT) {
    let (selected, paused) = CONFIG.with_borrow(|c| (c.adapter.clone(), c.paused));
    let adapters = MONITOR.with_borrow(|m| m.adapters.clone());
    let options = unsafe { CreatePopupMenu() };
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() || options.is_null() {
        if !options.is_null() {
            unsafe { DestroyMenu(options) };
        }
        if !menu.is_null() {
            unsafe { DestroyMenu(menu) };
        }
        return;
    }
    unsafe {
        append(menu, STATS, "Open Statistics", false);
        append(menu, SETTINGS, "NetSpeed Settings", false);
        append(menu, MEDIA, "Media Settings", false);
        append(menu, SHARED, "Combined Settings", false);
        append(options, ADAPTER, "Automatic", selected.is_none());
        for (i, adapter) in adapters.iter().enumerate() {
            append(
                options,
                ADAPTER + i + 1,
                &adapter.name.replace('&', "&&"),
                selected.as_ref() == Some(&adapter.id),
            );
        }
        if AppendMenuW(
            menu,
            MF_POPUP,
            options as usize,
            w!("Select Network Adapter"),
        ) == 0
        {
            DestroyMenu(options);
        }
        append(menu, POSITION, "Reset Widget Position", false);
        append(menu, SESSION, "Reset Session Statistics", false);
        append(
            menu,
            PAUSE,
            if paused {
                "Resume Monitoring"
            } else {
                "Pause Monitoring"
            },
            false,
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
        append(menu, ABOUT, "About Taskbar Pulse", false);
        append(menu, EXIT, "Exit", false);
        SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            null_mut(),
        ) as usize;
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match choice {
            STATS => panel::open(hwnd, taskbar::visible_widget()),
            SETTINGS => settings::open(hwnd),
            POSITION => taskbar::reset_position(),
            SESSION => panel::request_reset(hwnd, taskbar::visible_widget()),
            SHARED => crate::shared_settings::open(hwnd),
            MEDIA => crate::music::taskbar::open_settings(),
            PAUSE => change(hwnd, |config| config.paused = !config.paused),
            ABOUT => {
                let summary = wide(
                    concat!(
                        "Taskbar Pulse ",
                        env!("CARGO_PKG_VERSION"),
                        "\nNative Windows taskbar network monitor."
                    )
                    .as_ref(),
                );
                MessageBoxW(
                    hwnd,
                    summary.as_ptr(),
                    w!("About Taskbar Pulse"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            EXIT => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            ADAPTER => change(hwnd, |config| config.adapter = None),
            n if n > ADAPTER => {
                if let Some(adapter) = adapters.get(n - ADAPTER - 1) {
                    change(hwnd, |config| config.adapter = Some(adapter.id.clone()));
                }
            }
            _ => {}
        }
    }
}

fn change(hwnd: HWND, update: impl FnOnce(&mut config::Config)) {
    let mut config = CONFIG.with_borrow(Clone::clone);
    update(&mut config);
    match config.save() {
        Ok(()) => {
            CONFIG.with_borrow_mut(|current| *current = config);
            unsafe { PostMessageW(hwnd, settings::APPLY, 0, 0) };
        }
        Err(error) => show_error(hwnd, &format!("Could not save settings. {error}")),
    }
}

fn show_error(hwnd: HWND, message: &str) {
    let message = wide(message.as_ref());
    unsafe { MessageBoxW(hwnd, message.as_ptr(), w!("NetSpeed"), MB_OK | MB_ICONERROR) };
}

unsafe fn append(menu: HMENU, id: usize, caption: &str, checked: bool) {
    let caption = wide(caption.as_ref());
    unsafe {
        AppendMenuW(
            menu,
            MF_STRING | if checked { MF_CHECKED } else { 0 },
            id,
            caption.as_ptr(),
        );
    }
}
