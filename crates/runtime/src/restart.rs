use crate::{
    ActionReceipt, AgentSession, ClockBackend, InputBackend, RuntimeError, barrier::require,
};
use arknights_frame_ops::{Action, Point};
use arknights_observe::{
    analysis::{roi::ui_edge_scale, scanner::BattleState::*},
    clock::Observation,
    vision::{FrameView, Patch, Rect, UiAnchor, detect_anchor},
};
use std::{
    io,
    time::{Duration, Instant},
};
mod practice;

/// Button centers at full UI scale, as fractions of the physical client.
/// Each offset scales from its nearest edge. An optional calibrated patch
/// identifies the confirmation dialog before the irreversible second click.
#[derive(Clone)]
pub struct RestartConfig {
    /// Follow the measured CN 1-7 rehearsal screens, including settlement and stage selection.
    pub cn_1_7_practice: bool,
    pub pause_menu: [f64; 2],
    pub confirm_abandon: [f64; 2],
    pub start_operation: [f64; 2],
    pub menu_anchor: Option<(Rect, Patch)>,
    pub start_anchor: Option<(Rect, Patch)>,
    pub wait_start_pause: bool,
    pub timeout: Duration,
}
impl Default for RestartConfig {
    fn default() -> Self {
        Self {
            cn_1_7_practice: false,
            pause_menu: [0.05, 0.07],
            confirm_abandon: [0.72, 0.745],
            start_operation: [0.80, 0.645],
            menu_anchor: None,
            start_anchor: None,
            wait_start_pause: true,
            timeout: Duration::from_secs(30),
        }
    }
}

