use crate::{AbortSignal, ClockBackend, ExecutionTiming, InputBackend, RuntimeError};
use arknights_frame_ops::{Action, OperatorAction, Timing};
use arknights_observe::{
    analysis::scanner::BattleState as State,
    clock::{ClockSample, Observation},
};
use std::{
    collections::VecDeque,
    io,
    time::{Duration, Instant},
};

pub fn is_running(state: State) -> bool {
    matches!(
        state,
        State::OneXRunning | State::TwoXRunning | State::PointTwoXRunning
    )
}
fn transition(state: State) -> bool {
    matches!(
        state,
        State::PointTwoXPaused | State::DeployingOperator | State::AdjustingOperatorFacing
    )
}
pub(crate) fn failure(sample: &ClockSample, reason: impl Into<String>) -> RuntimeError {
    RuntimeError::ConfirmationFailed {
        reason: reason.into(),
        frame: sample.elapsed_frames,
    }
}
pub(crate) fn require(
    sample: &ClockSample,
    expected: impl Into<String>,
    matches: bool,
) -> Result<(), RuntimeError> {
    if !matches || sample.cursor_blocked {
        let mut actual = sample.battle_state.as_str().to_owned();
        if sample.cursor_blocked {
            actual.push_str(" (cursor_blocked)");
        }
        return Err(RuntimeError::PreBarrierFailed {
            expected: expected.into(),
            actual,
            frame: sample.elapsed_frames,
        });
    }
    Ok(())
}
pub fn ensure_paused_barrier(
    sample: &ClockSample,
    expected_frame: Option<u64>,
) -> Result<(), RuntimeError> {
    require(
        sample,
        expected_frame.map_or_else(|| "1x_paused".into(), |f| format!("1x_paused at frame {f}")),
        sample.battle_state == State::OneXPaused
            && expected_frame.is_none_or(|f| f == sample.elapsed_frames),
    )
}

