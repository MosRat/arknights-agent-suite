//! 明日方舟 PC 端的前台输入后端。
#![cfg(windows)]

mod frame_rate;
mod game_keys;
mod integrity;
pub use integrity::process_integrity;
mod prefs;
mod region;
mod windows;
pub use frame_rate::{FrameRate, FrameRateSource, detect_frame_rate};
pub use game_keys::{
    BindingSource, detect_key_bindings, detect_key_bindings_with_source, detect_ui_scaler,
};
pub use region::Region;
pub use windows::{GameWindowInfo, find_game_windows};

pub use arknights_frame_ops::{AbortSignal, ExecutionTiming};
use arknights_frame_ops::{Action, ClientSize, Key, Point, Step, Timing};
use std::{
    io,
    mem::size_of,
    sync::Mutex,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NOT_READY, HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Controls::{
            CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
            POINTER_FEEDBACK_DEFAULT, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
        },
        HiDpi::*,
        Input::{KeyboardAndMouse::*, Pointer::*},
        WindowsAndMessaging::*,
    },
};

/// 游戏设置中绑定的 Windows 虚拟键码。Esc 由游戏固定使用。
#[derive(Debug, Clone, Copy)]
pub struct Bindings {
    pub pause: u16,
    pub speed: u16,
    pub skill: u16,
    pub retreat: u16,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            pause: VK_SPACE,
            speed: b'F'.into(),
            skill: b'E'.into(),
            retreat: b'Q'.into(),
        }
    }
}
impl Bindings {
    fn resolve(self, key: Key) -> u16 {
        match key {
            Key::Escape => VK_ESCAPE,
            Key::PauseBattle => self.pause,
            Key::ChangeSpeed => self.speed,
            Key::ReleaseSkill => self.skill,
            Key::Retreat => self.retreat,
        }
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[derive(Debug)]
struct ApiError(&'static str, io::Error);
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} failed: {}", self.0, self.1)
    }
}
impl std::error::Error for ApiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.1)
    }
}

fn check_api(api: &'static str, call: impl FnOnce() -> i32) -> io::Result<()> {
    unsafe { windows_sys::Win32::Foundation::SetLastError(0) };
    if call() != 0 {
        return Ok(());
    }
    Err(api_error(api))
}

fn api_error(api: &'static str) -> io::Error {
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(0) {
        if api == "SendInput" {
            return io::Error::other(
                "SendInput inserted no input and supplied no error code; check the game and caller integrity levels",
            );
        }
        io::Error::other(format!("{api} failed without OS error code"))
    } else {
        io::Error::new(error.kind(), ApiError(api, error))
    }
}

/// Physical dimensions of the foreground client about to receive input.
pub fn foreground_client_size(pid: u32) -> io::Result<ClientSize> {
    let _dpi = per_monitor_dpi()?;
    client_size(foreground(pid)?)
}

fn foreground(pid: u32) -> io::Result<HWND> {
    let hwnd = unsafe { GetForegroundWindow() };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
    if pid == 0 || owner != pid || hwnd.is_null() {
        return Err(io::Error::other(
            "game process does not own the foreground window",
        ));
    }
    Ok(hwnd)
}

fn client_size(hwnd: HWND) -> io::Result<ClientSize> {
    let mut rect = RECT::default();
    check_api("GetClientRect", || unsafe {
        GetClientRect(hwnd, &mut rect)
    })?;
    Ok(ClientSize {
        width: rect.right,
        height: rect.bottom,
    })
}

fn screen_point(hwnd: HWND, p: Point) -> io::Result<POINT> {
    let mut point = POINT { x: p.x, y: p.y };
    check_api("ClientToScreen", || unsafe {
        ClientToScreen(hwnd, &mut point)
    })?;
    if unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) } != hwnd {
        return Err(io::Error::other("target point is covered or off-screen"));
    }
    Ok(point)
}

