#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod music;
mod net;
mod shared_settings;
mod taskbar_axis;

use net::taskbar;
use std::ptr::null_mut;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::*,
        },
    },
    w,
};

fn main() {
    let command = std::env::args_os().nth(1);
    let command = command.as_deref().and_then(|arg| arg.to_str());
    let message = match command {
        Some("--startup") => None,
        Some("--exit") => Some(WM_CLOSE),
        Some("--netspeed-settings") => Some(taskbar::OPEN_NET_SETTINGS),
        Some("--media-settings") => Some(taskbar::OPEN_MEDIA_SETTINGS),
        Some("--stats") => Some(taskbar::OPEN_STATS),
        _ => Some(taskbar::OPEN_SHARED_SETTINGS),
    };

    unsafe {
        let mutex = CreateMutexW(null_mut(), 0, w!("TaskbarMediaNetSpeed.SingleInstance"));
        let running = GetLastError() == ERROR_ALREADY_EXISTS;
        if mutex.is_null() {
            return;
        }
        if running {
            if let Some(message) = message {
                let window = FindWindowW(taskbar::CONTROLLER_CLASS, null_mut());
                if !window.is_null() {
                    PostMessageW(window, message, 0, 0);
                }
            }
        } else if command != Some("--exit") {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            if shared_settings::register() {
                let window = taskbar::create();
                if !window.is_null() {
                    if music::taskbar::create().is_null() {
                        DestroyWindow(window);
                    } else {
                        if command.is_some() {
                            if let Some(message) = message {
                                PostMessageW(window, message, 0, 0);
                            }
                        } else {
                            taskbar::show_startup_panel();
                        }
                        let mut message = MSG::default();
                        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                            if !shared_settings::handle_keys(&message)
                                && !taskbar::handle_keys(&message)
                                && !music::settings::handle_keys(&message)
                            {
                                TranslateMessage(&message);
                                DispatchMessageW(&message);
                            }
                        }
                    }
                }
            }
            if initialized {
                CoUninitialize();
            }
        }
        CloseHandle(mutex);
    }
}