/// Holds only the last image and a bounded history of scalar observations.
pub struct Controller<C, I> {
    pub(crate) clock: C,
    pub(crate) input: I,
    pub(crate) abort: AbortSignal,
    pub(crate) timing: Timing,
    pub(crate) revision: u64,
    pub(crate) last: Option<Observation>,
    pub(crate) history: VecDeque<ClockSample>,
    pub(crate) host: ExecutionTiming,
    pub(crate) peak_overrun: Duration,
}
impl<C: ClockBackend, I: InputBackend> Controller<C, I> {
    pub fn new(clock: C, input: I, timing: Timing, abort: AbortSignal) -> Self {
        Self {
            clock,
            input,
            timing,
            abort,
            revision: 0,
            last: None,
            history: VecDeque::new(),
            host: ExecutionTiming::default(),
            peak_overrun: Duration::ZERO,
        }
    }
    pub(crate) fn check_abort(&self) -> Result<(), RuntimeError> {
        if self.abort.is_aborted() {
            Err(RuntimeError::Aborted)
        } else {
            Ok(())
        }
    }
    pub(crate) fn record(&mut self, obs: &Observation) {
        let s = &obs.sample;
        if let Some(last) = &self.last {
            if s.frame_id <= last.sample.frame_id {
                return;
            }
            let p = &last.sample;
            if (
                p.elapsed_frames,
                p.battle_state,
                p.cursor_blocked,
                p.cost_is_negative,
                p.cycle_frame,
                p.total_frames_in_cycle,
                last.frame.width,
                last.frame.height,
            ) != (
                s.elapsed_frames,
                s.battle_state,
                s.cursor_blocked,
                s.cost_is_negative,
                s.cycle_frame,
                s.total_frames_in_cycle,
                obs.frame.width,
                obs.frame.height,
            ) {
                self.revision += 1;
            }
        } else {
            self.revision += 1;
        }
        if self.history.len() == 32 {
            self.history.pop_front();
        }
        self.history.push_back(s.clone());
        self.last = Some(obs.clone());
    }
    pub(crate) fn latest(&mut self, timeout: Duration) -> Result<Observation, RuntimeError> {
        if let Some(obs) = self.clock.latest_sample().map_err(RuntimeError::Observe)? {
            if self
                .last
                .as_ref()
                .is_some_and(|last| obs.sample.frame_id < last.sample.frame_id)
            {
                return Err(RuntimeError::Observe(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "latest observation watermark regressed",
                )));
            }
            self.record(&obs);
            Ok(obs)
        } else {
            self.wait_for(
                "initial observation",
                self.last.as_ref().map_or(0, |o| o.sample.frame_id),
                timeout,
                |_| Ok(true),
            )
        }
    }
    /// A single deadline covers all queued, blocked, duplicate and transitional samples.
    pub(crate) fn wait_for(
        &mut self,
        operation: &'static str,
        mut watermark: u64,
        timeout: Duration,
        mut accept: impl FnMut(&ClockSample) -> Result<bool, RuntimeError>,
    ) -> Result<Observation, RuntimeError> {
        let start = Instant::now();
        loop {
            self.check_abort()?;
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err(RuntimeError::Timeout {
                    operation,
                    watermark,
                });
            }
            let slice = remaining.min(Duration::from_millis(20));
            let obs = match self.clock.wait_sample_after(watermark, slice) {
                Ok(o) => o,
                Err(e) if e.kind() == io::ErrorKind::TimedOut => continue,
                Err(e) => return Err(RuntimeError::Observe(e)),
            };
            self.check_abort()?;
            if obs.sample.frame_id <= watermark {
                continue;
            }
            watermark = obs.sample.frame_id;
            self.record(&obs);
            if accept(&obs.sample)? {
                return if start.elapsed() <= timeout {
                    Ok(obs)
                } else {
                    Err(RuntimeError::Timeout {
                        operation,
                        watermark,
                    })
                };
            }
        }
    }
    pub(crate) fn dispatch(&mut self, action: Action) -> Result<(), RuntimeError> {
        self.check_abort()?;
        let timing = self.input.execute_action(action, self.timing, &self.abort);
        // Even an input error may follow a partially executed gesture.
        self.revision += 1;
        let timing = timing?;
        self.host.elapsed += timing.elapsed;
        self.host.max_wait_overrun = self.host.max_wait_overrun.max(timing.max_wait_overrun);
        self.peak_overrun = self.peak_overrun.max(timing.max_wait_overrun);
        Ok(())
    }
    pub fn confirm_paused_action(
        &mut self,
        watermark: u64,
        target: u64,
        timeout: Duration,
    ) -> Result<Observation, RuntimeError> {
        self.confirm_tactical_action(watermark, target, timeout, None)
    }

    pub(crate) fn confirm_tactical_action(
        &mut self,
        watermark: u64,
        target: u64,
        timeout: Duration,
        selected_key: Option<OperatorAction>,
    ) -> Result<Observation, RuntimeError> {
        let started = Instant::now();
        let end_of_input = self.latest(timeout)?.sample;
        let settle_ns = u64::from(self.timing.frame_ms) * 3_000_000;
        let earliest = end_of_input.capture_timestamp_ns.saturating_add(settle_ns);
        let remaining = || timeout.saturating_sub(started.elapsed());
        let result = self.wait_for("paused action", watermark, remaining(), |s| {
            if s.elapsed_frames != target || is_running(s.battle_state) {
                return Err(failure(
                    s,
                    format!(
                        "expected paused frame {target}, observed {}",
                        s.battle_state.as_str()
                    ),
                ));
            }
            let settled = !s.cursor_blocked
                && s.frame_id > end_of_input.frame_id
                && s.capture_timestamp_ns >= earliest;
            if s.battle_state == State::PointTwoXPaused && selected_key.is_some() {
                return Ok(settled);
            }
            if transition(s.battle_state) {
                return Ok(false);
            }
            if s.battle_state != State::OneXPaused {
                return Err(failure(s, s.battle_state.as_str()));
            }
            Ok(settled)
        })?;
        if let Some(key) = selected_key
            && result.sample.battle_state == State::PointTwoXPaused
        {
            // Some clients open the operator panel after the original hotkey.
            // Recheck the current frame before delivering the key to that panel.
            let current = self.latest(remaining())?;
            if current.sample.elapsed_frames != target {
                return Err(failure(
                    &current.sample,
                    "operator selection advanced the frame",
                ));
            }
            if !current.sample.cursor_blocked
                && current.sample.battle_state == State::PointTwoXPaused
            {
                self.dispatch(Action::Selected(key))?;
            }
            return self.confirm_paused_action(result.sample.frame_id, target, remaining());
        }
        Ok(result)
    }
    pub fn confirm_step_pulse(
        &mut self,
        watermark: u64,
        timeout: Duration,
    ) -> Result<Observation, RuntimeError> {
        self.confirm_step_until(watermark, timeout, None, None)
    }
    pub(crate) fn confirm_step_until(
        &mut self,
        watermark: u64,
        timeout: Duration,
        ceiling: Option<u64>,
        unchanged_until: Option<(u64, u64)>,
    ) -> Result<Observation, RuntimeError> {
        let mut ran = false;
        let mut previous = None;
        self.wait_for("step pulse", watermark, timeout, |s| {
            if let Some(target) = ceiling
                && !s.cursor_blocked
                && s.elapsed_frames > target
            {
                return Err(RuntimeError::FrameOvershoot {
                    target,
                    actual: s.elapsed_frames,
                });
            }
            if !s.cursor_blocked && s.battle_state == State::OneXPaused {
                let settled = ran || previous == Some(s.elapsed_frames);
                previous = Some(s.elapsed_frames);
                if unchanged_until.is_some_and(|(frame, timestamp)| {
                    s.elapsed_frames == frame && s.capture_timestamp_ns < timestamp
                }) {
                    return Ok(false);
                }
                return Ok(settled);
            }
            previous = None;
            ran |= !s.cursor_blocked && s.battle_state == State::OneXRunning;
            if !(transition(s.battle_state)
                || s.battle_state == State::OneXRunning
                || s.battle_state == State::OneXPaused)
            {
                return Err(failure(s, s.battle_state.as_str()));
            }
            Ok(false)
        })
    }
    pub fn confirm_resume_running(
        &mut self,
        watermark: u64,
        timeout: Duration,
    ) -> Result<Observation, RuntimeError> {
        self.confirm_running_at(watermark, timeout, State::OneXRunning)
    }
    pub(crate) fn confirm_running_at(
        &mut self,
        watermark: u64,
        timeout: Duration,
        expected: State,
    ) -> Result<Observation, RuntimeError> {
        self.wait_for("resume", watermark, timeout, |s| {
            if s.battle_state == expected {
                return Ok(!s.cursor_blocked);
            }
            if matches!(s.battle_state, State::OneXPaused | State::TwoXPaused)
                || transition(s.battle_state)
            {
                return Ok(false);
            }
            Err(failure(s, s.battle_state.as_str()))
        })
    }
    pub fn confirm_runtime_pause(
        &mut self,
        watermark: u64,
        sent: u64,
        budget: u64,
        timeout: Duration,
    ) -> Result<Observation, RuntimeError> {
        self.confirm_pause_at(watermark, sent, budget, timeout, State::OneXPaused)
    }
    pub(crate) fn confirm_speed_change(
        &mut self,
        before: &ClockSample,
        expected: State,
        timeout: Duration,
    ) -> Result<Observation, RuntimeError> {
        self.wait_for("toggle speed", before.frame_id, timeout, |s| {
            if !is_running(expected)
                && (s.elapsed_frames != before.elapsed_frames || is_running(s.battle_state))
            {
                return Err(failure(s, "paused speed toggle advanced"));
            }
            Ok(!s.cursor_blocked && s.battle_state == expected)
        })
    }
    pub(crate) fn confirm_pause_at(
        &mut self,
        watermark: u64,
        sent: u64,
        budget: u64,
        timeout: Duration,
        expected: State,
    ) -> Result<Observation, RuntimeError> {
        self.wait_for("runtime pause", watermark, timeout, |s| {
            if s.elapsed_frames.saturating_sub(sent) > budget {
                return Err(failure(
                    s,
                    format!("pause at {sent} exceeded {budget}-frame budget"),
                ));
            }
            if s.battle_state == expected {
                return Ok(!s.cursor_blocked);
            }
            if is_running(s.battle_state) || transition(s.battle_state) {
                return Ok(false);
            }
            Err(failure(s, s.battle_state.as_str()))
        })
    }
}
