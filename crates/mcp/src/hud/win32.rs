use super::*;
use arknights_frame_win32::find_game_windows;
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicIsize},
    thread::{self, JoinHandle},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, SYSTEMTIME, WPARAM},
    Graphics::Gdi::*,
    System::{
        LibraryLoader::GetModuleHandleW,
        Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    },
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const WM_APP_HUD_WAKE: u32 = WM_APP + 1;
const HEADER: i32 = 29;
const ROW: i32 = 22;
static CLASS_ID: AtomicU64 = AtomicU64::new(0);

pub(super) fn local_hms(seconds: i128) -> Option<String> {
    let ticks = u64::try_from((seconds + 11_644_473_600) * 10_000_000).ok()?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0
        {
            return None;
        }
    }
    Some(format!(
        "{:02}:{:02}:{:02}",
        local.wHour, local.wMinute, local.wSecond
    ))
}

#[derive(Default)]
struct Wake {
    hwnd: AtomicIsize,
    posted: AtomicBool,
    stop: AtomicBool,
}
impl Wake {
    fn post(&self) {
        let hwnd = self.hwnd.load(Ordering::Acquire) as HWND;
        if !hwnd.is_null() && !self.posted.swap(true, Ordering::AcqRel) {
            // The timer also drains the queue if posting fails.
            unsafe {
                PostMessageW(hwnd, WM_APP_HUD_WAKE, 0, 0);
            }
        }
    }
}
pub(crate) struct HudGuard {
    handle: HudHandle,
    wake: Arc<Wake>,
    thread: Option<JoinHandle<()>>,
}
impl Drop for HudGuard {
    fn drop(&mut self) {
        // Shutdown must survive a full event queue.
        self.wake.stop.store(true, Ordering::Release);
        self.handle.emit(HudEvent::Shutdown);
        self.wake.post();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
pub(crate) fn spawn_hud() -> (HudHandle, Option<HudGuard>) {
    let wake = Arc::new(Wake::default());
    let poster = wake.clone();
    let (handle, rx) = HudHandle::with_wake(Some(Box::new(move || poster.post())));
    let worker = wake.clone();
    let (ready, initialized) = mpsc::channel();
    let Ok(thread) = thread::Builder::new()
        .name("mcp-hud".into())
        .spawn(move || run(worker, rx, ready))
    else {
        return (HudHandle::disabled(), None);
    };
    if initialized.recv().is_err() {
        let _ = thread.join();
        return (HudHandle::disabled(), None);
    }
    let guard = HudGuard {
        handle: handle.clone(),
        wake,
        thread: Some(thread),
    };
    (handle, Some(guard))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
struct View {
    state: HudState,
    dpi: u32,
    font: Option<(u32, GdiObject)>,
}

fn run(wake: Arc<Wake>, rx: Receiver<HudEvent>, ready: mpsc::Sender<()>) {
    // All window operations and GDI objects belong to this thread. The view has
    // a stable address until after DestroyWindow and is only borrowed by WM_PAINT.
    let view = RefCell::new(View {
        state: HudState::default(),
        dpi: 96,
        font: None,
    });
    let class_name = wide(&format!(
        "ArknightsMcpHud.{}.{}",
        std::process::id(),
        CLASS_ID.fetch_add(1, Ordering::Relaxed)
    ));
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return;
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if !hwnd.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw const view) as _);
            if SetLayeredWindowAttributes(hwnd, 0, 218, LWA_ALPHA) != 0
                && SetTimer(hwnd, 1, 80, None) != 0
            {
                wake.hwnd.store(hwnd as isize, Ordering::Release);
                let _ = ready.send(());
                message_loop(hwnd, &view, &wake, rx);
                wake.hwnd.store(0, Ordering::Release);
            }
            if IsWindow(hwnd) != 0 {
                KillTimer(hwnd, 1);
                DestroyWindow(hwnd);
            }
        }
        UnregisterClassW(class_name.as_ptr(), instance);
    }
}

