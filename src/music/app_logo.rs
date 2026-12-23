use crate::music::config::wide;
use std::{path::Path, ptr::null_mut};
use windows::{
    Win32::{
        Foundation::{HWND as ComWindow, PROPERTYKEY, SIZE},
        System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
        UI::Shell::{
            FOLDERID_AppsFolder, IShellItemImageFactory, KNOWN_FOLDER_FLAG,
            PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
            SHCreateItemInKnownFolder, SIIGBF_ICONONLY,
        },
    },
    core::{GUID, PCWSTR},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM},
    Graphics::Gdi::{BITMAP, CreateBitmap, DeleteObject, GetObjectW, HBITMAP},
    System::{
        Com::CoTaskMemFree,
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
            RegGetValueW,
        },
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
    UI::{
        Shell::{
            ExtractIconExW, SHFILEINFOW, SHGFI_DISPLAYNAME, SHGFI_ICON, SHGFI_PIDL, SHGetFileInfoW,
            SHParseDisplayName,
        },
        WindowsAndMessaging::{
            CreateIconIndirect, DestroyIcon, EnumWindows, GetWindowThreadProcessId, HICON, ICONINFO,
        },
    },
};

// The worker sends ownership of the icon to the widget along with its media snapshot.
#[derive(Default)]
pub struct Icon(pub usize);

impl Drop for Icon {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { DestroyIcon(self.0 as HICON) };
        }
    }
}

pub fn name(id: &str) -> String {
    if let Some((_, label)) = known_app(id) {
        return label.to_owned();
    }
    shell_info(id, SHGFI_DISPLAYNAME)
        .map(|info| {
            String::from_utf16_lossy(&info.szDisplayName)
                .trim_end_matches('\0')
                .to_owned()
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            let short = id.rsplit(['\\', '/']).next().unwrap_or(id);
            let short = short.split(['_', '!']).next().unwrap_or(short);
            let short = short.strip_suffix(".exe").unwrap_or(short);
            if short.is_empty() {
                "Media app".to_owned()
            } else {
                short.to_owned()
            }
        })
}

pub fn resolve(id: &str) -> Icon {
    if id.is_empty() {
        return Icon::default();
    }
    let path = Path::new(id);
    let icon = if path.is_absolute() {
        executable_icon(&wide(id))
    } else if id.contains('!') {
        // Store apps can use a package logo that is different from the hosting executable.
        apps_folder_icon(id).or_else(|| installed_icon(id))
    } else {
        installed_icon(id).or_else(|| apps_folder_icon(id))
    };
    icon.unwrap_or_default()
}

fn installed_icon(id: &str) -> Option<Icon> {
    process_path(id)
        .or_else(|| matching_window_executable(id))
        .or_else(|| registered_path(&executable_name(id)?))
        .and_then(|path| executable_icon(&path))
}

fn known_app(id: &str) -> Option<(&'static str, &'static str)> {
    let id = id.to_ascii_lowercase();
    let root = id.strip_suffix(".exe").unwrap_or(&id);
    let starts = |p: &str| {
        root == p
            || root
                .strip_prefix(p)
                .is_some_and(|suffix| suffix.starts_with(['.', '_', '!']))
    };
    if starts("chrome") || starts("google.chrome") {
        Some(("chrome.exe", "Google Chrome"))
    } else if starts("msedge") || starts("microsoft.microsoftedge") {
        Some(("msedge.exe", "Microsoft Edge"))
    } else if starts("spotify") || starts("spotifyab.spotifymusic") {
        Some(("spotify.exe", "Spotify"))
    } else if starts("firefox") || starts("mozilla.firefox") {
        Some(("firefox.exe", "Firefox"))
    } else if starts("brave") || starts("bravesoftware.brave") {
        Some(("brave.exe", "Brave"))
    } else {
        None
    }
}

fn executable_icon(path: &[u16]) -> Option<Icon> {
    unsafe {
        let mut icon = null_mut();
        ExtractIconExW(path.as_ptr(), 0, &mut icon, null_mut(), 1);
        (!icon.is_null()).then_some(Icon(icon as usize))
    }
}

fn apps_folder_icon(id: &str) -> Option<Icon> {
    let id_wide = wide(id);
    unsafe {
        let image: windows::core::Result<IShellItemImageFactory> = SHCreateItemInKnownFolder(
            &FOLDERID_AppsFolder,
            KNOWN_FOLDER_FLAG(0),
            PCWSTR(id_wide.as_ptr()),
        );
        if let Ok(image) = image
            && let Ok(bitmap) = image.GetImage(SIZE { cx: 48, cy: 48 }, SIIGBF_ICONONLY)
        {
            let result = bitmap_icon(bitmap.0);
            DeleteObject(bitmap.0);
            if result.is_some() {
                return result;
            }
        }
    }
    shell_info(id, SHGFI_ICON)
        .and_then(|info| (!info.hIcon.is_null()).then_some(Icon(info.hIcon as usize)))
}

