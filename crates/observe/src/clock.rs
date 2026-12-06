use crate::{
    analysis::scanner::BattleState,
    capture::{CaptureBackend, CapturedFrame},
    engine::{Analyzer, TimingDebug},
};
use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, serde::Serialize)]
pub struct ClockSample {
    pub frame_id: u64,
    pub elapsed_frames: u64,
    pub cycle_frame: Option<u32>,
    pub total_frames_in_cycle: u32,
    pub battle_state: BattleState,
    pub cost_is_negative: bool,
    /// Pointer overlaps the cost bar sampling line (including cursor footprint).
    pub cursor_blocked: bool,
    pub capture_timestamp_ns: u64,
    pub capture_duration_us: u64,
    pub timing_debug: Option<TimingDebug>,
}
#[derive(Clone)]
pub struct Observation {
    pub frame: CapturedFrame,
    pub sample: ClockSample,
}
impl Observation {
    /// Menus and settlement screens can contain card-like artwork in the battle HUD region.
    pub fn visible_slot_count(&self, configured: usize) -> usize {
        use crate::analysis::scanner::BattleState::*;
        match self.sample.battle_state {
            NotInBattle | BeforeOrAfterBattle | BattleBegin => 0,
            _ => configured,
        }
    }
}

pub trait FrameClock {
    /// Most recently published frame, or None before the first capture. Never waits for a frame.
    fn latest_sample(&self) -> io::Result<Option<Observation>>;
    fn set_cost_recovery_required(&self, required: f64) -> io::Result<()>;
    fn reset_timer(&self) -> io::Result<()>;
    /// Oldest retained sample strictly beyond the watermark. Blocks only when necessary.
    fn wait_sample_after(
        &self,
        watermark_frame_id: u64,
        timeout: Duration,
    ) -> io::Result<Observation>;
}
#[derive(Default)]
struct History {
    analyzer: Analyzer,
    frames: VecDeque<Observation>,
    failure: Option<String>,
}
pub struct EmbeddedRulerClock {
    history: Arc<(Mutex<History>, Condvar)>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl EmbeddedRulerClock {
    pub fn start<B: CaptureBackend + 'static>(
        backend: B,
        required: f64,
        ui_scaler: f64,
    ) -> io::Result<Self> {
        Self::start_at(backend, required, ui_scaler, 0)
    }
    /// Seed a newly attached clock with an independently known paused battle frame.
    pub fn start_at<B: CaptureBackend + 'static>(
        mut backend: B,
        required: f64,
        ui_scaler: f64,
        current_frame: u64,
    ) -> io::Result<Self> {
        let mut analyzer = Analyzer::new();
        analyzer
            .set_cost_recovery_required(required)
            .map_err(io::Error::other)?;
        analyzer.set_ui_scaler(ui_scaler);
        analyzer.adjust_timer(current_frame.try_into().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "current frame exceeds analyzer range",
            )
        })?);
        backend.connect().map_err(io::Error::other)?;
        let history = Arc::new((
            Mutex::new(History {
                analyzer,
                ..History::default()
            }),
            Condvar::new(),
        ));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::clone(&history);
        let stopping = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("arknights-observe".into())
            .spawn(move || {
                let origin = Instant::now();
                let mut id = 0;
                let mut size = (0, 0);
                let run = (|| -> Result<(), String> {
                    #[cfg(windows)]
                    let _dpi = crate::capture::wgc::DpiGuard::enter()?;
                    while !stopping.load(Ordering::Acquire) {
                        let start = Instant::now();
                        let frame = match backend.capture_frame() {
                            Err(e) if e.contains("target resized") => {
                                backend.disconnect();
                                backend.connect()?;
                                size = backend.dimensions();
                                let mut state = shared.0.lock().unwrap();
                                state.analyzer.set_roi(size.0 as i32, size.1 as i32);
                                state.frames.clear();
                                continue;
                            }
                            Err(e)
                                if e.contains("within timeout")
                                    || e.contains("signalled but no frame") =>
                            {
                                continue;
                            }
                            result => result?,
                        };
                        let timestamp = origin.elapsed().as_nanos() as u64;
                        let capture_duration_us = start.elapsed().as_micros() as u64;
                        let cursor = backend.cursor_position();
                        let mut state = shared.0.lock().unwrap();
                        let analyzer = &mut state.analyzer;
                        if size != (frame.width, frame.height) {
                            size = (frame.width, frame.height);
                            analyzer.set_roi(size.0 as i32, size.1 as i32);
                        }
                        let result = analyzer.analyze_captured_frame(&frame)?;
                        id += 1;
                        let sample = ClockSample {
                            frame_id: id,
                            elapsed_frames: result.elapsed_frames.max(0) as u64,
                            cycle_frame: result.logical_frame.and_then(|f| f.try_into().ok()),
                            total_frames_in_cycle: result.total_frames_in_cycle.max(0) as u32,
                            battle_state: result.battle_state,
                            cost_is_negative: result.cost_is_negative,
                            cursor_blocked: cursor.zip(analyzer.roi()).is_some_and(
                                |((x, y), (left, right, bar_y))| {
                                    let margin = (frame.height / 45).max(1) as i32;
                                    i64::from(x) >= i64::from(left) - i64::from(margin)
                                        && i64::from(x) <= i64::from(right) + i64::from(margin)
                                        && y.abs_diff(bar_y) <= margin as u32
                                },
                            ),
                            capture_timestamp_ns: timestamp,
                            capture_duration_us,
                            timing_debug: result.timing_debug,
                        };
                        if state.frames.len() == 4 {
                            state.frames.pop_front();
                        }
                        state.frames.push_back(Observation { frame, sample });
                        shared.1.notify_all();
                    }
                    Ok(())
                })();
                backend.disconnect();
                if let Err(e) = run {
                    shared.0.lock().unwrap().failure = Some(e);
                    shared.1.notify_all();
                }
            })?;
        Ok(Self {
            history,
            stop,
            worker: Some(worker),
        })
    }
}
impl FrameClock for EmbeddedRulerClock {
    fn latest_sample(&self) -> io::Result<Option<Observation>> {
        let state = self
            .history
            .0
            .lock()
            .map_err(|_| io::Error::other("capture worker poisoned"))?;
        if let Some(e) = &state.failure {
            return Err(io::Error::other(e.clone()));
        }
        Ok(state.frames.back().cloned())
    }
    fn set_cost_recovery_required(&self, required: f64) -> io::Result<()> {
        let mut state = self
            .history
            .0
            .lock()
            .map_err(|_| io::Error::other("capture worker poisoned"))?;
        if state
            .analyzer
            .update_cost_recovery_required(required)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?
        {
            state.frames.clear();
        }
        Ok(())
    }
    fn reset_timer(&self) -> io::Result<()> {
        let mut state = self
            .history
            .0
            .lock()
            .map_err(|_| io::Error::other("capture worker poisoned"))?;
        state.analyzer.reset_timer();
        state.frames.clear();
        Ok(())
    }
    fn wait_sample_after(&self, watermark: u64, timeout: Duration) -> io::Result<Observation> {
        let (lock, cv) = &*self.history;
        let state = lock
            .lock()
            .map_err(|_| io::Error::other("capture worker poisoned"))?;
        let (state, _) = cv
            .wait_timeout_while(state, timeout, |s| {
                s.failure.is_none()
                    && s.frames
                        .back()
                        .is_none_or(|o| o.sample.frame_id <= watermark)
            })
            .map_err(|_| io::Error::other("capture worker poisoned"))?;
        if let Some(e) = &state.failure {
            return Err(io::Error::other(e.clone()));
        }
        state
            .frames
            .iter()
            .find(|o| o.sample.frame_id > watermark)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "no newer observation"))
    }
}
impl Drop for EmbeddedRulerClock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analysis::scanner::PixelFormat, capture::WindowInfo};
    use std::sync::{atomic::AtomicUsize, mpsc};

    struct Mock {
        events: mpsc::Receiver<Result<(), String>>,
        connects: Arc<AtomicUsize>,
        disconnects: Arc<AtomicUsize>,
        fail_connect: bool,
        caller: thread::ThreadId,
    }
    impl CaptureBackend for Mock {
        fn connect(&mut self) -> Result<(), String> {
            let first = self.connects.fetch_add(1, Ordering::SeqCst) == 0;
            assert_eq!(thread::current().id() == self.caller, first);
            #[cfg(windows)]
            if !first {
                use windows::Win32::UI::HiDpi::*;
                assert!(
                    unsafe {
                        AreDpiAwarenessContextsEqual(
                            GetThreadDpiAwarenessContext(),
                            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                        )
                    }
                    .as_bool()
                );
            }
            if self.fail_connect {
                Err("window unavailable".into())
            } else {
                Ok(())
            }
        }
        fn capture_frame(&mut self) -> Result<CapturedFrame, String> {
            self.events
                .recv_timeout(Duration::from_millis(5))
                .map_err(|_| "within timeout")??;
            let (width, height) = self.dimensions();
            Ok(CapturedFrame {
                width,
                height,
                format: PixelFormat::Bgra,
                pixels: vec![0; (width * height * 4) as usize].into(),
            })
        }
        fn disconnect(&mut self) {
            self.disconnects.fetch_add(1, Ordering::SeqCst);
        }
        fn dimensions(&self) -> (u32, u32) {
            (160 * self.connects.load(Ordering::SeqCst) as u32, 90)
        }
        fn cursor_position(&self) -> Option<(i32, i32)> {
            let (left, _, y) = crate::analysis::roi::find_cost_bar_roi(160, 90);
            Some((left, y))
        }
        fn window_info(&self) -> Option<WindowInfo> {
            None
        }
    }
    fn mock() -> (Mock, mpsc::Sender<Result<(), String>>) {
        let (tx, events) = mpsc::channel();
        (
            Mock {
                events,
                connects: Default::default(),
                disconnects: Default::default(),
                fail_connect: false,
                caller: thread::current().id(),
            },
            tx,
        )
    }
    #[test]
    fn startup_and_worker_failures_reach_caller() {
        let (mut backend, _) = mock();
        backend.fail_connect = true;
        assert_eq!(
            EmbeddedRulerClock::start(backend, 1.0, 1.0)
                .err()
                .unwrap()
                .to_string(),
            "window unavailable"
        );
        let (backend, tx) = mock();
        let clock = EmbeddedRulerClock::start(backend, 1.0, 1.0).unwrap();
        tx.send(Err("capture lost".into())).unwrap();
        assert_eq!(
            clock
                .wait_sample_after(0, Duration::from_secs(2))
                .err()
                .unwrap()
                .to_string(),
            "capture lost"
        );
        assert!(clock.latest_sample().is_err());
    }
    #[test]
    fn newly_attached_clock_uses_known_frame_independently_of_plan_cutoff() {
        let (backend, tx) = mock();
        let clock = EmbeddedRulerClock::start_at(backend, 1., 1., 123).unwrap();
        tx.send(Ok(())).unwrap();
        assert_eq!(
            clock
                .wait_sample_after(0, Duration::from_secs(2))
                .unwrap()
                .sample
                .elapsed_frames,
            123
        );
    }
    #[test]
    fn calibration_only_invalidates_samples_when_fixed_point_value_changes() {
        let (backend, tx) = mock();
        let clock = EmbeddedRulerClock::start(backend, 1., 1.).unwrap();
        tx.send(Ok(())).unwrap();
        let id = clock
            .wait_sample_after(0, Duration::from_secs(2))
            .unwrap()
            .sample
            .frame_id;
        for invalid in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(clock.set_cost_recovery_required(invalid).is_err());
        }
        for equivalent in [1., 1. + f64::EPSILON] {
            clock.set_cost_recovery_required(equivalent).unwrap();
            assert_eq!(clock.latest_sample().unwrap().unwrap().sample.frame_id, id);
        }
        clock.set_cost_recovery_required(2.).unwrap();
        assert!(clock.latest_sample().unwrap().is_none());
        tx.send(Ok(())).unwrap();
        assert!(clock.wait_sample_after(id, Duration::from_secs(2)).is_ok());
    }

    #[test]
    fn watermark_resize_reset_and_shutdown() {
        let (backend, tx) = mock();
        let disconnects = backend.disconnects.clone();
        let clock = EmbeddedRulerClock::start(backend, 1.0, 1.0).unwrap();
        assert!(clock.latest_sample().unwrap().is_none());
        let wait = |id| clock.wait_sample_after(id, Duration::from_secs(2)).unwrap();
        for id in 0..3 {
            tx.send(Ok(())).unwrap();
            assert_eq!(wait(id).sample.frame_id, id + 1);
        }
        assert_eq!(wait(0).sample.frame_id, 1);
        let old_pixels = Arc::downgrade(&wait(0).frame.pixels);
        assert!(wait(0).sample.cursor_blocked);
        assert_eq!(clock.latest_sample().unwrap().unwrap().sample.frame_id, 3);
        assert_eq!(
            clock
                .wait_sample_after(3, Duration::from_millis(2))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::TimedOut
        );
        tx.send(Err("target resized".into())).unwrap();
        tx.send(Ok(())).unwrap();
        let resized = wait(3);
        assert!(old_pixels.upgrade().is_none());
        assert!(!resized.sample.cursor_blocked);
        assert_eq!((resized.frame.width, resized.sample.frame_id), (320, 4));
        assert_eq!(disconnects.load(Ordering::SeqCst), 1);
        clock.reset_timer().unwrap();
        assert!(clock.latest_sample().unwrap().is_none());
        assert!(clock.set_cost_recovery_required(-1.).is_err());
        clock.set_cost_recovery_required(2.).unwrap();
        tx.send(Ok(())).unwrap();
        let latest = wait(4);
        assert_eq!(latest.sample.elapsed_frames, 0);
        let latest_pixels = Arc::downgrade(&latest.frame.pixels);
        drop(latest);
        drop(clock);
        assert!(latest_pixels.upgrade().is_none());
        assert_eq!(disconnects.load(Ordering::SeqCst), 2);
    }
}