struct DpiContext(DPI_AWARENESS_CONTEXT);
fn per_monitor_dpi() -> io::Result<DpiContext> {
    unsafe { windows_sys::Win32::Foundation::SetLastError(0) };
    let previous =
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if previous.is_null() {
        return Err(api_error("SetThreadDpiAwarenessContext"));
    }
    Ok(DpiContext(previous))
}
impl Drop for DpiContext {
    fn drop(&mut self) {
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

fn send(input: INPUT) -> io::Result<()> {
    check_api("SendInput", || unsafe {
        SendInput(1, &input, size_of::<INPUT>() as i32) as i32
    })
}

fn mapped_scan(hwnd: HWND, vk: u16) -> u32 {
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
        MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC_EX, GetKeyboardLayout(thread))
    }
}

fn key_event(vk: u16, scan: u32, flags: u32) -> KEYBDINPUT {
    if scan & 0xff != 0 && matches!(scan >> 8, 0 | 0xe0) {
        let extended = if scan >> 8 == 0xe0 || vk == VK_NUMLOCK {
            KEYEVENTF_EXTENDEDKEY
        } else {
            0
        };
        return KEYBDINPUT {
            wScan: (scan & 0xff) as u16,
            dwFlags: flags | KEYEVENTF_SCANCODE | extended,
            ..Default::default()
        };
    }
    // Preserve virtual-key dispatch for keys without a single representable scan code.
    let flags = match vk {
        VK_RCONTROL | VK_RMENU | VK_PRIOR | VK_NEXT | VK_END | VK_HOME | VK_LEFT | VK_UP
        | VK_RIGHT | VK_DOWN | VK_INSERT | VK_DELETE | VK_DIVIDE | VK_NUMLOCK => {
            flags | KEYEVENTF_EXTENDEDKEY
        }
        _ => flags,
    };
    KEYBDINPUT {
        wVk: vk,
        dwFlags: flags,
        ..Default::default()
    }
}

fn keyboard(vk: u16, scan: u32, flags: u32) -> io::Result<()> {
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: key_event(vk, scan, flags),
        },
    })
}

fn mouse(flags: u32) -> io::Result<()> {
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    })
}

enum TouchDevice {
    Local,
    Remote(std::num::NonZeroIsize),
}
impl TouchDevice {
    fn open() -> io::Result<Self> {
        if unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 {
            let device =
                unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 1, POINTER_FEEDBACK_DEFAULT) };
            return std::num::NonZeroIsize::new(device as isize)
                .map(Self::Remote)
                .ok_or_else(|| api_error("CreateSyntheticPointerDevice"));
        }
        check_api("InitializeTouchInjection", || unsafe {
            InitializeTouchInjection(1, TOUCH_FEEDBACK_DEFAULT)
        })?;
        Ok(Self::Local)
    }
    fn handle(&self) -> Option<HSYNTHETICPOINTERDEVICE> {
        match self {
            Self::Local => None,
            Self::Remote(handle) => Some(handle.get() as HSYNTHETICPOINTERDEVICE),
        }
    }
}
impl Drop for TouchDevice {
    fn drop(&mut self) {
        if let Some(h) = self.handle() {
            unsafe { DestroySyntheticPointerDevice(h) }
        };
    }
}

