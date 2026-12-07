use crate::{
    AbortSignal, ExecutionTiming, RuntimeError, StepperConfig,
    backend::{ClockBackend, InputBackend},
    barrier::{Controller, ensure_paused_barrier, require},
    roster::{DeployTarget, DeploymentSource, FieldRoster, UnitTarget},
};
use arknights_frame_ops::{
    Action, ClientSize, DeployParams, FrameAdvance, OperatorAction, Point, Step, Timing,
};
use arknights_observe::{
    analysis::scanner::BattleState,
    clock::{ClockSample, Observation},
    data::StageData,
    overlay::{OverlayMode, UnitOverlay, render_screen, render_screen_with_units, screen_png},
    projection::{Projection, ViewMode},
    vision::{Binding, PortraitTemplate, Slot},
};
use arknights_plan::{
    ActionSpec, ActionType, Direction, DistillOptions, GridPos, OperatorSpec, PlanDocument,
    SessionTrace, TileKind, TraceEntry, TraceStatus, Trigger, distill_trace_to_plan,
};
use std::{collections::BTreeMap, io};

#[derive(Debug, serde::Serialize)]
pub struct StateSnapshot {
    pub state_rev: u64,
    pub sample: ClockSample,
    pub deployed: BTreeMap<String, GridPos>,
    pub slots: Vec<Slot>,
}
#[derive(Debug, serde::Serialize)]
pub struct ActionReceipt {
    pub state_rev: u64,
    /// For previews this is the observed starting frame.
    pub confirmed_frame: u64,
    pub host_timing: ExecutionTiming,
    pub dry_run: bool,
    pub planned_steps: Option<Vec<Step>>,
    pub target_pixel: Option<(i32, i32)>,
}
#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub stepper: StepperConfig,
    pub timing: Timing,
    pub ui_scaler: f64,
    pub slot_count: usize,
}
impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            stepper: Default::default(),
            timing: Default::default(),
            ui_scaler: arknights_observe::analysis::roi::DEFAULT_UI_SCALER,
            slot_count: 12,
        }
    }
}
pub struct AgentSession<C, I> {
    pub(crate) control: Controller<C, I>,
    pub(crate) stage: Option<StageData>,
    pub(crate) config: SessionConfig,
    pub(crate) roster: FieldRoster,
    pub(crate) trace: SessionTrace,
    slots: Vec<Slot>,
    slot_frame: Option<u64>,
}

