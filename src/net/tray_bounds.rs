use crate::taskbar_axis::Axis;
use std::{
    cell::RefCell,
    collections::HashMap,
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND as ComWindow,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::Accessibility::*,
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::FindWindowExW,
    },
    w,
};

const REFRESH: Duration = Duration::from_secs(5);
const MAX_AGE: Duration = Duration::from_secs(15);

type Item = (usize, Bounds);
type Answer = (Item, Option<i32>);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Bounds(i32, i32, i32, i32);

struct Cache {
    updated: Instant,
    bounds: Bounds,
    edge: Option<i32>,
}

struct Probe {
    send: Sender<Item>,
    receive: Receiver<Answer>,
    cached: HashMap<usize, Cache>,
    pending: Option<Item>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

pub fn tray_edge(bar: HWND, rect: RECT) -> Option<i32> {
    let id = bar as usize;
    let bounds = Bounds(rect.left, rect.top, rect.right, rect.bottom);
    PROBE.with_borrow_mut(|state| {
        let probe = state.get_or_insert_with(Probe::new);
        if let Ok(((bar, bounds), edge)) = probe.receive.try_recv() {
            probe.pending = None;
            probe.cached.insert(
                bar,
                Cache {
                    updated: Instant::now(),
                    bounds,
                    edge,
                },
            );
        }
        probe
            .cached
            .retain(|_, value| value.updated.elapsed() < MAX_AGE);
        let cached = probe.cached.get(&id).filter(|value| value.bounds == bounds);
        if probe.pending.is_none()
            && cached.is_none_or(|value| value.updated.elapsed() >= REFRESH)
            && probe.send.send((id, bounds)).is_ok()
        {
            probe.pending = Some((id, bounds));
        }
        cached.and_then(|value| value.edge)
    })
}

pub fn leading_edge(axis: Axis, bar: RECT, item: RECT) -> Option<i32> {
    let (start, end) = axis.span(bar);
    let (leading, trailing) = axis.span(item);
    let (bar_cross_start, bar_cross_end) = axis.across(bar);
    let (cross_start, cross_end) = axis.across(item);
    (leading > start
        && leading < end
        && trailing > leading
        && trailing <= end + 2
        && cross_start >= bar_cross_start - 2
        && cross_end <= bar_cross_end + 2
        && cross_end > cross_start)
        .then_some(leading)
}

impl Probe {
    fn new() -> Self {
        let (send, requests) = mpsc::channel::<Item>();
        let (results, receive) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return;
            }
            {
                let automation: windows::core::Result<IUIAutomation> =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER);
                for (bar, bounds) in requests {
                    let edge = automation
                        .as_ref()
                        .ok()
                        .and_then(|uia| query(uia, bar, bounds));
                    if results.send(((bar, bounds), edge)).is_err() {
                        break;
                    }
                }
            }
            CoUninitialize();
        });
        Self {
            send,
            receive,
            cached: HashMap::new(),
            pending: None,
        }
    }
}

unsafe fn query(uia: &IUIAutomation, bar: usize, bounds: Bounds) -> Option<i32> {
    let (condition, cache) = unsafe {
        let condition = uia.CreateTrueCondition().ok()?;
        let cache = uia.CreateCacheRequest().ok()?;
        cache
            .SetAutomationElementMode(AutomationElementMode_None)
            .ok()?;
        for property in [
            UIA_AutomationIdPropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_BoundingRectanglePropertyId,
        ] {
            cache.AddProperty(property).ok()?;
        }
        (condition, cache)
    };
    let edge = |window: usize| unsafe {
        let root = uia.ElementFromHandle(ComWindow(window as _)).ok()?;
        let items = root
            .FindAllBuildCache(TreeScope_Descendants, &condition, &cache)
            .ok()?;
        let Bounds(left, top, right, bottom) = bounds;
        let bar_rect = RECT {
            left,
            top,
            right,
            bottom,
        };
        let axis = Axis::of(bar_rect);
        (0..items.Length().ok()?)
            .filter_map(|i| {
                let element = items.GetElement(i).ok()?;
                if element.CachedIsOffscreen().ok()?.as_bool() {
                    return None;
                }
                let id = element.CachedAutomationId().ok()?.to_string();
                if id != "SystemTrayIcon" && id != "ClockButton" {
                    return None;
                }
                let rect = element.CachedBoundingRectangle().ok()?;
                let item = RECT {
                    left: rect.left,
                    top: rect.top,
                    right: rect.right,
                    bottom: rect.bottom,
                };
                leading_edge(axis, bar_rect, item)
            })
            .min()
    };
    let mut leading = edge(bar);
    let mut island = null_mut();
    loop {
        island = unsafe {
            FindWindowExW(
                bar as HWND,
                island,
                w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                null_mut(),
            )
        };
        if island.is_null() {
            break;
        }
        if let Some(edge) = edge(island as usize) {
            leading = Some(leading.map_or(edge, |prior| prior.min(edge)));
        }
    }
    leading
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_notification_bounds_use_the_top_edge() {
        for x in [0, 1392] {
            let bar = Axis::Vertical.rect(0, x, 900, 48);
            let clock = Axis::Vertical.rect(848, x + 5, 42, 38);
            let outside = Axis::Vertical.rect(848, x + 50, 42, 38);
            assert_eq!(leading_edge(Axis::Vertical, bar, clock), Some(848));
            assert_eq!(leading_edge(Axis::Vertical, bar, outside), None);
        }
    }
}