fn touch(p: POINT, flags: u32, device: Option<HSYNTHETICPOINTERDEVICE>) -> io::Result<()> {
    let mut info = POINTER_TOUCH_INFO {
        pointerInfo: POINTER_INFO {
            pointerType: PT_TOUCH,
            pointerId: 1,
            pointerFlags: flags,
            ptPixelLocation: p,
            ..Default::default()
        },
        ..Default::default()
    };
    if device.is_none() {
        info.touchMask = TOUCH_MASK_CONTACTAREA | TOUCH_MASK_PRESSURE | TOUCH_MASK_ORIENTATION;
        info.rcContact = RECT {
            left: p.x - 2,
            top: p.y - 2,
            right: p.x + 2,
            bottom: p.y + 2,
        };
        info.pressure = 512;
        info.orientation = 90;
    }
    let start = Instant::now();
    loop {
        let ok = match device {
            Some(h) => {
                let input = POINTER_TYPE_INFO {
                    r#type: PT_TOUCH,
                    Anonymous: POINTER_TYPE_INFO_0 { touchInfo: info },
                };
                unsafe { InjectSyntheticPointerInput(h, &input, 1) }
            }
            None => unsafe { InjectTouchInput(1, &info) },
        };
        match check(ok) {
            Err(e)
                if e.raw_os_error() == Some(ERROR_NOT_READY as i32)
                    && start.elapsed() < Duration::from_millis(5) =>
            {
                std::hint::spin_loop()
            }
            Err(e) => {
                let api = if device.is_some() {
                    "InjectSyntheticPointerInput"
                } else {
                    "InjectTouchInput"
                };
                return Err(io::Error::new(
                    e.kind(),
                    format!("{api}({flags:#x}, {}, {}) failed: {e}", p.x, p.y),
                ));
            }
            Ok(()) => return Ok(()),
        }
    }
}

/// 从上一个输入完成时起计时，窗口检查和线程调度已消耗的时间计入间隔。
fn wait_since(
    start: Instant,
    interval: Duration,
    validate: &impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    const SPIN_TAIL: Duration = Duration::from_micros(500);
    const RECHECK: Duration = Duration::from_millis(20);
    loop {
        let left = interval.saturating_sub(start.elapsed());
        if left.is_zero() {
            return validate();
        }
        if left > RECHECK + SPIN_TAIL {
            std::thread::sleep(RECHECK);
            validate()?;
        } else if left > SPIN_TAIL {
            std::thread::sleep(left - SPIN_TAIL);
        } else {
            std::hint::spin_loop();
        }
    }
}

#[derive(Clone, Copy)]
enum Release {
    Key { vk: u16, scan: u32 },
    Mouse,
    Touch(POINT, u32),
}

impl Release {
    fn send(self, device: Option<HSYNTHETICPOINTERDEVICE>) -> io::Result<()> {
        match self {
            Self::Key { vk, scan } => keyboard(vk, scan, KEYEVENTF_KEYUP),
            Self::Mouse => mouse(MOUSEEVENTF_LEFTUP),
            Self::Touch(p, flags) => touch(p, flags, device),
        }
    }
}

struct InputState {
    held: Vec<Release>,
    touch_device: Option<TouchDevice>,
}
static STATE: Mutex<InputState> = Mutex::new(InputState {
    held: Vec::new(),
    touch_device: None,
});

impl InputState {
    fn release(&mut self, i: usize) -> io::Result<()> {
        self.held[i].send(self.touch_device.as_ref().and_then(TouchDevice::handle))?;
        self.held.remove(i);
        Ok(())
    }

    fn cleanup(&mut self) -> io::Result<()> {
        let device = self.touch_device.as_ref().and_then(TouchDevice::handle);
        self.cleanup_with(|r| r.send(device))
    }

    fn cleanup_with(&mut self, mut send: impl FnMut(Release) -> io::Result<()>) -> io::Result<()> {
        let mut result = Ok(());
        for i in (0..self.held.len()).rev() {
            match send(self.held[i]) {
                Ok(()) => {
                    self.held.remove(i);
                }
                Err(e) => result = Err(e),
            }
        }
        result
    }

    fn touch(&mut self, p: POINT, flags: u32) -> io::Result<()> {
        if self.touch_device.is_none() {
            self.touch_device = Some(TouchDevice::open()?);
        }
        touch(
            p,
            flags,
            self.touch_device.as_ref().and_then(TouchDevice::handle),
        )
    }

    fn start_contact(&mut self, p: POINT) -> io::Result<()> {
        self.touch(
            p,
            POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN,
        )?;
        self.held.push(Release::Touch(p, POINTER_FLAG_UP));
        Ok(())
    }

    fn tap(&mut self, p: POINT) -> io::Result<()> {
        self.start_contact(p)?;
        self.touch(
            p,
            POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE,
        )?;
        self.release(self.held.len() - 1)
    }