impl<C: ClockBackend, I: InputBackend> AgentSession<C, I> {
    pub fn new(
        clock: C,
        input: I,
        stage_name: impl Into<String>,
        stage: StageData,
        config: SessionConfig,
    ) -> Self {
        Self::new_with_plan(clock, input, stage_name, stage, config, Default::default())
    }
    /// Start a trace with the metadata of the configured capture clock.
    pub fn new_with_plan(
        clock: C,
        input: I,
        stage_name: impl Into<String>,
        stage: StageData,
        config: SessionConfig,
        plan: arknights_plan::PlanMeta,
    ) -> Self {
        Self::with_optional_stage(clock, input, Some((stage_name.into(), stage)), config, plan)
    }
    pub fn new_unscoped(clock: C, input: I, config: SessionConfig) -> Self {
        Self::with_optional_stage(clock, input, None, config, Default::default())
    }
    pub fn with_optional_stage(
        clock: C,
        input: I,
        stage: Option<(String, StageData)>,
        config: SessionConfig,
        plan: arknights_plan::PlanMeta,
    ) -> Self {
        let (stage_name, stage) = match stage {
            Some((name, stage)) => (name, Some(stage)),
            None => (String::new(), None),
        };
        Self {
            control: Controller::new(clock, input, config.timing, AbortSignal::new()),
            stage,
            roster: FieldRoster::default(),
            trace: SessionTrace {
                stage_name,
                plan,
                opers: Vec::new(),
                entries: Vec::new(),
            },
            config,
            slots: Vec::new(),
            slot_frame: None,
        }
    }
    pub fn abort_signal(&self) -> AbortSignal {
        self.control.abort.clone()
    }
    pub fn state_rev(&self) -> u64 {
        self.control.revision
    }
    /// Map of a scoped session. Use `stage_opt` when the attachment may be unscoped.
    pub fn stage(&self) -> &StageData {
        self.stage_opt().expect("scoped session has a stage")
    }
    pub fn stage_opt(&self) -> Option<&StageData> {
        self.stage.as_ref()
    }
    pub(crate) fn require_stage(&self) -> Result<&StageData, RuntimeError> {
        self.stage_opt().ok_or_else(|| {
            RuntimeError::UnresolvedTarget("no stage loaded; call session_set_stage first".into())
        })
    }
    pub fn set_stage(&mut self, stage_name: impl Into<String>, stage: StageData) {
        let stage_name = stage_name.into();
        if !self.trace.stage_name.is_empty() && self.trace.stage_name != stage_name {
            self.roster.clear_field();
        }
        self.stage = Some(stage);
        self.trace.stage_name = stage_name;
        self.control.revision += 1;
    }
    pub fn trace(&self) -> &SessionTrace {
        &self.trace
    }
    pub fn roster(&self) -> &FieldRoster {
        &self.roster
    }
    pub fn export_plan(&self, options: DistillOptions) -> PlanDocument {
        distill_trace_to_plan(&self.trace, options)
    }
    fn update_slots(&mut self, o: &Observation) -> Result<(), RuntimeError> {
        if self.slot_frame == Some(o.sample.frame_id) {
            return Ok(());
        }
        let slots = self.roster.slots(
            &o.frame,
            self.config.ui_scaler,
            o.visible_slot_count(self.config.slot_count),
        )?;
        // NCC scores fluctuate between identical bindings. Only a semantic change invalidates a revision.
        if self.slot_frame.is_some()
            && (self.slots.len() != slots.len()
                || self.slots.iter().zip(&slots).any(|(a, b)| {
                    let same_binding = match (&a.binding, &b.binding) {
                        (Binding::Bound { name: a, .. }, Binding::Bound { name: b, .. }) => a == b,
                        (a, b) => a == b,
                    };
                    a.rect != b.rect || a.state != b.state || !same_binding
                }))
        {
            self.control.revision += 1;
        }
        self.slot_frame = Some(o.sample.frame_id);
        self.slots = slots;
        Ok(())
    }
    pub(crate) fn begin_new_battle(&mut self, o: &Observation) -> Result<(), RuntimeError> {
        let roster = FieldRoster::default();
        let slots = roster.slots(
            &o.frame,
            self.config.ui_scaler,
            o.visible_slot_count(self.config.slot_count),
        )?;
        self.roster = roster;
        self.slots = slots;
        self.slot_frame = Some(o.sample.frame_id);
        self.trace.entries = Vec::new();
        Ok(())
    }
    fn observe(&mut self) -> Result<Observation, RuntimeError> {
        let o = self.control.latest(self.config.stepper.confirm_timeout)?;
        self.update_slots(&o)?;
        Ok(o)
    }
    fn snapshot(&self, o: Observation) -> StateSnapshot {
        StateSnapshot {
            state_rev: self.control.revision,
            sample: o.sample,
            deployed: self.roster.deployed().clone(),
            slots: self.slots.clone(),
        }
    }
    pub fn observe_state(&mut self) -> Result<StateSnapshot, RuntimeError> {
        let o = self.observe()?;
        Ok(self.snapshot(o))
    }
    pub fn observe_screen(
        &mut self,
        mode: ViewMode,
        overlay: bool,
        max_width: Option<u32>,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        self.observe_screen_layers(mode, overlay, overlay, max_width)
    }
    pub fn observe_screen_layers(
        &mut self,
        mode: ViewMode,
        grid: bool,
        details: bool,
        max_width: Option<u32>,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        let o = self.observe()?;
        if grid && self.stage.is_none() {
            let overlay = if details {
                OverlayMode::Full
            } else {
                OverlayMode::UiGrid
            };
            let png = render_screen(&o, None, mode, &self.slots, max_width, overlay)
                .map_err(RuntimeError::Io)?;
            return Ok((self.snapshot(o), png));
        }
        let png = screen_png(
            &o,
            self.stage.as_ref().filter(|_| grid),
            mode,
            if details { &self.slots } else { &[] },
            max_width,
            grid || details,
        )
        .map_err(RuntimeError::Io)?;
        Ok((self.snapshot(o), png))
    }
    pub fn observe_screen_mode(
        &mut self,
        view: ViewMode,
        overlay: OverlayMode,
        max_width: Option<u32>,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        self.observe_screen_with_units(view, overlay, &[], max_width)
    }
    pub fn observe_screen_with_units(
        &mut self,
        view: ViewMode,
        overlay: OverlayMode,
        units: &[UnitOverlay],
        max_width: Option<u32>,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        let o = self.observe()?;
        let png = render_screen_with_units(
            &o,
            self.stage_opt(),
            view,
            &self.slots,
            units,
            max_width,
            overlay,
        )
        .map_err(RuntimeError::Io)?;
        Ok((self.snapshot(o), png))
    }
    pub(crate) fn checked(&mut self, expected_rev: u64) -> Result<Observation, RuntimeError> {
        self.control.check_abort()?;
        let o = self.observe()?;
        if expected_rev != self.control.revision {
            return Err(RuntimeError::StaleState {
                expected_rev,
                current_rev: self.control.revision,
                current_frame: o.sample.elapsed_frames,
            });
        }
        Ok(o)
    }
    pub(crate) fn finish(
        &mut self,
        o: &Observation,
        dry_run: bool,
        steps: Vec<Step>,
        pixel: Option<Point>,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.update_slots(o)?;
        if !dry_run {
            self.control.revision += 1;
        }
        Ok(ActionReceipt {
            state_rev: self.control.revision,
            confirmed_frame: o.sample.elapsed_frames,
            host_timing: if dry_run {
                ExecutionTiming::default()
            } else {
                self.control.host
            },
            dry_run,
            planned_steps: dry_run.then_some(steps),
            target_pixel: pixel.map(|p| (p.x, p.y)),
        })
    }
    pub fn bind_slot(
        &mut self,
        slot_index: usize,
        operator_name: String,
        expected_rev: u64,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.bind_slot_with_preview(slot_index, operator_name, expected_rev, false)
    }
    pub fn bind_slot_with_preview(
        &mut self,
        slot_index: usize,
        operator_name: String,
        expected_rev: u64,
        dry_run: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.bind_slots_with_preview(&[(slot_index, operator_name)], expected_rev, dry_run)
    }
    pub fn bind_slots_with_preview(
        &mut self,
        bindings: &[(usize, String)],
        expected_rev: u64,
        dry_run: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let o = self.checked(expected_rev)?;
        if bindings.is_empty() {
            return Err(RuntimeError::UnresolvedTarget(
                "bindings must not be empty".into(),
            ));
        }
        let mut seen_slots = std::collections::BTreeSet::new();
        let mut seen_names = std::collections::BTreeSet::new();
        for (slot_index, operator_name) in bindings {
            let trimmed = operator_name.trim();
            if *slot_index >= self.slots.len() || trimmed.is_empty() {
                return Err(RuntimeError::UnresolvedTarget(format!(
                    "slot {slot_index}: {operator_name}"
                )));
            }
            if !seen_slots.insert(*slot_index) {
                return Err(RuntimeError::UnresolvedTarget(format!(
                    "duplicate slot_index {slot_index}"
                )));
            }
            if !seen_names.insert(trimmed.to_owned()) {
                return Err(RuntimeError::UnresolvedTarget(format!(
                    "duplicate operator_name {trimmed}"
                )));
            }
        }
        let mut next_roster = self.roster.clone();
        for (slot_index, operator_name) in bindings {
            next_roster.bind_slot(*slot_index, operator_name.trim().to_owned());
        }
        let next_slots = next_roster.slots(
            &o.frame,
            self.config.ui_scaler,
            o.visible_slot_count(self.config.slot_count),
        )?;
        if dry_run {
            return self.finish(&o, true, vec![], None);
        }
        self.roster = next_roster;
        self.slots = next_slots;
        self.slot_frame = Some(o.sample.frame_id);
        self.control.host = Default::default();
        self.finish(&o, false, vec![], None)
    }
    pub fn register_template(
        &mut self,
        template: PortraitTemplate,
        expected_rev: u64,
    ) -> Result<ActionReceipt, RuntimeError> {
        let o = self.checked(expected_rev)?;
        if template.name.trim().is_empty() {
            return Err(RuntimeError::UnresolvedTarget(
                "empty portrait template name".into(),
            ));
        }
        self.roster.register_template(template);
        self.slot_frame = None;
        self.control.host = Default::default();
        self.finish(&o, false, vec![], None)
    }
    pub(crate) fn steps(
        &self,
        action: Action,
        o: &Observation,
        dry: bool,
    ) -> Result<Vec<Step>, RuntimeError> {
        let extent = |pixels: u32| {
            i32::try_from(pixels)
                .map_err(|e| RuntimeError::Observe(io::Error::new(io::ErrorKind::InvalidData, e)))
        };
        let size = ClientSize {
            width: extent(o.frame.width)?,
            height: extent(o.frame.height)?,
        };
        if !dry && self.control.input.client_size()? != size {
            return Err(RuntimeError::Input(io::Error::other(
                "capture and input client sizes differ",
            )));
        }
        action
            .plan(size, self.config.timing)
            .map_err(|e| RuntimeError::Input(io::Error::new(io::ErrorKind::InvalidInput, e)))
    }
    pub fn pause(
        &mut self,
        expected_rev: u64,
        dry_run: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.set_paused(true, expected_rev, dry_run)
    }
    pub fn resume(
        &mut self,
        expected_rev: u64,
        dry_run: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.set_paused(false, expected_rev, dry_run)
    }
    fn set_paused(
        &mut self,
        pause: bool,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let mut o = self.checked(rev)?;
        let state = o.sample.battle_state;
        use BattleState::*;
        let expected = match (state, pause) {
            (OneXPaused | OneXRunning, true) => OneXPaused,
            (OneXPaused | OneXRunning, false) => OneXRunning,
            (TwoXPaused | TwoXRunning, true) => TwoXPaused,
            (TwoXPaused | TwoXRunning, false) => TwoXRunning,
            _ => {
                return Err(crate::barrier::failure(
                    &o.sample,
                    "expected 1x or 2x battle",
                ));
            }
        };
        require(&o.sample, "unobstructed pause control", true)?;
        self.control.host = Default::default();
        let mut steps = vec![];
        if state != expected {
            steps = self.steps(Action::ReleasePause, &o, dry)?;
            if !dry {
                o = self.checked(rev)?;
                self.control.dispatch(Action::ReleasePause)?;
                let config = &self.config.stepper;
                o = if pause {
                    self.control.confirm_pause_at(
                        o.sample.frame_id,
                        o.sample.elapsed_frames,
                        config.pause_frame_budget,
                        config.confirm_timeout,
                        expected,
                    )?
                } else {
                    self.control.confirm_running_at(
                        o.sample.frame_id,
                        config.confirm_timeout,
                        expected,
                    )?
                };
            }
        }
        self.finish(&o, dry, steps, None)
    }
    pub fn toggle_speed(&mut self, rev: u64, dry: bool) -> Result<ActionReceipt, RuntimeError> {
        use BattleState::*;
        let mut o = self.checked(rev)?;
        let expected = match o.sample.battle_state {
            OneXPaused => TwoXPaused,
            TwoXPaused => OneXPaused,
            OneXRunning => TwoXRunning,
            TwoXRunning => OneXRunning,
            _ => {
                return Err(crate::barrier::failure(
                    &o.sample,
                    "cannot toggle speed in this state",
                ));
            }
        };
        require(&o.sample, "unobstructed speed control", true)?;
        let steps = self.steps(Action::ToggleSpeed, &o, dry)?;
        self.control.host = Default::default();
        if !dry {
            o = self.checked(rev)?;
            self.control.dispatch(Action::ToggleSpeed)?;
            o = self.control.confirm_speed_change(
                &o.sample,
                expected,
                self.config.stepper.confirm_timeout,
            )?;
        }
        self.finish(&o, dry, steps, None)
    }
    pub fn advance_delta(
        &mut self,
        delta: u64,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let o = self.checked(rev)?;
        let target = o
            .sample
            .elapsed_frames
            .checked_add(delta)
            .ok_or_else(|| crate::barrier::failure(&o.sample, "frame addition overflow"))?;
        self.advance_to_frame(target, rev, dry)
    }
    pub fn advance_to_frame(
        &mut self,
        target: u64,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.advance(target, rev, dry, false)
    }
    pub(crate) fn advance(
        &mut self,
        target: u64,
        rev: u64,
        dry: bool,
        tolerate_overshoot: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let mut o = self.checked(rev)?;
        let current = o.sample.elapsed_frames;
        if current > target {
            return Err(RuntimeError::FrameOvershoot {
                target,
                actual: current,
            });
        }
        ensure_paused_barrier(&o.sample, None)?;
        self.control.host = Default::default();
        let mut steps = vec![];
        if dry && target > current {
            // Only the next input is knowable until its confirmation arrives.
            let action = if target - current <= self.config.stepper.step_threshold {
                Action::Advance(FrameAdvance::Ms33)
            } else {
                Action::ReleasePause
            };
            steps = self.steps(action, &o, true)?;
        } else if !dry {
            o = self
                .control
                .advance_from(o, target, &self.config.stepper, tolerate_overshoot)?;
        }
        self.finish(&o, dry, steps, None)
    }
    fn project(
        &self,
        o: &Observation,
        tile: GridPos,
        mode: ViewMode,
    ) -> Result<Point, RuntimeError> {
        let pixel = Projection::new(self.require_stage()?, o.frame.width, o.frame.height, mode)
            .and_then(|p| p.tile_center(tile))
            .ok_or(RuntimeError::ProjectionFailed(tile))?;
        let (x, y) = (pixel.x.round(), pixel.y.round());
        if !(0.0..f64::from(o.frame.width)).contains(&x)
            || !(0.0..f64::from(o.frame.height)).contains(&y)
        {
            return Err(RuntimeError::ProjectionFailed(tile));
        }
        Ok(Point {
            x: x as i32,
            y: y as i32,
        })
    }
    pub(crate) fn tactical(
        &mut self,
        mut spec: ActionSpec,
        target: Option<DeployTarget>,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let result = (|| {
            let o = self.checked(rev)?;
            self.require_stage()?;
            ensure_paused_barrier(&o.sample, None)?;
            spec.trigger = Trigger::Frame {
                frame: o.sample.elapsed_frames,
            };
            let tile = match spec.location {
                Some(p) => p,
                None => self
                    .roster
                    .tile(&UnitTarget::Name(spec.name.clone().unwrap_or_default()))?,
            };
            let mode = if target.is_some() {
                ViewMode::DeploySide
            } else {
                ViewMode::Normal
            };
            let point = self.project(&o, tile, mode)?;
            let action = if let Some(target) = &target {
                if matches!(
                    self.require_stage()?.map.tile_at(tile),
                    Some(TileKind::Forbidden | TileKind::DoorRed | TileKind::DoorBlue)
                ) {
                    return Err(RuntimeError::UnresolvedTarget(format!(
                        "cannot deploy on tile {tile:?}"
                    )));
                }
                let slot = self.roster.resolve_slot(target, &self.slots, &o.frame)?;
                let name = match (&slot.binding, &spec.name) {
                    (Binding::Bound { name, .. }, Some(expected)) if name != expected => {
                        return Err(RuntimeError::UnresolvedTarget(format!(
                            "slot {} contains {name}, expected {expected}",
                            slot.index
                        )));
                    }
                    (Binding::Bound { name, .. }, _) => name.clone(),
                    (_, Some(name)) => name.clone(),
                    _ => format!("slot[{}]", slot.index),
                };
                self.roster.check_deploy(&name, tile)?;
                spec.name = Some(name);
                if matches!(target, DeployTarget::Slot(_)) {
                    spec.extra.insert("slot_index".into(), slot.index.into());
                }
                let rect = slot.rect;
                let card = Point {
                    x: (rect.x + rect.width / 2) as i32,
                    y: (rect.y + rect.height / 2) as i32,
                };
                Action::Deploy(DeployParams {
                    card,
                    target: point,
                    direction: match spec.direction.ok_or_else(|| {
                        RuntimeError::UnresolvedTarget("missing deployment facing".into())
                    })? {
                        Direction::Up => arknights_frame_ops::Direction::Up,
                        Direction::Down => arknights_frame_ops::Direction::Down,
                        Direction::Left => arknights_frame_ops::Direction::Left,
                        Direction::Right => arknights_frame_ops::Direction::Right,
                        Direction::None => arknights_frame_ops::Direction::None,
                    },
                })
            } else {
                if spec.action_type == ActionType::Retreat
                    && (self.roster.occupant(tile).is_none()
                        || spec
                            .name
                            .as_deref()
                            .is_some_and(|n| self.roster.occupant(tile) != Some(n)))
                {
                    return Err(RuntimeError::UnresolvedTarget(format!(
                        "retreat occupant at {tile:?}"
                    )));
                }
                Action::Paused(
                    point,
                    if spec.action_type == ActionType::Skill {
                        OperatorAction::Skill
                    } else {
                        OperatorAction::Retreat
                    },
                )
            };
            let steps = self.steps(action, &o, dry)?;
            self.control.host = Default::default();
            if dry {
                return self.finish(&o, true, steps, Some(point));
            }
            let before = self.checked(rev)?;
            ensure_paused_barrier(&before.sample, Some(o.sample.elapsed_frames))?;
            if before.sample.frame_id != o.sample.frame_id
                && let Some(target) = &target
            {
                self.roster
                    .resolve_slot(target, &self.slots, &before.frame)?;
            }
            self.control.dispatch(action)?;
            let confirmed = self.control.confirm_tactical_action(
                before.sample.frame_id,
                before.sample.elapsed_frames,
                self.config.stepper.confirm_timeout,
                match action {
                    Action::Paused(_, key) => Some(key),
                    _ => None,
                },
            )?;
            self.update_slots(&confirmed)?;
            match spec.action_type {
                ActionType::Deploy => {
                    let name = spec
                        .name
                        .as_deref()
                        .expect("prepared deployment has a resolved identity");
                    self.roster.deploy_with_meta(
                        name.into(),
                        tile,
                        spec.direction.unwrap_or(Direction::None),
                        confirmed.sample.elapsed_frames,
                        DeploymentSource::Live,
                    )?;
                    if !self.trace.opers.iter().any(|op| op.name == name)
                        && !self.trace.plan.deferred_targets.iter().any(|n| n == name)
                    {
                        self.trace.opers.push(OperatorSpec {
                            name: name.into(),
                            skill: None,
                            skill_usage: None,
                            extra: Default::default(),
                        });
                    }
                }
                ActionType::Retreat => self.roster.retreat(tile),
                _ => {}
            }
            self.finish(&confirmed, false, steps, Some(point))
        })();
        if !dry {
            let (status, confirmed_frame) = match &result {
                Ok(r) => (TraceStatus::Confirmed, Some(r.confirmed_frame)),
                Err(RuntimeError::Aborted) => (TraceStatus::Cancelled, None),
                Err(_) => (TraceStatus::Failed, None),
            };
            self.trace.entries.push(TraceEntry {
                action: spec,
                confirmed_frame,
                status,
            });
        }
        result
    }
    pub fn deploy(
        &mut self,
        target: DeployTarget,
        tile: GridPos,
        direction: Direction,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let mut spec = semantic(ActionType::Deploy);
        spec.location = Some(tile);
        spec.direction = Some(direction);
        match &target {
            DeployTarget::Name(n) => spec.name = Some(n.clone()),
            DeployTarget::Slot(i) => {
                spec.extra.insert("slot_index".into(), (*i).into());
            }
        }
        self.tactical(spec, Some(target), rev, dry)
    }
    fn unit(
        &mut self,
        target: UnitTarget,
        kind: ActionType,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let mut spec = semantic(kind);
        match target {
            UnitTarget::Name(n) => spec.name = Some(n),
            UnitTarget::Tile(p) => spec.location = Some(p),
        }
        self.tactical(spec, None, rev, dry)
    }
    pub fn skill(
        &mut self,
        target: UnitTarget,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.unit(target, ActionType::Skill, rev, dry)
    }
    pub fn retreat(
        &mut self,
        target: UnitTarget,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.unit(target, ActionType::Retreat, rev, dry)
    }
}
fn semantic(action_type: ActionType) -> ActionSpec {
    ActionSpec {
        id: None,
        action_type,
        trigger: Trigger::Frame { frame: 0 },
        name: None,
        location: None,
        direction: None,
        expect: None,
        doc: None,
        extra: Default::default(),
    }
}