impl<C: ClockBackend, I: InputBackend> AgentSession<C, I> {
    pub fn stage_restart(
        &mut self,
        config: &RestartConfig,
        expected_rev: u64,
        dry_run: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let before = self.checked(expected_rev)?;
        require(
            &before.sample,
            "normal battle controls",
            matches!(
                before.sample.battle_state,
                OneXPaused | TwoXPaused | OneXRunning | TwoXRunning
            ),
        )?;
        if config.cn_1_7_practice {
            return self.restart_cn_practice(config, before, expected_rev, dry_run);
        }
        let size = (before.frame.width, before.frame.height);
        let axis = |fraction: f64, extent: u32| {
            if !(0.0..=1.0).contains(&fraction) || extent == 0 {
                return Err(RuntimeError::Input(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid restart coordinate",
                )));
            }
            let scale = ui_edge_scale(self.config.ui_scaler);
            let offset = if fraction <= 0.5 {
                fraction * scale
            } else {
                1. - (1. - fraction) * scale
            };
            Ok((offset * f64::from(extent - 1)).round() as i32)
        };
        let click = |[x, y]: [f64; 2]| -> Result<Action, RuntimeError> {
            Ok(Action::UiClick(Point {
                x: axis(x, size.0)?,
                y: axis(y, size.1)?,
            }))
        };
        let menu = click(config.pause_menu)?;
        let abandon = click(config.confirm_abandon)?;
        let start = click(config.start_operation)?;
        let mut steps = Vec::new();
        for action in [menu, abandon, start] {
            steps.extend(self.steps(action, &before, true)?);
        }
        if dry_run {
            return self.finish(&before, true, steps, None);
        }
        let began = Instant::now();
        let remaining = || config.timeout.saturating_sub(began.elapsed());
        // checked() also invalidates the revision if the client resized during planning.
        let before = self.checked(expected_rev)?;
        self.control.host = Default::default();
        self.restart_click(menu, &before, remaining())?;
        let menu_frame = self.wait_restart_screen("restart menu", &before, &remaining, |o| {
            if let Some((rect, patch)) = &config.menu_anchor {
                let view = FrameView::new(&o.frame).map_err(RuntimeError::Observe)?;
                Ok(detect_anchor(&view, *rect, UiAnchor::PauseMenu, patch).is_some())
            } else {
                Ok(matches!(
                    o.sample.battle_state,
                    BeforeOrAfterBattle | NotInBattle
                ))
            }
        })?;
        self.restart_click(abandon, &menu_frame, remaining())?;
        let departed = self.wait_restart_screen("leave battle", &menu_frame, &remaining, |o| {
            if !matches!(
                o.sample.battle_state,
                BeforeOrAfterBattle | NotInBattle | BattleBegin
            ) {
                return Ok(false);
            }
            if let Some((rect, patch)) = &config.start_anchor {
                let view = FrameView::new(&o.frame).map_err(RuntimeError::Observe)?;
                return Ok(detect_anchor(&view, *rect, UiAnchor::Settlement, patch).is_some());
            }
            // The pause menu and the settlement can share the same clock state.
            // Another capture of the unchanged dialog cannot acknowledge abandonment.
            Ok(o.sample.battle_state != menu_frame.sample.battle_state
                || o.frame.pixels != menu_frame.frame.pixels)
        })?;
        self.control.check_abort()?;
        if config.wait_start_pause {
            self.control
                .clock
                .reset_timer()
                .map_err(RuntimeError::Observe)?;
        }
        self.restart_click(start, &departed, remaining())?;
        let confirmed = if config.wait_start_pause {
            self.control.wait_for(
                "new battle pause",
                departed.sample.frame_id,
                remaining(),
                |s| Ok(!s.cursor_blocked && s.battle_state == OneXPaused),
            )?
        } else {
            departed
        };
        self.control.check_abort()?;
        self.begin_new_battle(&confirmed)?;
        self.finish(&confirmed, false, steps, None)
    }

    pub(crate) fn pause_new_battle(
        &mut self,
        mut current: Observation,
        remaining: &impl Fn() -> Duration,
    ) -> Result<Observation, RuntimeError> {
        if matches!(current.sample.battle_state, OneXRunning | TwoXRunning) {
            let paused = if current.sample.battle_state == TwoXRunning {
                TwoXPaused
            } else {
                OneXPaused
            };
            self.control.dispatch(Action::ReleasePause)?;
            current = self.control.confirm_pause_at(
                current.sample.frame_id,
                current.sample.elapsed_frames,
                self.config.stepper.pause_frame_budget,
                remaining(),
                paused,
            )?;
        }
        if current.sample.battle_state == TwoXPaused {
            self.control.dispatch(Action::ToggleSpeed)?;
            current =
                self.control
                    .confirm_speed_change(&current.sample, OneXPaused, remaining())?;
        }
        Ok(current)
    }

    fn restart_click(
        &mut self,
        action: Action,
        o: &Observation,
        remaining: Duration,
    ) -> Result<(), RuntimeError> {
        if remaining.is_zero() {
            return Err(RuntimeError::Timeout {
                operation: "stage restart",
                watermark: o.sample.frame_id,
            });
        }
        self.steps(action, o, false)?;
        self.control.dispatch(action)
    }

    pub(crate) fn wait_restart_screen(
        &mut self,
        operation: &'static str,
        before: &Observation,
        remaining: &impl Fn() -> Duration,
        mut accept: impl FnMut(&Observation) -> Result<bool, RuntimeError>,
    ) -> Result<Observation, RuntimeError> {
        let mut watermark = before.sample.frame_id;
        loop {
            self.control
                .wait_for(operation, watermark, remaining(), |_| Ok(true))?;
            // Input will be sent against the current window, so test the newest
            // image even if wait_for just returned an older retained capture.
            let o = self.control.latest(remaining())?;
            if (o.frame.width, o.frame.height) != (before.frame.width, before.frame.height) {
                return Err(crate::barrier::failure(
                    &o.sample,
                    "client resized during restart",
                ));
            }
            watermark = o.sample.frame_id;
            if !o.sample.cursor_blocked && accept(&o)? {
                return Ok(o);
            }
        }
    }
}
