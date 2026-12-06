use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceEntry {
    pub action: ActionSpec,
    pub confirmed_frame: Option<u64>,
    pub status: TraceStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TraceStatus {
    Confirmed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTrace {
    pub stage_name: String,
    pub plan: PlanMeta,
    pub opers: Vec<OperatorSpec>,
    pub entries: Vec<TraceEntry>,
}

#[derive(Debug, Default)]
pub struct DistillOptions {
    pub title: Option<String>,
    pub include_asserts: bool,
}

pub fn distill_trace_to_plan(trace: &SessionTrace, options: DistillOptions) -> PlanDocument {
    let actions = trace
        .entries
        .iter()
        .filter(|e| {
            e.status == TraceStatus::Confirmed
                && (options.include_asserts || e.action.action_type != ActionType::Assert)
        })
        .filter_map(|entry| {
            let frame = entry.confirmed_frame?;
            let mut action = entry.action.clone();
            action.trigger = Trigger::Frame { frame };
            Some(action)
        })
        .collect();
    PlanDocument {
        schema_version: 1,
        stage_name: Some(trace.stage_name.clone()),
        doc: DocumentMeta {
            title: options.title,
            ..Default::default()
        },
        plan: PlanMeta {
            mode: default_mode(),
            ..trace.plan.clone()
        },
        opers: trace.opers.clone(),
        actions,
        extra: BTreeMap::new(),
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Outcome {
    Completed,
    CompletedWithDrift,
    Aborted,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum ReplayStatus {
    Confirmed,
    /// Resolved against the preview roster. No game input or confirmation.
    Planned,
    SkippedByContinuation,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionReplayResult {
    pub action_id: Option<String>,
    pub action_index: usize,
    pub action_type: ActionType,
    pub target_frame: u64,
    pub confirmed_frame: Option<u64>,
    pub drift_frames: Option<i64>,
    pub host_elapsed_ms: u64,
    pub max_wait_overrun_us: u64,
    pub status: ReplayStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailureContext {
    pub snapshot: Value,
    pub recent_samples: Vec<Value>,
    pub screenshot_path: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayReport {
    pub plan_title: Option<String>,
    pub stage_name: String,
    pub started_at_unix_ms: u64,
    pub total_elapsed_ms: u64,
    pub outcome: Outcome,
    pub start_frame: u64,
    pub end_frame: u64,
    pub action_results: Vec<ActionReplayResult>,
    pub failure_context: Option<FailureContext>,
}
