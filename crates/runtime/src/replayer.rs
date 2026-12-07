use crate::{
    AgentSession, ClockBackend, DeployTarget, DeploymentSource, FieldRoster, InputBackend,
    RuntimeError, UnitTarget, barrier::ensure_paused_barrier,
};
use arknights_observe::{clock::ClockSample, overlay::annotated_png, projection::ViewMode};
use arknights_plan::{
    ActionReplayResult, ActionSpec, ActionType, CompiledAction, CompiledPlan, Direction,
    FailureContext, Outcome, ReplayReport, ReplayStatus, TraceEntry, TraceStatus,
};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default, Clone, Debug)]
pub struct ReplayOptions {
    pub start_from_frame: Option<u64>,
    pub dry_run: bool,
    pub failure_screenshot_dir: Option<PathBuf>,
    pub allow_frame_drift: bool,
}
pub struct ReplayRunner<'a, C, I> {
    session: &'a mut AgentSession<C, I>,
}
fn millis(d: Duration) -> u64 {
    d.as_millis().try_into().unwrap_or(u64::MAX)
}
fn row(a: &CompiledAction, status: ReplayStatus) -> ActionReplayResult {
    ActionReplayResult {
        action_id: a.action.id.clone(),
        action_index: a.index,
        action_type: a.action.action_type,
        target_frame: a.frame,
        confirmed_frame: None,
        drift_frames: None,
        host_elapsed_ms: 0,
        max_wait_overrun_us: 0,
        status,
        error: None,
    }
}
fn name(a: &ActionSpec) -> Result<&str, RuntimeError> {
    a.name
        .as_deref()
        .ok_or_else(|| RuntimeError::UnresolvedTarget("missing name".into()))
}
fn location(a: &ActionSpec) -> Result<arknights_plan::GridPos, RuntimeError> {
    a.location
        .ok_or_else(|| RuntimeError::UnresolvedTarget("missing location".into()))
}
fn unit(a: &ActionSpec) -> Result<UnitTarget, RuntimeError> {
    match a.location {
        Some(p) => Ok(UnitTarget::Tile(p)),
        None => Ok(UnitTarget::Name(name(a)?.to_owned())),
    }
}
fn apply_field(roster: &mut FieldRoster, a: &CompiledAction) -> Result<(), RuntimeError> {
    let spec = &a.action;
    match spec.action_type {
        ActionType::Deploy => roster.deploy_with_meta(
            name(spec)?.into(),
            location(spec)?,
            spec.direction.unwrap_or(Direction::None),
            a.frame,
            DeploymentSource::ReplayPrefix,
        )?,
        ActionType::Retreat => {
            let pos = roster.tile(&unit(spec)?)?;
            if roster.occupant(pos).is_none()
                || spec
                    .name
                    .as_deref()
                    .is_some_and(|n| roster.occupant(pos) != Some(n))
            {
                return Err(RuntimeError::UnresolvedTarget(format!(
                    "retreat occupant at {pos:?}"
                )));
            }
            roster.retreat(pos);
        }
        _ => {}
    }
    Ok(())
}
fn summary(s: &ClockSample) -> Value {
    json!({"frame_id":s.frame_id,"elapsed_frames":s.elapsed_frames,"battle_state":s.battle_state.as_str(),
        "cursor_blocked":s.cursor_blocked,"cycle_frame":s.cycle_frame,"total_frames_in_cycle":s.total_frames_in_cycle,
        "cost_is_negative":s.cost_is_negative,"capture_timestamp_ns":s.capture_timestamp_ns,"capture_duration_us":s.capture_duration_us})
}
impl<'a, C: ClockBackend, I: InputBackend> ReplayRunner<'a, C, I> {
    pub fn new(session: &'a mut AgentSession<C, I>) -> Self {
        Self { session }
    }
    pub fn run(
        &mut self,
        plan: &CompiledPlan,
        options: ReplayOptions,
    ) -> Result<ReplayReport, RuntimeError> {
        self.session.require_stage()?;
        let start = Instant::now();
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut report = ReplayReport {
            plan_title: plan.document.doc.title.clone(),
            stage_name: plan.document.stage_name.clone().unwrap_or_default(),
            started_at_unix_ms: millis(unix),
            total_elapsed_ms: 0,
            outcome: Outcome::Completed,
            start_frame: 0,
            end_frame: 0,
            action_results: vec![],
            failure_context: None,
        };
        let original = options.dry_run.then(|| self.session.roster.clone());
        let result = self.execute(plan, &options, &mut report);
        if let Err(e) = result {
            report.outcome = if matches!(e, RuntimeError::Aborted) {
                Outcome::Aborted
            } else {
                Outcome::Failed
            };
            report.failure_context =
                Some(self.failure(&e, options.failure_screenshot_dir.as_deref()));
        }
        if let Some(roster) = original {
            self.session.roster = roster;
        }
        if let Some(last) = &self.session.control.last {
            report.end_frame = last.sample.elapsed_frames;
        }
        report.total_elapsed_ms = millis(start.elapsed());
        Ok(report)
    }
    fn execute(
        &mut self,
        plan: &CompiledPlan,
        options: &ReplayOptions,
        report: &mut ReplayReport,
    ) -> Result<(), RuntimeError> {
        if self.session.control.abort.is_aborted() {
            if let Ok(Some(o)) = self.session.control.clock.latest_sample() {
                report.start_frame = o.sample.elapsed_frames;
            }
            return Err(RuntimeError::Aborted);
        }
        if report.stage_name != self.session.trace.stage_name {
            return Err(RuntimeError::UnresolvedTarget(format!(
                "plan stage {} differs from session {}",
                report.stage_name, self.session.trace.stage_name
            )));
        }
        if !options.dry_run {
            self.session
                .control
                .clock
                .set_cost_recovery_required(plan.document.plan.cost_recovery_required)
                .map_err(RuntimeError::Observe)?;
            self.session.trace.plan = plan.document.plan.clone();
            self.session.trace.opers = plan.document.opers.clone();
        }
        let start = self.session.observe_state()?;
        report.start_frame = start.sample.elapsed_frames;
        let prefix = options.start_from_frame.map_or(0, |cutoff| {
            plan.actions.partition_point(|a| a.frame <= cutoff)
        });
        if let Some(cutoff) = options.start_from_frame {
            let mut roster = self.session.roster.clone();
            roster.clear_field();
            for a in &plan.actions[..prefix] {
                self.session.control.check_abort()?;
                apply_field(&mut roster, a)?;
                report
                    .action_results
                    .push(row(a, ReplayStatus::SkippedByContinuation));
            }
            if report.start_frame < cutoff
                || plan
                    .actions
                    .get(prefix)
                    .is_some_and(|a| report.start_frame > a.frame)
            {
                return Err(crate::barrier::failure(
                    &start.sample,
                    format!("takeover frame outside continuation interval starting at {cutoff}"),
                ));
            }
            ensure_paused_barrier(&start.sample, None)?;
            self.session.roster = roster;
            if !options.dry_run {
                self.session.control.revision += 1;
            }
        }
        ensure_paused_barrier(&start.sample, None)?;
        for a in &plan.actions[prefix..] {
            let started = Instant::now();
            self.session.control.peak_overrun = Duration::ZERO;
            let mut entry = row(a, ReplayStatus::Failed);
            let result = self.action(a, options);
            entry.host_elapsed_ms = millis(started.elapsed());
            entry.max_wait_overrun_us = self
                .session
                .control
                .peak_overrun
                .as_micros()
                .try_into()
                .unwrap_or(u64::MAX);
            match result {
                Ok(_) if options.dry_run => entry.status = ReplayStatus::Planned,
                Ok(frame) => {
                    entry.status = ReplayStatus::Confirmed;
                    entry.confirmed_frame = Some(frame);
                    let drift = i64::try_from(frame.abs_diff(a.frame)).unwrap_or(i64::MAX);
                    entry.drift_frames = Some(if frame < a.frame { -drift } else { drift });
                    if drift != 0 {
                        report.outcome = Outcome::CompletedWithDrift;
                    }
                }
                Err(e) => {
                    if let RuntimeError::FrameOvershoot { actual, target } = &e {
                        entry.drift_frames =
                            Some(i64::try_from(actual.saturating_sub(*target)).unwrap_or(i64::MAX));
                    }
                    entry.error = Some(e.to_string());
                    report.action_results.push(entry);
                    return Err(e);
                }
            }
            report.action_results.push(entry);
        }
        self.session.control.check_abort()
    }
    fn action(&mut self, a: &CompiledAction, options: &ReplayOptions) -> Result<u64, RuntimeError> {
        let dry = options.dry_run;
        let s = &mut self.session;
        let before = s.observe_state()?;
        let advance = s.advance(a.frame, before.state_rev, dry, options.allow_frame_drift);
        let (rev, frame) = match advance {
            Ok(r) => (r.state_rev, r.confirmed_frame),
            Err(RuntimeError::FrameOvershoot { actual, .. }) if options.allow_frame_drift => {
                let now = s.observe_state()?;
                ensure_paused_barrier(&now.sample, Some(actual))?;
                (now.state_rev, actual)
            }
            Err(e) => return Err(e),
        };
        let spec = &a.action;
        let receipt = match spec.action_type {
            ActionType::Deploy => {
                let target = if let Some(index) = spec.extra.get("slot_index") {
                    let i = index
                        .as_u64()
                        .and_then(|v| usize::try_from(v).ok())
                        .ok_or_else(|| {
                            RuntimeError::UnresolvedTarget("invalid slot_index".into())
                        })?;
                    DeployTarget::Slot(i)
                } else {
                    DeployTarget::Name(name(spec)?.into())
                };
                s.tactical(spec.clone(), Some(target), rev, dry)?
            }
            ActionType::Skill | ActionType::Retreat => s.tactical(spec.clone(), None, rev, dry)?,
            ActionType::Output | ActionType::Assert => {
                s.control.check_abort()?;
                let now = s.observe_state()?;
                ensure_paused_barrier(&now.sample, Some(frame))?;
                let expected = spec.expect.as_ref().and_then(|e| e.battle_state.as_deref());
                let mismatch = spec.action_type == ActionType::Assert
                    && expected.is_some_and(|e| e != now.sample.battle_state.as_str());
                if !dry {
                    s.trace.entries.push(TraceEntry {
                        action: spec.clone(),
                        confirmed_frame: (!mismatch).then_some(frame),
                        status: if mismatch {
                            TraceStatus::Failed
                        } else {
                            TraceStatus::Confirmed
                        },
                    });
                    if !mismatch {
                        s.control.revision += 1;
                    }
                }
                if mismatch {
                    return Err(crate::barrier::failure(
                        &now.sample,
                        format!(
                            "assert expected {expected:?}, observed {}",
                            now.sample.battle_state.as_str()
                        ),
                    ));
                }
                return Ok(frame);
            }
            kind => {
                return Err(RuntimeError::UnresolvedTarget(format!(
                    "unsupported compiled action {kind:?}"
                )));
            }
        };
        if dry {
            apply_field(&mut s.roster, a)?;
        }
        Ok(receipt.confirmed_frame)
    }
    fn failure(&mut self, error: &RuntimeError, dir: Option<&Path>) -> FailureContext {
        let s = &mut self.session;
        // Prefer the latest image, retain the last observed one if capture itself failed.
        let capture = s.control.clock.latest_sample();
        let mut snapshot = json!({"error":error.to_string(),"deployed":s.roster.deployed()});
        let obs = match capture {
            Ok(Some(o)) => {
                s.control.record(&o);
                s.control.last.clone()
            }
            Ok(None) => s.control.last.clone(),
            Err(e) => {
                snapshot["capture_error"] = e.to_string().into();
                s.control.last.clone()
            }
        };
        let mut screenshot_path = None;
        snapshot["state_rev"] = s.control.revision.into();
        if let Some(o) = obs {
            snapshot["sample"] = summary(&o.sample);
            snapshot["width"] = o.frame.width.into();
            snapshot["height"] = o.frame.height.into();
            if let Some(dir) = dir {
                let save = (|| -> io::Result<PathBuf> {
                    fs::create_dir_all(dir)?;
                    let timestamp = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos();
                    let path = dir.join(format!("failure-{timestamp}-{}.png", o.sample.frame_id));
                    let slots = s
                        .roster
                        .slots(
                            &o.frame,
                            s.config.ui_scaler,
                            o.visible_slot_count(s.config.slot_count),
                        )
                        .unwrap_or_default();
                    let png = annotated_png(&o, s.stage_opt(), ViewMode::Normal, &slots, None)?;
                    fs::write(&path, png)?;
                    Ok(path)
                })();
                match save {
                    Ok(path) => screenshot_path = Some(path),
                    Err(e) => snapshot["screenshot_error"] = e.to_string().into(),
                }
            }
        }
        FailureContext {
            snapshot,
            recent_samples: s.control.history.iter().map(summary).collect(),
            screenshot_path,
        }
    }
}
