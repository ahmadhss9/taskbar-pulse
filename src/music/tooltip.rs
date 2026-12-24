use crate::music::{
    config::{CONFIG, wide},
    surface::{self, SAMPLES},
    taskbar,
};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    w,
};

pub const TIMER: usize = 3;
const CLASS: *const u16 = w!("TaskbarMusic.Hover");

#[derive(Default)]
struct Tooltip {
    window: HWND,
    text: Vec<u16>,
    size: (i32, i32),
    dpi: i32,
}

thread_local! {
    static TIP: RefCell<Tooltip> = RefCell::new(Tooltip::default());
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
}

pub fn arm(owner: HWND, enabled: bool) {
    hide(owner);
    if enabled {
        unsafe { SetTimer(owner, TIMER, 460, None) };
    }
}

pub fn hide(owner: HWND) {
    unsafe { KillTimer(owner, TIMER) };
    let window = TIP.with_borrow(|tip| tip.window);
    if !window.is_null() {
        unsafe { ShowWindow(window, SW_HIDE) };
    }
}

pub fn destroy(owner: HWND) {
    hide(owner);
    let tip = TIP.take();
    if !tip.window.is_null() && unsafe { IsWindow(tip.window) } != 0 {
        unsafe { DestroyWindow(tip.window) };
    }
}

pub fn active() -> bool {
    let window = TIP.with_borrow(|tip| tip.window);
    !window.is_null() && unsafe { IsWindowVisible(window) != 0 }
}

pub fn show(owner: HWND, cursor: POINT, label: &str) {
    let Some(bounds) = taskbar::rect(owner) else {
        return;
    };
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as i32;
    let text = wide(label);
    let (window, size, changed) = TIP.with_borrow_mut(|tip| {
        if tip.window.is_null() {
            tip.window = create(owner);
        }
        let changed = tip.text != text || tip.dpi != dpi;
        if changed && !tip.window.is_null() {
            tip.size = measure(owner, &text, dpi);
            tip.text = text;
            tip.dpi = dpi;
        }
        (tip.window, tip.size, changed)
    });
    let (width, height) = size;
    if window.is_null() || width <= 0 || height <= 0 {
        return;
    }
    let gap = scaled(6, dpi);
    let mut x = cursor.x - width / 2;
    let mut y = bounds.top - height - gap;
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        ) != 0
        {
            let screen = monitor.rcMonitor;
            if taskbar::axis() == crate::taskbar_axis::Axis::Vertical {
                let left = bounds.left + bounds.right < screen.left + screen.right;
                x = if left {
                    bounds.right + gap
                } else {
                    bounds.left - width - gap
                };
                y = cursor.y - height / 2;
            } else if y < screen.top {
                y = bounds.bottom + gap;
            }
            x = x.clamp(screen.left, (screen.right - width).max(screen.left));
            y = y.clamp(screen.top, (screen.bottom - height).max(screen.top));
        }
        let visible = IsWindowVisible(window) != 0;
        if changed {
            TIP.with_borrow(|tip| SetWindowTextW(window, tip.text.as_ptr()));
        }
        if !visible
            || taskbar::rect(window).is_none_or(|old| {
                old.left != x
                    || old.top != y
                    || old.right - old.left != width
                    || old.bottom - old.top != height
            })
        {
            SetWindowPos(
                window,
                HWND_TOPMOST,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        if changed || !visible {
            InvalidateRect(window, null(), 0);
        }
    }
}

fn create(owner: HWND) -> HWND {
    unsafe {
        let instance = GetModuleHandleW(null());
        if !REGISTERED.get() {
            let class = WNDCLASSW {
                lpszClassName: CLASS,
                hInstance: instance,
                lpfnWndProc: Some(proc),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return null_mut();
            }
            REGISTERED.set(true);
        }
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
            CLASS,
            null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            owner,
            null_mut(),
            instance,
            null(),
        )
    }
}

fn scaled(value: i32, dpi: i32) -> i32 {
    (value * dpi + 48) / 96
}

fn font(dpi: i32, zoom: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -scaled(13, dpi) * zoom,
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            DEFAULT_PITCH as u32,
            w!("Segoe UI"),
        )
    }
}

fn measure(owner: HWND, text: &[u16], dpi: i32) -> (i32, i32) {
    let mut bounds = RECT {
        right: scaled(278, dpi),
        ..Default::default()
    };
    unsafe {
        let dc = GetDC(owner);
        if dc.is_null() {
            return (0, 0);
        }
        let font = font(dpi, 1);
        let old = SelectObject(dc, font);
        DrawTextW(
            dc,
            text.as_ptr() as *mut u16,
            -1,
            &mut bounds,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        DeleteObject(font);
        ReleaseDC(owner, dc);
    }
    (
        bounds.right + scaled(22, dpi),
        bounds.bottom + scaled(15, dpi),
    )
}

fn bgr(rgb: u32) -> u32 {
    ((rgb & 255) << 16) | (rgb & 0x00ff00) | (rgb >> 16)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => return HTTRANSPARENT as LRESULT,
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut paint);
                TIP.with_borrow(|tip| {
                    let (width, height) = tip.size;
                    if width > 0 && height > 0 {
                        let panel = CONFIG
                            .with_borrow(|config| config.colors(taskbar::background_color()).0);
                        let light =
                            (panel >> 16) * 3 + (panel >> 8 & 255) * 6 + (panel & 255) >= 1400;
                        let color = if light { 0x202020 } else { 0xF4F4F4 };
                        surface::present(
                            hwnd,
                            width,
                            height,
                            scaled(7, tip.dpi),
                            100,
                            None,
                            |dc, w, h, _| {
                                let mut bounds = RECT {
                                    right: w,
                                    bottom: h,
                                    ..Default::default()
                                };
                                let brush = CreateSolidBrush(bgr(panel));
                                FillRect(dc, &bounds, brush);
                                DeleteObject(brush);
                                let margin = scaled(11, tip.dpi) * SAMPLES;
                                bounds.left += margin;
                                bounds.right -= margin;
                                bounds.top += scaled(7, tip.dpi) * SAMPLES;
                                let font = font(tip.dpi, SAMPLES);
                                let old = SelectObject(dc, font);
                                SetBkMode(dc, TRANSPARENT as i32);
                                SetTextColor(dc, bgr(color));
                                DrawTextW(
                                    dc,
                                    tip.text.as_ptr() as *mut u16,
                                    -1,
                                    &mut bounds,
                                    DT_WORDBREAK | DT_NOPREFIX,
                                );
                                SelectObject(dc, old);
                                DeleteObject(font);
                            },
                        );
                    }
                });
                EndPaint(hwnd, &paint);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}