    fn step(&mut self, hwnd: HWND, keys: Bindings, step: Step) -> io::Result<()> {
        match step {
            Step::KeyDown(key) => {
                let vk = keys.resolve(key);
                let scan = mapped_scan(hwnd, vk);
                keyboard(vk, scan, 0)?;
                self.held.push(Release::Key { vk, scan });
            }
            Step::KeyUp(key) => {
                let vk = keys.resolve(key);
                let i = self
                    .held
                    .iter()
                    .position(|r| matches!(r, Release::Key { vk: held, .. } if *held == vk))
                    .ok_or_else(|| io::Error::other("unpaired key release"))?;
                self.release(i)?;
            }
            Step::Wait(_) => unreachable!("waits are handled by the sequence clock"),
            Step::MouseClick(target) => {
                let p = screen_point(hwnd, target)?;
                check_api("SetCursorPos", || unsafe { SetCursorPos(p.x, p.y) })?;
                mouse(MOUSEEVENTF_LEFTDOWN)?;
                self.held.push(Release::Mouse);
                self.release(self.held.len() - 1)?;
            }
            Step::TouchTap(target) => self.tap(screen_point(hwnd, target)?)?,
            Step::TouchDown(target) => {
                if self.held.iter().any(|r| matches!(r, Release::Touch(..))) {
                    return Err(io::Error::other("touch pointer is already down"));
                }
                let p = screen_point(hwnd, target)?;
                self.start_contact(p)?;
            }
            Step::TouchMove(target) => {
                let p = screen_point(hwnd, target)?;
                let index = self
                    .held
                    .iter()
                    .rposition(|r| matches!(r, Release::Touch(_, _)))
                    .ok_or_else(|| io::Error::other("unpaired touch move"))?;
                self.touch(
                    p,
                    POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE,
                )?;
                self.held[index] = Release::Touch(p, POINTER_FLAG_UP);
            }
            Step::TouchUp(target) => {
                let p = screen_point(hwnd, target)?;
                let index = self
                    .held
                    .iter()
                    .rposition(|r| matches!(r, Release::Touch(_, _)))
                    .ok_or_else(|| io::Error::other("unpaired touch release"))?;
                self.touch(p, POINTER_FLAG_UP)?;
                self.held.remove(index);
            }
            Step::RestorePointer(target) => {
                let p = screen_point(hwnd, target)?;
                self.touch(p, POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE)?;
                self.held.push(Release::Touch(p, POINTER_FLAG_UPDATE));
                self.release(self.held.len() - 1)?;
                check_api("SetCursorPos", || unsafe { SetCursorPos(p.x, p.y) })?;
            }
        }
        Ok(())
    }
}

/// 对指定游戏 PID 的前台窗口同步执行一次动作。同一进程内的调用串行执行。
/// 成功表示输入已发送。发生错误时可能已执行了部分动作，重试前应重新观察游戏。
pub fn execute(game_pid: u32, action: Action, timing: Timing, keys: Bindings) -> io::Result<()> {
    execute_timed(game_pid, action, timing, keys).map(|_| ())
}

pub fn execute_with_abort(
    game_pid: u32,
    action: Action,
    timing: Timing,
    keys: Bindings,
    abort: &AbortSignal,
) -> io::Result<()> {
    execute_timed_with_abort(game_pid, action, timing, keys, abort).map(|_| ())
}

pub fn execute_timed_with_abort(
    game_pid: u32,
    action: Action,
    timing: Timing,
    keys: Bindings,
    abort: &AbortSignal,
) -> io::Result<ExecutionTiming> {
    execute_timed_inner(game_pid, action, timing, keys, Some(abort))
}

/// 执行同一动作并返回主机侧时序。游戏采样和显示延迟需由调用方观察。
pub fn execute_timed(
    game_pid: u32,
    action: Action,
    timing: Timing,
    keys: Bindings,
) -> io::Result<ExecutionTiming> {
    execute_timed_inner(game_pid, action, timing, keys, None)
}