fn bitmap_icon(bitmap: HBITMAP) -> Option<Icon> {
    unsafe {
        let mut info = BITMAP::default();
        let read = GetObjectW(
            bitmap,
            std::mem::size_of::<BITMAP>() as i32,
            (&mut info as *mut BITMAP).cast(),
        );
        if read == 0 || info.bmWidth <= 0 || info.bmHeight <= 0 {
            return None;
        }
        let mask_bits = vec![0u16; (info.bmWidth as usize).div_ceil(16) * info.bmHeight as usize];
        let mask = CreateBitmap(info.bmWidth, info.bmHeight, 1, 1, mask_bits.as_ptr().cast());
        if mask.is_null() {
            return None;
        }
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: bitmap,
            ..Default::default()
        });
        DeleteObject(mask);
        (!icon.is_null()).then_some(Icon(icon as usize))
    }
}

fn shell_info(id: &str, flags: u32) -> Option<SHFILEINFOW> {
    if id.is_empty() {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    unsafe {
        let size = std::mem::size_of_val(&info) as u32;
        if Path::new(id).is_absolute() {
            return (SHGetFileInfoW(wide(id).as_ptr(), 0, &mut info, size, flags) != 0)
                .then_some(info);
        }
        let mut item = null_mut();
        if SHParseDisplayName(
            wide(format!("shell:AppsFolder\\{id}")).as_ptr(),
            null_mut(),
            &mut item,
            0,
            null_mut(),
        ) < 0
        {
            return None;
        }
        let found = SHGetFileInfoW(item.cast(), 0, &mut info, size, flags | SHGFI_PIDL) != 0;
        CoTaskMemFree(item.cast());
        found.then_some(info)
    }
}

fn executable_name(id: &str) -> Option<String> {
    if let Some((image, _)) = known_app(id) {
        return Some(image.to_owned());
    }
    if id.contains(['!', ':', '/', '\\']) {
        return None;
    }
    if id.to_ascii_lowercase().ends_with(".exe") {
        return Some(id.to_owned());
    }
    if !id.contains('.') {
        return Some(format!("{id}.exe"));
    }
    // Electron apps commonly register reverse-domain IDs such as com.name.desktop.
    let mut parts = id.rsplit('.');
    let suffix = parts.next()?;
    let product = parts.next()?;
    if matches!(suffix, "desktop" | "app" | "client")
        && parts.next().is_some()
        && product
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        Some(format!("{product}.exe"))
    } else {
        None
    }
}

fn registered_path(exe: &str) -> Option<Vec<u16>> {
    let key = wide(format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe}"
    ));
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut value = [0u16; 1024];
        let mut bytes = std::mem::size_of_val(&value) as u32;
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                null_mut(),
                value.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status == 0 {
            let path = String::from_utf16_lossy(&value);
            let path = path.trim_end_matches('\0').trim_matches('"');
            if Path::new(path).is_file() {
                return Some(wide(path));
            }
        }
    }
    None
}

fn process_path(id: &str) -> Option<Vec<u16>> {
    let image = executable_name(id)?;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(snapshot, &mut entry);
        let mut path = None;
        while next != 0 {
            let exe = String::from_utf16_lossy(&entry.szExeFile);
            if exe.trim_end_matches('\0').eq_ignore_ascii_case(&image) {
                path = executable_path(entry.th32ProcessID);
                if path.is_some() {
                    break;
                }
            }
            next = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        path
    }
}

fn executable_path(pid: u32) -> Option<Vec<u16>> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        ok.then(|| path[..=len as usize].to_vec())
    }
}

fn matching_window_executable(id: &str) -> Option<Vec<u16>> {
    struct Search<'a> {
        id: &'a str,
        path: Option<Vec<u16>>,
    }

    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        const APP_ID: PROPERTYKEY = PROPERTYKEY {
            fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
            pid: 5,
        };
        unsafe {
            let search = &mut *(data as *mut Search<'_>);
            let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(ComWindow(hwnd)) else {
                return 1;
            };
            let Ok(mut value) = store.GetValue(&APP_ID) else {
                return 1;
            };
            let string = PropVariantToStringAlloc(&value);
            let _ = PropVariantClear(&mut value);
            let Ok(string) = string else { return 1 };
            let matches = string
                .to_string()
                .is_ok_and(|name| name.eq_ignore_ascii_case(search.id));
            CoTaskMemFree(string.0.cast());
            if matches {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                search.path = executable_path(pid);
            }
            i32::from(search.path.is_none())
        }
    }

    let mut search = Search { id, path: None };
    unsafe { EnumWindows(Some(visit), (&mut search as *mut Search<'_>) as LPARAM) };
    search.path
}
