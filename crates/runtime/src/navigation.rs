use crate::{
    ActionReceipt, AgentSession, ClockBackend, InputBackend, RuntimeError, barrier::require,
};
use arknights_frame_ops::{Action, Point};
use arknights_observe::{analysis::scanner::BattleState::*, clock::Observation};
use std::{
    io,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClickCoords {
    Normalized(f64, f64),
    Pixels(i32, i32),
}

impl ClickCoords {
    fn resolve(self, o: &Observation) -> Result<Point, RuntimeError> {
        let invalid = || {
            RuntimeError::Input(io::Error::new(
                io::ErrorKind::InvalidInput,
                "point outside physical client",
            ))
        };
        let w = i32::try_from(o.frame.width).map_err(|_| invalid())?;
        let h = i32::try_from(o.frame.height).map_err(|_| invalid())?;
        let (x, y) = match self {
            Self::Normalized(x, y) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => (
                (x * f64::from(w - 1)).round() as i32,
                (y * f64::from(h - 1)).round() as i32,
            ),
            Self::Pixels(x, y) => (x, y),
            _ => return Err(invalid()),
        };
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return Err(invalid());
        }
        Ok(Point { x, y })
    }
}
#[derive(Clone, Copy, Debug)]
pub struct UiClickOptions {
    pub coords: ClickCoords,
    pub settle_ms: u64,
    pub allow_in_battle: bool,
}
impl UiClickOptions {
    pub fn new(coords: ClickCoords) -> Self {
        Self {
            coords,
            settle_ms: 200,
            allow_in_battle: false,
        }
    }
}
#[derive(Clone, Debug)]
pub struct EnterConfig {
    pub start_button: [f64; 2],
    pub pause_on_start: bool,
    pub timeout: Duration,
}
impl Default for EnterConfig {
    fn default() -> Self {
        Self {
            start_button: [0.822, 0.681],
            pause_on_start: true,
            timeout: Duration::from_secs(30),
        }
    }
}

impl<C: ClockBackend, I: InputBackend> AgentSession<C, I> {
    pub fn ui_click(
        &mut self,
        opts: UiClickOptions,
        expected_rev: u64,
        dry_run: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let before = self.checked(expected_rev)?;
        let state = before.sample.battle_state;
        require(
            &before.sample,
            "outside battle (use battle_* or set allow_in_battle: true)",
            opts.allow_in_battle || !(state.is_in_battle() || state == AdjustingOperatorFacing),
        )?;
        let point = opts.coords.resolve(&before)?;
        let action = Action::UiClick(point);
        let steps = self.steps(action, &before, true)?;
        if dry_run {
            return self.finish(&before, true, steps, Some(point));
        }
        let before = self.checked(expected_rev)?;
        self.steps(action, &before, false)?;
        self.control.host = Default::default();
        self.control.dispatch(action)?;
        let settle = Duration::from_millis(opts.settle_ms);
        let timeout = settle.saturating_add(self.config.stepper.confirm_timeout);
        let start = Instant::now();
        let remaining = || timeout.saturating_sub(start.elapsed());
        while start.elapsed() < settle {
            self.control.check_abort()?;
            std::thread::sleep(
                settle
                    .saturating_sub(start.elapsed())
                    .min(Duration::from_millis(20)),
            );
        }
        // Exclude any captures already buffered during the gesture or settling interval.
        let watermark = self.control.latest(remaining())?.sample.frame_id;
        let confirmed = self
            .control
            .wait_for("ui click settle", watermark, remaining(), |s| {
                Ok(!s.cursor_blocked)
            })?;
        self.finish(&confirmed, false, steps, Some(point))
    }

    pub fn stage_enter(
        &mut self,
        config: &EnterConfig,
        expected_rev: u64,
        dry_run: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let before = self.checked(expected_rev)?;
        require(
            &before.sample,
            "outside battle on the squad start screen",
            matches!(
                before.sample.battle_state,
                NotInBattle | BeforeOrAfterBattle
            ),
        )?;
        let [x, y] = config.start_button;
        let point = ClickCoords::Normalized(x, y).resolve(&before)?;
        let action = Action::UiClick(point);
        let steps = self.steps(action, &before, true)?;
        if dry_run {
            return self.finish(&before, true, steps, Some(point));
        }
        let before = self.checked(expected_rev)?;
        self.steps(action, &before, false)?;
        let began = Instant::now();
        let remaining = || config.timeout.saturating_sub(began.elapsed());
        if remaining().is_zero() {
            return Err(RuntimeError::Timeout {
                operation: "stage enter",
                watermark: before.sample.frame_id,
            });
        }
        self.control.check_abort()?;
        self.control
            .clock
            .reset_timer()
            .map_err(RuntimeError::Observe)?;
        self.control.host = Default::default();
        self.control.dispatch(action)?;
        let mut confirmed = self.wait_restart_screen("stage enter", &before, &remaining, |o| {
            Ok(matches!(
                o.sample.battle_state,
                OneXPaused | OneXRunning | TwoXPaused | TwoXRunning
            ))
        })?;
        if config.pause_on_start {
            confirmed = self.pause_new_battle(confirmed, &remaining)?;
        }
        self.control.check_abort()?;
        self.begin_new_battle(&confirmed)?;
        self.finish(&confirmed, false, steps, Some(point))
    }
}