fn execute_timed_inner(
    game_pid: u32,
    action: Action,
    timing: Timing,
    keys: Bindings,
    abort: Option<&AbortSignal>,
) -> io::Result<ExecutionTiming> {
    let mut state = STATE
        .lock()
        .map_err(|_| io::Error::other("input mutex poisoned"))?;
    state.cleanup()?;
    if abort.is_some_and(AbortSignal::is_aborted) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "execution aborted",
        ));
    }
    let _dpi = per_monitor_dpi()?;
    let hwnd = foreground(game_pid)?;
    let size = client_size(hwnd)?;
    let steps = action
        .plan(size, timing)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    for step in &steps {
        if let Step::KeyDown(key) = *step
            && (!(8..=254).contains(&keys.resolve(key))
                || (matches!(action, Action::Advance(_)) && keys.pause == VK_ESCAPE))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid or overlapping game key binding",
            ));
        }
    }
    let validate = || {
        if abort.is_some_and(AbortSignal::is_aborted) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "execution aborted",
            ));
        }
        if foreground(game_pid)? != hwnd || client_size(hwnd)? != size {
            return Err(io::Error::other("game window changed during action"));
        }
        Ok(())
    };
    let started = Instant::now();
    let mut last_input = started;
    let mut pending_wait = Duration::ZERO;
    let mut waited = false;
    let mut max_wait_overrun = Duration::ZERO;
    let result = steps.into_iter().try_for_each(|step| {
        if let Step::Wait(duration) = step {
            pending_wait = pending_wait.saturating_add(duration);
            waited = true;
            return wait_since(last_input, pending_wait, &validate);
        }
        validate()?;
        if waited {
            max_wait_overrun =
                max_wait_overrun.max(last_input.elapsed().saturating_sub(pending_wait));
        }
        state.step(hwnd, keys, step)?;
        last_input = Instant::now();
        pending_wait = Duration::ZERO;
        waited = false;
        Ok(())
    });
    let finished = Instant::now();
    if waited {
        max_wait_overrun = max_wait_overrun.max(last_input.elapsed().saturating_sub(pending_wait));
    }
    let cleanup = state.cleanup();
    result.and(cleanup)?;
    Ok(ExecutionTiming {
        elapsed: finished.duration_since(started),
        max_wait_overrun,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_uses_the_same_physical_scan_for_press_and_release() {
        let layout = unsafe { GetKeyboardLayout(0) };
        let scan = unsafe { MapVirtualKeyExW(VK_SPACE.into(), MAPVK_VK_TO_VSC_EX, layout) };
        assert_eq!(scan, 0x39);
        for flags in [0, KEYEVENTF_KEYUP] {
            let event = key_event(VK_SPACE, scan, flags);
            assert_eq!(
                (event.wVk, event.wScan, event.dwFlags),
                (0, 0x39, KEYEVENTF_SCANCODE | flags)
            );
        }
    }

    #[test]
    fn extended_and_unmapped_bindings_keep_their_key_identity() {
        let right = key_event(VK_RCONTROL, 0xe01d, 0);
        assert_eq!(
            (right.wScan, right.dwFlags),
            (0x1d, KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY)
        );
        let keypad = key_event(VK_NUMPAD4, 0x4b, 0);
        assert_eq!((keypad.wScan, keypad.dwFlags), (0x4b, KEYEVENTF_SCANCODE));
        for scan in [0, 0xe11d] {
            let event = key_event(VK_PAUSE, scan, KEYEVENTF_KEYUP);
            assert_eq!(
                (event.wVk, event.wScan, event.dwFlags),
                (VK_PAUSE, 0, KEYEVENTF_KEYUP)
            );
        }
    }

    #[test]
    fn cancelled_execution_rejects_before_window_lookup() {
        let abort = AbortSignal::new();
        abort.clone().abort();
        let error = execute_with_abort(
            0,
            Action::ToggleSpeed,
            Timing::default(),
            Bindings::default(),
            &abort,
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn input_rejection_without_last_error_identifies_dispatch_failure() {
        let err = check_api("SendInput", || 0).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Other);
        assert!(err.to_string().contains("SendInput inserted no input"));
    }

    #[test]
    fn api_failure_names_call_and_preserves_nonzero_code_as_source() {
        let zero = check_api("EnumDisplaySettingsW", || 0).unwrap_err();
        assert_eq!(
            zero.to_string(),
            "EnumDisplaySettingsW failed without OS error code"
        );
        let denied = check_api("EnumWindows", || {
            unsafe { windows_sys::Win32::Foundation::SetLastError(5) };
            0
        })
        .unwrap_err();
        assert!(denied.to_string().contains("EnumWindows"));
        let detail = denied
            .get_ref()
            .unwrap()
            .downcast_ref::<ApiError>()
            .unwrap();
        assert_eq!(detail.1.raw_os_error(), Some(5));
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn duplicate_touch_is_rejected_before_window_lookup() {
        let mut state = InputState {
            held: vec![Release::Touch(POINT::default(), POINTER_FLAG_UP)],
            touch_device: None,
        };
        let error = state
            .step(
                std::ptr::null_mut(),
                Bindings::default(),
                Step::TouchDown(Point { x: 0, y: 0 }),
            )
            .unwrap_err();
        assert_eq!(error.to_string(), "touch pointer is already down");
        assert_eq!(state.held.len(), 1);
    }

    #[test]
    fn interrupted_drag_cleanup_releases_last_contact_and_retains_failed_releases() {
        let mut state = InputState {
            held: vec![
                Release::Key {
                    vk: VK_SPACE,
                    scan: 0x39,
                },
                Release::Touch(POINT { x: 234, y: 567 }, POINTER_FLAG_UP),
            ],
            touch_device: None,
        };
        let mut touches = 0;
        let result = state.cleanup_with(|release| match release {
            Release::Touch(p, flags) => {
                assert_eq!((p.x, p.y, flags), (234, 567, POINTER_FLAG_UP));
                touches += 1;
                Ok(())
            }
            _ => Err(io::Error::other("release unavailable")),
        });
        assert!(result.is_err());
        assert_eq!(touches, 1);
        assert!(matches!(
            state.held.as_slice(),
            [Release::Key {
                vk: VK_SPACE,
                scan: 0x39
            }]
        ));
        state.cleanup_with(|_| Ok(())).unwrap();
        assert!(state.held.is_empty());
    }

    /// 用 release 构建单独运行，观测当前机器调度抖动。全过程只运行等待器。
    #[test]
    #[ignore = "local timing measurement"]
    fn measure_wait_jitter() {
        for ms in [9, 16, 30, 50] {
            let interval = Duration::from_millis(ms);
            let mut late = [Duration::ZERO; 50];
            for sample in &mut late {
                let start = Instant::now();
                wait_since(start, interval, &|| Ok(())).unwrap();
                *sample = start.elapsed().checked_sub(interval).expect("early wake");
            }
            late.sort_unstable();
            println!(
                "{ms} ms (50 samples): p50={:?}, p95={:?}, max={:?}",
                late[24], late[47], late[49]
            );
        }
    }

    #[test]
    fn wait_respects_minimum_hold_and_rechecks_long_intervals() {
        let start = Instant::now();
        let interval = Duration::from_millis(8);
        wait_since(start, interval, &|| Ok(())).unwrap();
        assert!(start.elapsed() >= interval);
        let result = wait_since(Instant::now(), Duration::from_secs(2), &|| {
            Err(io::Error::other("focus lost"))
        });
        assert_eq!(result.unwrap_err().to_string(), "focus lost");
    }

    #[test]
    fn rejects_missing_target_and_restores_thread_dpi() {
        let before = unsafe { GetThreadDpiAwarenessContext() };
        let error = execute(
            0,
            Action::ToggleSpeed,
            Timing::default(),
            Bindings::default(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("foreground window"));
        let after = unsafe { GetThreadDpiAwarenessContext() };
        assert_ne!(unsafe { AreDpiAwarenessContextsEqual(before, after) }, 0);
    }
}
