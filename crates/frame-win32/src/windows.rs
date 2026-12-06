use super::{ClientSize, check_api, client_size};
use std::io;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM},
    System::Threading::*,
    UI::WindowsAndMessaging::*,
};

#[derive(Debug)]
pub struct GameWindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub size: ClientSize,
    pub foreground: bool,
}

unsafe extern "system" fn collect(hwnd: HWND, context: LPARAM) -> i32 {
    if unsafe { IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() } {
        return 1;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return 1;
    }
    let search = unsafe { &mut *(context as *mut WindowSearch) };
    let path = &mut search.path;
    let mut length = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) };
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return 1;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    if !std::path::Path::new(&path)
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("Arknights.exe"))
    {
        return 1;
    }
    if let Ok(size) = client_size(hwnd) {
        let mut title = vec![0; unsafe { GetWindowTextLengthW(hwnd) } as usize + 1];
        let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
        search.windows.push(GameWindowInfo {
            hwnd: hwnd as isize,
            pid,
            title: String::from_utf16_lossy(&title[..len as usize]),
            size,
            foreground: unsafe { GetForegroundWindow() == hwnd },
        });
    }
    1
}
struct WindowSearch {
    windows: Vec<GameWindowInfo>,
    path: Vec<u16>,
}
pub fn find_game_windows() -> io::Result<Vec<GameWindowInfo>> {
    let _dpi = super::per_monitor_dpi()?;
    let mut search = WindowSearch {
        windows: Vec::new(),
        path: vec![0; 32768],
    };
    check_api("EnumWindows", || unsafe {
        EnumWindows(Some(collect), (&mut search as *mut WindowSearch) as LPARAM)
    })?;
    Ok(search.windows)
}