fn message_loop(hwnd: HWND, view: &RefCell<View>, wake: &Wake, rx: Receiver<HudEvent>) {
    unsafe {
        let mut last = None;
        let mut discovery = Discovery::default();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == hwnd && matches!(msg.message, WM_APP_HUD_WAKE | WM_TIMER) {
                wake.posted.store(false, Ordering::Release);
                if wake.stop.load(Ordering::Acquire) {
                    break;
                }
                let mut changed = false;
                for event in rx.try_iter() {
                    if event == HudEvent::Shutdown || wake.stop.load(Ordering::Acquire) {
                        wake.stop.store(true, Ordering::Release);
                        break;
                    }
                    view.borrow_mut().state.apply(event);
                    changed = true;
                }
                if wake.stop.load(Ordering::Acquire) {
                    break;
                }
                let next = placement(&view.borrow().state, &mut discovery);
                if let Some(p) = next {
                    let (after, order_flags) = z_order(hwnd, p, last);
                    if next != last || order_flags != SWP_NOZORDER {
                        view.borrow_mut().dpi = p.dpi;
                        if SetWindowPos(
                            hwnd,
                            after,
                            p.x,
                            p.y,
                            p.w,
                            p.h,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW | order_flags,
                        ) != 0
                        {
                            changed |= next != last;
                            last = next;
                        }
                    }
                } else if last.take().is_some() {
                    ShowWindow(hwnd, SW_HIDE);
                }
                if changed {
                    InvalidateRect(hwnd, null(), 0);
                }
            } else {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Placement {
    target: HWND,
    foreground: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    dpi: u32,
}
fn scaled(n: i32, dpi: u32) -> i32 {
    ((i64::from(n) * i64::from(dpi) + 48) / 96) as i32
}
fn z_order(hwnd: HWND, p: Placement, last: Option<Placement>) -> (HWND, u32) {
    unsafe {
        let topmost = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
        if p.foreground {
            if !topmost || last.is_none_or(|old| !old.foreground || old.target != p.target) {
                return (HWND_TOPMOST, 0);
            }
        } else {
            if topmost {
                SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
            // Demotion can change the predecessor, even if neither window moved.
            let above = GetWindow(p.target, GW_HWNDPREV);
            if above != hwnd {
                return (if above.is_null() { HWND_TOP } else { above }, 0);
            }
        }
    }
    (HWND_TOP, SWP_NOZORDER)
}

fn window_pid(hwnd: HWND) -> Option<u32> {
    let mut pid = 0;
    (unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } != 0).then_some(pid)
}

// A preview is local to the UI thread and never becomes a session attachment.
#[derive(Default)]
struct Discovery {
    last_scan: Option<Instant>,
    pid_filter: Option<u32>,
    candidate: Option<(HWND, u32)>,
}
impl Discovery {
    fn target(&mut self, state: &HudState, foreground: HWND) -> Option<(HWND, Option<u32>)> {
        if let Some(hwnd) = state.target_hwnd {
            return Some((hwnd as HWND, state.target_pid));
        }
        // Preserve PID-only attachments to a foreground main window, including
        // custom session backends. Keep following it when focus moves away.
        if let Some(pid) = state.target_pid {
            if window_pid(foreground) == Some(pid)
                && unsafe { GetWindow(foreground, GW_OWNER).is_null() }
            {
                self.candidate = Some((foreground, pid));
            }
            if let Some((hwnd, cached_pid)) = self.candidate
                && cached_pid == pid
                && window_pid(hwnd) == Some(pid)
                && unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
            {
                return Some((hwnd, Some(pid)));
            }
        }
        if self.pid_filter != state.target_pid
            || self
                .last_scan
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
        {
            self.pid_filter = state.target_pid;
            self.last_scan = Some(Instant::now());
            self.candidate = find_game_windows()
                .unwrap_or_default()
                .into_iter()
                .filter(|w| {
                    state.target_pid.is_none_or(|pid| pid == w.pid)
                        && unsafe { IsIconic(w.hwnd as HWND) == 0 }
                })
                .max_by_key(|w| {
                    (
                        w.foreground,
                        i64::from(w.size.width) * i64::from(w.size.height),
                    )
                })
                .map(|w| (w.hwnd as HWND, w.pid));
        }
        self.candidate
            .filter(|(_, pid)| state.target_pid.is_none_or(|p| p == *pid))
            .map(|(hwnd, pid)| (hwnd, Some(pid)))
    }
}

fn placement(state: &HudState, discovery: &mut Discovery) -> Option<Placement> {
    unsafe {
        let foreground = GetForegroundWindow();
        let (target, expected_pid) = discovery.target(state, foreground)?;
        if IsWindow(target) == 0 || IsWindowVisible(target) == 0 || IsIconic(target) != 0 {
            return None;
        }
        let target_pid = window_pid(target)?;
        if expected_pid.is_some_and(|pid| pid != target_pid) {
            return None;
        }
        let (mut rect, mut origin) = (RECT::default(), POINT::default());
        if GetClientRect(target, &mut rect) == 0 || ClientToScreen(target, &mut origin) == 0 {
            return None;
        }
        let dpi = match GetDpiForWindow(target) {
            0 => 96,
            dpi => dpi,
        };
        let margin = scaled(12, dpi);
        let w = scaled(440, dpi)
            .min(rect.right * 3 / 4)
            .min(rect.right - 2 * margin);
        let h = (scaled(HEADER, dpi) + scaled(ROW, dpi) * state.entries.len() as i32 + 2)
            .min(rect.bottom / 2)
            .min(rect.bottom - 2 * margin);
        Some(Placement {
            target,
            foreground: window_pid(foreground) == Some(target_pid),
            x: origin.x + margin,
            y: origin.y + margin,
            w: w.max(1),
            h: h.max(1),
            dpi,
        })
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let view = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<View>;
                if !dc.is_null()
                    && let Some(view) = view.as_ref()
                {
                    paint(hwnd, dc, &mut view.borrow_mut());
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct GdiObject(HGDIOBJ);
impl Drop for GdiObject {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0) };
        }
    }
}

// A bitmap or cached font must outlive its selection into the memory DC.
struct Selected<'a> {
    dc: HDC,
    _object: &'a GdiObject,
    previous: HGDIOBJ,
}
impl<'a> Selected<'a> {
    unsafe fn new(dc: HDC, object: &'a GdiObject) -> Option<Self> {
        if object.0.is_null() {
            return None;
        }
        let previous = unsafe { SelectObject(dc, object.0) };
        if previous.is_null() {
            return None;
        }
        Some(Self {
            dc,
            _object: object,
            previous,
        })
    }
}
impl Drop for Selected<'_> {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
        }
    }
}
fn paint(hwnd: HWND, dc: HDC, view: &mut View) {
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect) == 0 || rect.right <= 0 || rect.bottom <= 0 {
            return;
        }
        let mem = CreateCompatibleDC(dc);
        if mem.is_null() {
            return;
        }
        let bitmap = GdiObject(CreateCompatibleBitmap(dc, rect.right, rect.bottom));
        if let Some(_bitmap) = Selected::new(mem, &bitmap) {
            if view.font.as_ref().is_none_or(|(dpi, _)| *dpi != view.dpi) {
                let font = CreateFontW(
                    -scaled(14, view.dpi),
                    0,
                    0,
                    0,
                    FW_NORMAL as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.into(),
                    0,
                    0,
                    CLEARTYPE_QUALITY.into(),
                    0,
                    windows_sys::w!("Microsoft YaHei UI"),
                );
                view.font = (!font.is_null()).then(|| (view.dpi, GdiObject(font)));
            }
            let _font = view
                .font
                .as_ref()
                .and_then(|(_, font)| Selected::new(mem, font));
            draw(mem, rect, view);
            BitBlt(dc, 0, 0, rect.right, rect.bottom, mem, 0, 0, SRCCOPY);
        }
        DeleteDC(mem);
    }
}
const fn color(rgb: u32) -> u32 {
    ((rgb & 255) << 16) | (rgb & 0xff00) | (rgb >> 16)
}
const RED: u32 = color(0xff757e);
const AMBER: u32 = color(0xffcf79);
fn draw(dc: HDC, rect: RECT, view: &View) {
    let state = &view.state;
    let (mode, accent) = if state.aborted {
        ("ABORTED", RED)
    } else if state.read_only {
        ("READ-ONLY", color(0xb8cee4))
    } else if state.dry_run {
        ("DRY-RUN", AMBER)
    } else {
        ("LIVE", color(0x60dfdc))
    };
    let header = scaled(HEADER, view.dpi);
    let row = scaled(ROW, view.dpi);
    unsafe {
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, color(0x12161c));
        FillRect(dc, &rect, brush);
        SetDCBrushColor(dc, color(0x1c232e));
        FillRect(
            dc,
            &RECT {
                bottom: header,
                ..rect
            },
            brush,
        );
        SetDCBrushColor(dc, accent);
        FrameRect(dc, &rect, brush);
        SetBkMode(dc, TRANSPARENT as i32);
    }
    let line = |text: &str, top, bottom, ink| {
        let text: Vec<_> = text.encode_utf16().collect();
        let pad = scaled(7, view.dpi);
        let mut bounds = RECT {
            left: pad,
            top,
            right: rect.right - pad,
            bottom,
        };
        unsafe {
            SetTextColor(dc, ink);
            DrawTextW(
                dc,
                text.as_ptr(),
                text.len() as i32,
                &mut bounds,
                DT_VCENTER | DT_END_ELLIPSIS | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    };
    let number = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_else(|| "–".into());
    let title = if state.target_hwnd.is_none() && state.target_pid.is_none() {
        format!("[{mode} | {}] waiting attach", state.transport)
    } else {
        format!(
            "[{mode} | {}] {} | rev={} | F{} {}",
            state.transport,
            state.stage_id.as_deref().unwrap_or("unscoped"),
            number(state.state_rev),
            number(state.frame),
            state.battle_state.as_deref().unwrap_or("")
        )
    };
    line(&title, 1, header, accent);
    let available = ((rect.bottom - header - 1) / row).max(0) as usize;
    for (i, entry) in state
        .entries
        .iter()
        .skip(state.entries.len().saturating_sub(available))
        .enumerate()
    {
        let (mark, ink, result) = match &entry.state {
            EntryState::Running => ("▶", AMBER, "执行中".into()),
            EntryState::Finished {
                outcome,
                detail,
                elapsed_ms,
            } => {
                let (mark, ink, code) = match outcome {
                    CallOutcome::Ok => ("✓", color(0xd8e8e4), ""),
                    CallOutcome::DryRun => ("◌", AMBER, ""),
                    CallOutcome::Error(code) => ("✗", RED, code.as_str()),
                    CallOutcome::Aborted => ("!", RED, ""),
                };
                (mark, ink, format!("{code} {detail} {elapsed_ms}ms"))
            }
        };
        let top = header + i as i32 * row;
        line(
            &format!(
                "{} {mark} {} {} {result}",
                entry.time_label, entry.tool, entry.summary
            ),
            top,
            top + row,
            ink,
        );
    }
}
