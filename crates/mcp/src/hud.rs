//! Lossy, bounded telemetry. The game dispatcher never waits for a paint.
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
mod win32;
pub const MAX_LOG_ENTRIES: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallOutcome {
    Ok,
    DryRun,
    Error(String),
    Aborted,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryState {
    Running,
    Finished {
        elapsed_ms: u64,
        outcome: CallOutcome,
        detail: String,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub struct HudEntry {
    pub seq: u64,
    pub time_label: String,
    pub tool: String,
    pub summary: String,
    pub state: EntryState,
}
#[derive(Debug, PartialEq, Eq)]
pub enum HudEvent {
    ServerConfigured {
        transport: String,
        read_only: bool,
        dry_run: bool,
    },
    Attached {
        pid: Option<u32>,
        hwnd: Option<isize>,
        stage_id: Option<String>,
        read_only: bool,
        state_rev: u64,
    },
    StageChanged {
        stage_id: String,
        state_rev: u64,
    },
    Snapshot {
        state_rev: Option<u64>,
        frame: Option<u64>,
        battle_state: Option<String>,
    },
    CallStarted {
        seq: u64,
        time_label: String,
        tool: String,
        summary: String,
    },
    CallFinished {
        seq: u64,
        elapsed_ms: u64,
        outcome: CallOutcome,
        detail: String,
    },
    Aborted {
        reason: Option<String>,
    },
    Shutdown,
}

#[derive(Default, Debug)]
pub struct HudState {
    pub transport: String,
    pub read_only: bool,
    pub dry_run: bool,
    pub target_pid: Option<u32>,
    pub target_hwnd: Option<isize>,
    pub stage_id: Option<String>,
    pub state_rev: Option<u64>,
    pub frame: Option<u64>,
    pub battle_state: Option<String>,
    pub aborted: bool,
    pub abort_reason: Option<String>,
    pub entries: VecDeque<HudEntry>,
}
impl HudState {
    pub fn apply(&mut self, event: HudEvent) {
        match event {
            HudEvent::ServerConfigured {
                transport,
                read_only,
                dry_run,
            } => {
                self.transport = transport;
                self.read_only = read_only;
                self.dry_run = dry_run;
            }
            HudEvent::Attached {
                pid,
                hwnd,
                stage_id,
                read_only,
                state_rev,
            } => {
                self.target_pid = pid;
                self.target_hwnd = hwnd;
                self.stage_id = stage_id;
                self.read_only = read_only;
                self.state_rev = Some(state_rev);
                self.frame = None;
                self.battle_state = None;
                self.aborted = false;
                self.abort_reason = None;
            }
            HudEvent::StageChanged {
                stage_id,
                state_rev,
            } => {
                self.stage_id = Some(stage_id);
                self.state_rev = Some(state_rev);
            }
            HudEvent::Snapshot {
                state_rev,
                frame,
                battle_state,
            } => {
                self.state_rev = state_rev.or(self.state_rev);
                self.frame = frame.or(self.frame);
                if battle_state.is_some() {
                    self.battle_state = battle_state;
                }
            }
            HudEvent::CallStarted {
                seq,
                time_label,
                tool,
                summary,
            } => {
                if self.entries.len() == MAX_LOG_ENTRIES {
                    self.entries.pop_front();
                }
                self.entries.push_back(HudEntry {
                    seq,
                    time_label,
                    tool,
                    summary,
                    state: EntryState::Running,
                });
            }
            HudEvent::CallFinished {
                seq,
                elapsed_ms,
                outcome,
                detail,
            } => {
                if let Some(entry) = self.entries.iter_mut().find(|entry| entry.seq == seq) {
                    entry.state = EntryState::Finished {
                        elapsed_ms,
                        outcome,
                        detail,
                    };
                }
            }
            HudEvent::Aborted { reason } => {
                self.aborted = true;
                self.abort_reason = reason;
            }
            HudEvent::Shutdown => (),
        }
    }
}

// Bound work and storage even for invalid calls containing long strings or inline plans.
pub(crate) fn compact(value: &str) -> String {
    let mut chars = value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch });
    let mut result: String = chars.by_ref().take(63).collect();
    if let Some(last) = chars.next() {
        result.push(if chars.next().is_some() { '…' } else { last });
    }
    result
}
fn basename(path: &str) -> String {
    compact(path.rsplit(['/', '\\']).next().unwrap_or(""))
}
fn point(value: &Value) -> String {
    match value.as_array().map(Vec::as_slice) {
        Some([x, y]) if x.is_number() && y.is_number() => format!("[{x},{y}]"),
        _ => String::new(),
    }
}
pub fn summarize_call(tool: &str, args: &Value) -> String {
    let field = |k: &str| args[k].as_str().map(compact).unwrap_or_default();
    let unit = || {
        args["operator_name"]
            .as_str()
            .map(compact)
            .or_else(|| args["slot_index"].as_u64().map(|n| format!("#{n}")))
            .unwrap_or_else(|| point(&args["tile"]))
    };
    let summary = match tool {
        "battle_deploy" => format!(
            "{} -> {} {}",
            unit(),
            point(&args["tile"]),
            field("direction")
        ),
        "battle_advance" => args["to_frame"]
            .as_u64()
            .map(|n| format!("to F{n}"))
            .or_else(|| args["delta_frames"].as_u64().map(|n| format!("+{n}F")))
            .unwrap_or_default(),
        "battle_skill" | "battle_retreat" | "squad_bind_slot" => unit(),
        "squad_bind_batch" => args["squad_name"]
            .as_str()
            .map(compact)
            .or_else(|| {
                args["bindings"]
                    .as_array()
                    .map(|a| format!("{} slots", a.len()))
            })
            .unwrap_or_default(),
        "squad_profile_get" => field("squad_name"),
        "squad_profile_update" => {
            let ops = args["operators"].as_object().map_or(0, |o| o.len());
            let squads = args["squads"].as_object().map_or(0, |o| o.len());
            format!("{ops} ops, {squads} squads")
        }
        "battle_set_paused" => if args["paused"] == true {
            "pause"
        } else {
            "resume"
        }
        .into(),
        "ui_click" => format!(
            "{}{}",
            if args["coords"] == "pixels" {
                "px "
            } else {
                ""
            },
            point(&args["point"])
        ),
        "observe_screen" => compact(args["overlay"].as_str().unwrap_or("tile_grid")),
        "session_attach" => compact(args["stage_id"].as_str().unwrap_or("unscoped")),
        "session_set_stage" | "stage_map_info" | "intel_stage" => field("stage_id"),
        "intel_coverage" | "intel_operator" => field("operator"),
        "intel_enemy" => field("enemy"),
        "intel_search" => field("query"),
        "session_abort" => field("reason"),
        "plan_replay" | "plan_validate" => args["plan_path"]
            .as_str()
            .map(basename)
            .unwrap_or_else(|| "inline".into()),
        "trace_export_plan" => args["output_path"]
            .as_str()
            .map(basename)
            .unwrap_or_default(),
        _ => String::new(),
    };
    let mut summary = compact(&summary);
    if args["dry_run"] == true {
        if !summary.is_empty() {
            summary.push(' ');
        }
        summary.push_str("(dry)");
    }
    summary
}

fn sample(data: &Value) -> &Value {
    data.get("sample")
        .or_else(|| data.get("clock").and_then(|c| c.get("sample")))
        .or_else(|| data.get("summary"))
        .unwrap_or(&Value::Null)
}
pub(crate) fn snapshot(data: &Value) -> Option<HudEvent> {
    let s = sample(data);
    let state_rev = data["state_rev"].as_u64();
    let frame = data["confirmed_frame"]
        .as_u64()
        .or_else(|| s["elapsed_frames"].as_u64());
    let battle_state = s["battle_state"].as_str().map(compact);
    (state_rev.is_some() || frame.is_some() || battle_state.is_some()).then_some(
        HudEvent::Snapshot {
            state_rev,
            frame,
            battle_state,
        },
    )
}
pub fn extract_result_detail(_tool: &str, data: &Value) -> String {
    [
        data["confirmed_frame"].as_u64().map(|f| format!("F{f}")),
        data["state_rev"].as_u64().map(|r| format!("r{r}")),
        data["outcome"].as_str().map(compact),
        data["saved_path"].as_str().map(basename),
        sample(data)["battle_state"].as_str().map(compact),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ")
}

pub fn format_local_hms(time: SystemTime) -> String {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => i128::from(d.as_secs()),
        Err(e) => {
            -i128::from(e.duration().as_secs()) - i128::from(e.duration().subsec_nanos() != 0)
        }
    };
    #[cfg(windows)]
    if let Some(local) = win32::local_hms(seconds) {
        return local;
    }
    let seconds = seconds.rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

struct Sender {
    tx: SyncSender<HudEvent>,
    seq: AtomicU64,
    wake: Option<Box<dyn Fn() + Send + Sync>>,
}
pub(crate) struct StartedCall {
    seq: u64,
    timer: Instant,
}
#[derive(Clone, Default)]
pub struct HudHandle(Option<Arc<Sender>>);
impl HudHandle {
    pub fn disabled() -> Self {
        Self(None)
    }
    /// Bounded receiver for headless consumers, including integration tests.
    pub fn channel() -> (Self, Receiver<HudEvent>) {
        Self::with_wake(None)
    }
    fn with_wake(wake: Option<Box<dyn Fn() + Send + Sync>>) -> (Self, Receiver<HudEvent>) {
        let (tx, rx) = mpsc::sync_channel(128);
        (
            Self(Some(Arc::new(Sender {
                tx,
                seq: AtomicU64::new(1),
                wake,
            }))),
            rx,
        )
    }
    pub fn emit(&self, event: HudEvent) {
        if let Some(sender) = &self.0
            && sender.tx.try_send(event).is_ok()
            && let Some(wake) = &sender.wake
        {
            wake();
        }
    }
    pub(crate) fn enabled(&self) -> bool {
        self.0.is_some()
    }
    pub(crate) fn start(&self, tool: &str, args: &Value, time: SystemTime) -> Option<StartedCall> {
        let seq = self.0.as_ref()?.seq.fetch_add(1, Ordering::Relaxed);
        let timer = Instant::now();
        self.emit(HudEvent::CallStarted {
            seq,
            tool: compact(tool),
            time_label: format_local_hms(time),
            summary: summarize_call(tool, args),
        });
        Some(StartedCall { seq, timer })
    }

    pub(crate) fn finish(
        &self,
        call: StartedCall,
        tool: &str,
        preview: bool,
        data: Result<&Value, &crate::ToolError>,
    ) {
        let elapsed_ms = call.timer.elapsed().as_millis() as u64;
        let (outcome, detail) = match data {
            Ok(data) => {
                if let Some(event) = snapshot(data) {
                    self.emit(event);
                }
                let outcome = match tool {
                    "session_abort" => CallOutcome::Aborted,
                    "plan_replay" | "trace_export_plan" if preview => CallOutcome::DryRun,
                    "observe_screen" if data["saved"] == false => CallOutcome::DryRun,
                    _ if data["dry_run"] == true && data["confirmed_frame"].is_number() => {
                        CallOutcome::DryRun
                    }
                    _ => CallOutcome::Ok,
                };
                (outcome, extract_result_detail(tool, data))
            }
            Err(error) => {
                let outcome = if error.code == "Aborted" {
                    CallOutcome::Aborted
                } else {
                    CallOutcome::Error(error.code.into())
                };
                (outcome, compact(&error.message))
            }
        };
        self.emit(HudEvent::CallFinished {
            seq: call.seq,
            elapsed_ms,
            outcome,
            detail,
        });
    }
}

#[cfg(windows)]
pub(crate) use win32::{HudGuard, spawn_hud};
#[cfg(not(windows))]
pub(crate) struct HudGuard;
#[cfg(not(windows))]
pub(crate) fn spawn_hud() -> (HudHandle, Option<HudGuard>) {
    (HudHandle::disabled(), None)
}
