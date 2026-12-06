//! 按需采样帧率设置。在作战动作之间刷新，避免在输入序列内访问注册表。

use super::check_api;
use crate::Region;
use crate::prefs::{common_setting, invalid};
use serde_json::Value;
use std::{io, mem::size_of, num::NonZeroU32};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameRateSource {
    GameSetting,
    VSyncDisplay,
}

/// 目标帧率和推导依据。实际渲染帧率还会随负载变化。
#[derive(Debug, Clone, Copy)]
pub struct FrameRate {
    pub fps: NonZeroU32,
    pub source: FrameRateSource,
}

#[derive(Debug, PartialEq)]
enum Setting {
    Fixed(u32),
    VSync,
}

fn parse(value: &Value) -> io::Result<Setting> {
    match value.get("enableVSync").map(Value::as_u64) {
        Some(Some(1)) => Ok(Setting::VSync),
        None | Some(Some(0)) => match value["fpsStrategy"].as_u64() {
            Some(0) => Ok(Setting::Fixed(30)),
            Some(1) => Ok(Setting::Fixed(60)),
            Some(2) => Ok(Setting::Fixed(120)),
            _ => Err(invalid("invalid or missing fpsStrategy")),
        },
        _ => Err(invalid("invalid enableVSync")),
    }
}

// A background game may have multiple top-level windows. Select its largest visible unowned client.
struct WindowSearch {
    pid: u32,
    hwnd: HWND,
    area: i64,
}
unsafe extern "system" fn consider_window(hwnd: HWND, param: LPARAM) -> i32 {
    // EnumWindows invokes this callback synchronously with the pointer passed below.
    let search = unsafe { &mut *(param as *mut WindowSearch) };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
    if owner == search.pid
        && unsafe { IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() }
    {
        let mut rect = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut rect) } != 0 {
            let area = i64::from(rect.right) * i64::from(rect.bottom);
            if area > search.area {
                search.area = area;
                search.hwnd = hwnd;
            }
        }
    }
    1
}

fn game_window(pid: u32) -> io::Result<HWND> {
    let mut search = WindowSearch {
        pid,
        hwnd: std::ptr::null_mut(),
        area: -1,
    };
    check_api("EnumWindows", || unsafe {
        EnumWindows(
            Some(consider_window),
            (&mut search as *mut WindowSearch) as LPARAM,
        )
    })?;
    if search.hwnd.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no visible window for game PID",
        ));
    }
    Ok(search.hwnd)
}

fn refresh_rate(hwnd: HWND) -> io::Result<u32> {
    unsafe { windows_sys::Win32::Foundation::SetLastError(0) };
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return Err(super::api_error("MonitorFromWindow"));
    }
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    check_api("GetMonitorInfoW", || unsafe {
        GetMonitorInfoW(monitor, &mut info.monitorInfo)
    })?;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    check_api("EnumDisplaySettingsW", || unsafe {
        EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode)
    })?;
    if mode.dmDisplayFrequency < 20 {
        return Err(invalid("unavailable monitor refresh rate"));
    }
    Ok(mode.dmDisplayFrequency)
}

/// 读取指定区服的设置。开启垂直同步时读取该 PID 窗口所在屏幕，支持后台窗口。
/// 调用方可缓存成功结果，或在读取失败时使用 Timing::default()。
pub fn detect_frame_rate(game_pid: u32, region: Region) -> io::Result<FrameRate> {
    let setting = common_setting(region, parse)?.ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "common_setting is not configured")
    })?;
    let (fps, source) = match setting {
        Setting::Fixed(fps) => (fps, FrameRateSource::GameSetting),
        Setting::VSync => (
            refresh_rate(game_window(game_pid)?)?,
            FrameRateSource::VSyncDisplay,
        ),
    };
    Ok(FrameRate {
        fps: NonZeroU32::new(fps).ok_or_else(|| invalid("zero frame rate"))?,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::{Setting, parse as parse_value};
    fn parse(bytes: &[u8]) -> std::io::Result<Setting> {
        let value = crate::prefs::decode(&winreg::RegValue {
            bytes: bytes.into(),
            vtype: winreg::enums::REG_BINARY,
        })?;
        parse_value(&value)
    }
    #[test]
    fn parses_legacy_and_current_unity_prefs() {
        for (strategy, fps) in [(0, 30), (1, 60), (2, 120)] {
            let bytes = format!("\u{feff}{{\"fpsStrategy\":{strategy}}}\0");
            assert_eq!(parse(bytes.as_bytes()).unwrap(), Setting::Fixed(fps));
        }
        assert_eq!(
            parse(br#"{"enableVSync":0,"fpsStrategy":1}"#).unwrap(),
            Setting::Fixed(60)
        );
        assert_eq!(
            parse(br#"{"enableVSync":1,"fpsStrategy":-1}"#).unwrap(),
            Setting::VSync
        );
        for bad in [
            "{}",
            "null",
            r#"{"enableVSync":null,"fpsStrategy":1}"#,
            r#"{"fpsStrategy":4}"#,
        ] {
            assert!(parse(bad.as_bytes()).is_err());
        }
    }
}
