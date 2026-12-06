use crate::{
    ClockBackend, InputBackend, RuntimeError,
    barrier::{Controller, ensure_paused_barrier, failure, require},
};
use arknights_frame_ops::{Action, FrameAdvance};
use arknights_observe::{analysis::scanner::BattleState, clock::Observation};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct StepperConfig {
    pub step_threshold: u64,
    pub lead_margin: u64,
    pub pause_frame_budget: u64,
    pub confirm_timeout: Duration,
    pub max_step_attempts: u32,
}
impl Default for StepperConfig {
    fn default() -> Self {
        Self {
            step_threshold: 6,
            lead_margin: 4,
            pause_frame_budget: 8,
            confirm_timeout: Duration::from_secs(3),
            max_step_attempts: 32,
        }
    }
}
impl<C: ClockBackend, I: InputBackend> Controller<C, I> {
    pub fn advance_to_frame(
        &mut self,
        target_frame: u64,
        config: &StepperConfig,
    ) -> Result<Observation, RuntimeError> {
        self.check_abort()?;
        let o = self.latest(config.confirm_timeout)?;
        self.advance_from(o, target_frame, config, false)
    }
    pub(crate) fn advance_from(
        &mut self,
        initial: Observation,
        target_frame: u64,
        config: &StepperConfig,
        tolerate_overshoot: bool,
    ) -> Result<Observation, RuntimeError> {
        self.check_abort()?;
        let timeout = config.confirm_timeout;
        let mut current = initial.sample;
        if current.elapsed_frames > target_frame {
            return Err(RuntimeError::FrameOvershoot {
                target: target_frame,
                actual: current.elapsed_frames,
            });
        }
        ensure_paused_barrier(&current, None)?;
        if target_frame - current.elapsed_frames > config.step_threshold {
            self.dispatch(Action::ReleasePause)?;
            current = self
                .confirm_resume_running(current.frame_id, timeout)?
                .sample;
            loop {
                require(
                    &current,
                    "1x_running",
                    current.battle_state == BattleState::OneXRunning,
                )?;
                if current.elapsed_frames.saturating_add(config.lead_margin) >= target_frame {
                    break;
                }
                let previous = current.elapsed_frames;
                current = self
                    .wait_for("run to pause point", current.frame_id, timeout, |s| {
                        if s.battle_state != BattleState::OneXRunning {
                            return Err(failure(s, "lost 1x_running before pause point"));
                        }
                        Ok(!s.cursor_blocked && s.elapsed_frames > previous)
                    })?
                    .sample;
            }
            current = self.latest(timeout)?.sample;
            require(
                &current,
                "1x_running",
                current.battle_state == BattleState::OneXRunning,
            )?;
            self.dispatch(Action::ReleasePause)?;
            current = self
                .confirm_runtime_pause(
                    current.frame_id,
                    current.elapsed_frames,
                    config.pause_frame_budget,
                    timeout,
                )?
                .sample;
        }
        let mut attempts = 0;
        loop {
            self.check_abort()?;
            if current.elapsed_frames > target_frame {
                return Err(RuntimeError::FrameOvershoot {
                    target: target_frame,
                    actual: current.elapsed_frames,
                });
            }
            let obs = self.latest(timeout)?;
            if obs.sample.elapsed_frames > target_frame {
                return Err(RuntimeError::FrameOvershoot {
                    target: target_frame,
                    actual: obs.sample.elapsed_frames,
                });
            }
            ensure_paused_barrier(&obs.sample, Some(current.elapsed_frames))?;
            if current.elapsed_frames == target_frame {
                return Ok(obs);
            }
            if attempts >= config.max_step_attempts {
                return Err(failure(&current, "step attempt limit reached"));
            }
            attempts += 1;
            self.dispatch(Action::Advance(FrameAdvance::Ms33))?;
            // WGC may publish the old pause for several renders after the pulse.
            // A second pulse in that interval can resume an already advancing game.
            let after_input = self.latest(timeout)?.sample;
            let unchanged_until = after_input
                .capture_timestamp_ns
                .saturating_add(u64::from(self.timing.frame_ms) * 4 * 1_000_000);
            current = self
                .confirm_step_until(
                    obs.sample.frame_id,
                    timeout,
                    (!tolerate_overshoot).then_some(target_frame),
                    Some((obs.sample.elapsed_frames, unchanged_until)),
                )?
                .sample;
        }
    }
}
