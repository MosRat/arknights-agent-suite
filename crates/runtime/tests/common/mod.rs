#![allow(dead_code)] // Shared fixtures for independent integration-test binaries.
use arknights_frame_ops::{Action, ClientSize, Timing};
use arknights_observe::{
    analysis::scanner::{BattleState, PixelFormat},
    capture::CapturedFrame,
    clock::{ClockSample, Observation},
    data::StageData,
};
use arknights_plan::{CompiledPlan, GridPos, StageMap, TileKind, compile, parse_json};
use arknights_runtime::{barrier::Controller, *};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

pub const SIZE: ClientSize = ClientSize {
    width: 320,
    height: 180,
};
pub const TILE: GridPos = GridPos { x: 1, y: 1 };
pub const DEVICE: GridPos = GridPos { x: 0, y: 1 };
pub const TIME: Duration = Duration::from_millis(100);
pub fn obs(id: u64, frame: u64, state: BattleState) -> Observation {
    let bytes = (0..SIZE.height)
        .flat_map(|y| {
            (0..SIZE.width).flat_map(move |x| {
                let v = if (x / 3 + y / 4) % 2 == 0 { 195 } else { 62 };
                [v, v, v, 255]
            })
        })
        .collect::<Vec<_>>();
    Observation {
        frame: CapturedFrame {
            width: SIZE.width as u32,
            height: SIZE.height as u32,
            format: PixelFormat::Bgra,
            pixels: bytes.into(),
        },
        sample: ClockSample {
            frame_id: id,
            elapsed_frames: frame,
            battle_state: state,
            cycle_frame: Some((frame % 30) as u32),
            total_frames_in_cycle: 30,
            cost_is_negative: false,
            cursor_blocked: false,
            capture_timestamp_ns: id * 100_000_000,
            capture_duration_us: 10,
            timing_debug: None,
        },
    }
}
pub fn paused(id: u64, frame: u64) -> Observation {
    obs(id, frame, BattleState::OneXPaused)
}
pub fn blocked(mut o: Observation) -> Observation {
    o.sample.cursor_blocked = true;
    o
}
pub fn board() -> StageData {
    let tiles = (0..3)
        .flat_map(|y| (0..3).map(move |x| (GridPos { x, y }, TileKind::Ground)))
        .collect();
    let map = StageMap {
        width: 3,
        height: 3,
        tiles,
    };
    StageData {
        heights: map.tiles.keys().map(|&p| (p, 0)).collect(),
        map,
        view: [[0., -5., -8.66], [1., -5.5, -9.]],
    }
}
#[derive(Clone)]
pub struct Mock(Arc<Mutex<Script>>);
#[derive(Clone)]
pub struct Script {
    current: Observation,
    queue: VecDeque<Observation>,
    pub resets: usize,
    pub waits: Vec<u64>,
    pub inputs: Vec<(u64, Action)>,
    pub costs: Vec<f64>,
    wait_started: Option<std::sync::mpsc::Sender<()>>,
    pub abort_on_wait: Option<AbortSignal>,
    pub fail_input: bool,
    pub size_queries: usize,
}
impl Mock {
    pub fn new(current: Observation, events: Vec<Observation>) -> Self {
        Self(Arc::new(Mutex::new(Script {
            current,
            queue: events.into(),
            resets: 0,
            waits: vec![],
            inputs: vec![],
            costs: vec![],
            abort_on_wait: None,
            wait_started: None,
            fail_input: false,
            size_queries: 0,
        })))
    }
    pub fn log(&self) -> Script {
        self.0.lock().unwrap().clone()
    }
    pub fn publish(&self, o: Observation) {
        self.0.lock().unwrap().current = o;
    }
    pub fn notify_on_wait(&self, started: std::sync::mpsc::Sender<()>) {
        self.0.lock().unwrap().wait_started = Some(started);
    }
    pub fn abort_on_wait(&self, abort: AbortSignal) {
        self.0.lock().unwrap().abort_on_wait = Some(abort);
    }
    pub fn fail_input(&self) {
        self.0.lock().unwrap().fail_input = true;
    }
    pub fn controller(&self) -> Controller<Self, Self> {
        Controller::new(
            self.clone(),
            self.clone(),
            Timing::default(),
            AbortSignal::new(),
        )
    }
    pub fn session(&self) -> AgentSession<Self, Self> {
        AgentSession::new(
            self.clone(),
            self.clone(),
            "test",
            board(),
            SessionConfig {
                slot_count: 2,
                ui_scaler: 1.,
                stepper: StepperConfig {
                    confirm_timeout: TIME,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    }
}
impl ClockBackend for Mock {
    fn latest_sample(&self) -> io::Result<Option<Observation>> {
        Ok(Some(self.0.lock().unwrap().current.clone()))
    }
    fn wait_sample_after(&self, watermark: u64, timeout: Duration) -> io::Result<Observation> {
        let mut log = self.0.lock().unwrap();
        log.waits.push(watermark);
        if let Some(tx) = log.wait_started.take() {
            tx.send(()).unwrap();
        }
        if let Some(abort) = log.abort_on_wait.take() {
            abort.abort();
        }
        match log.queue.pop_front() {
            Some(o) => {
                if o.sample.frame_id > log.current.sample.frame_id {
                    log.current = o.clone();
                }
                Ok(o)
            }
            None => {
                std::thread::sleep(timeout);
                Err(io::ErrorKind::TimedOut.into())
            }
        }
    }
    fn set_cost_recovery_required(&self, required: f64) -> io::Result<()> {
        self.0.lock().unwrap().costs.push(required);
        Ok(())
    }
    fn reset_timer(&self) -> io::Result<()> {
        self.0.lock().unwrap().resets += 1;
        self.0.lock().unwrap().current.sample.elapsed_frames = 0;
        Ok(())
    }
}
impl InputBackend for Mock {
    fn client_size(&self) -> Result<ClientSize, RuntimeError> {
        self.0.lock().unwrap().size_queries += 1;
        Ok(SIZE)
    }
    fn execute_action(
        &mut self,
        action: Action,
        _: Timing,
        abort: &AbortSignal,
    ) -> Result<ExecutionTiming, RuntimeError> {
        if abort.is_aborted() {
            return Err(RuntimeError::Aborted);
        }
        let mut log = self.0.lock().unwrap();
        let id = log.current.sample.frame_id;
        log.inputs.push((id, action));
        if log.fail_input {
            return Err(RuntimeError::Input(io::Error::other("input unavailable")));
        }
        Ok(ExecutionTiming {
            elapsed: Duration::from_millis(2),
            max_wait_overrun: Duration::from_micros(17),
        })
    }
}
pub fn plan(actions: &str) -> CompiledPlan {
    let doc = parse_json(&format!(
        r#"{{"stage_name":"test","plan":{{"cost_recovery_required":2}},"actions":{actions}}}"#
    ))
    .unwrap();
    let compiled = compile(&doc, Some(&board().map));
    compiled
        .plan
        .unwrap_or_else(|| panic!("{:?}", compiled.diagnostics))
}
pub const ACTIONS: &str = r#"[
    {"type":"Deploy","name":"A","slot_index":0,"location":[1,1],"direction":"Right","frame":1},
    {"type":"Skill","name":"A","frame":2},
    {"type":"Retreat","name":"A","frame":2},
    {"type":"Assert","expect":{"battle_state":"1x_paused"},"frame":2},
    {"type":"Output","frame":2}
]"#;
