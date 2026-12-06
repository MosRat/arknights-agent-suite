//! 常规作战帧操。动作以游戏客户区物理像素定位，时序参考 AFA 的 HotkeyActions。
//! 调用者负责确认关卡和暂停状态。生成的输入序列可以预览、记录或交给平台后端执行。

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{fmt, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientSize {
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Key {
    Escape,
    PauseBattle,
    ChangeSpeed,
    ReleaseSkill,
    Retreat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Step {
    KeyDown(Key),
    KeyUp(Key),
    Wait(Duration),
    MouseClick(Point),
    TouchTap(Point),
    TouchDown(Point),
    TouchMove(Point),
    TouchUp(Point),
    /// 先恢复无接触触控位置，再将系统光标移回目标。
    RestorePointer(Point),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorAction {
    Skill,
    Retreat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeployParams {
    pub card: Point,
    pub target: Point,
    pub direction: Direction,
}

impl OperatorAction {
    fn key(self) -> Key {
        match self {
            Self::Skill => Key::ReleaseSkill,
            Self::Retreat => Key::Retreat,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameAdvance {
    Ms16,
    Ms33,
    Ms166,
    Custom(Duration),
}

impl FrameAdvance {
    /// AFA 三档的名称表示标称游戏时间，默认输入间隔分别为 16、30、165 ms。
    pub fn delay(self) -> Duration {
        match self {
            Self::Ms16 => Duration::from_millis(16),
            Self::Ms33 => Duration::from_millis(30),
            Self::Ms166 => Duration::from_millis(165),
            Self::Custom(delay) => delay,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 按下暂停热键触发的 Esc 脉冲。
    PressPause,
    /// 松开暂停热键触发的游戏暂停键脉冲。
    ReleasePause,
    ToggleSpeed,
    /// 从暂停状态发起一次过帧。
    Advance(FrameAdvance),
    /// 对已选中的干员操作。
    Selected(OperatorAction),
    /// 作战中点击干员并使用技能或撤退。
    OneClick(Point, OperatorAction),
    PauseSelect(Point),
    Paused(Point, OperatorAction),
    SwitchView(Point),
    Deploy(DeployParams),
    UiClick(Point),
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// 按当前游戏帧率设置，默认 60 FPS 对应 17 ms。
    pub frame_ms: u16,
    pub click_delay: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            frame_ms: 17,
            click_delay: Duration::from_millis(50),
        }
    }
}

impl Timing {
    /// 根据检测到的目标帧率调整等待，保留点击延迟。AFA 自动模式在高刷屏上按 120 FPS 留余量。
    pub fn with_detected_fps(mut self, fps: std::num::NonZeroU32) -> Self {
        self.frame_ms = 1000u32.div_ceil(fps.get().min(120)) as u16;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    EmptyClient,
    OutsideClient(Point),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyClient => f.write_str("game client has no area"),
            Self::OutsideClient(p) => {
                write!(f, "target ({}, {}) is outside the game client", p.x, p.y)
            }
        }
    }
}
impl std::error::Error for PlanError {}

impl Action {
    pub fn plan(self, size: ClientSize, timing: Timing) -> Result<Vec<Step>, PlanError> {
        use Step::*;
        const HOLD: Duration = Duration::from_millis(50);
        if size.width <= 0 || size.height <= 0 {
            return Err(PlanError::EmptyClient);
        }
        let tap = |key| [KeyDown(key), Wait(HOLD), KeyUp(key)];
        match self {
            Self::PressPause => Ok(tap(Key::Escape).into()),
            Self::ReleasePause => Ok(tap(Key::PauseBattle).into()),
            Self::ToggleSpeed => Ok(tap(Key::ChangeSpeed).into()),
            Self::UiClick(p) => {
                validate_point(size, p)?;
                Ok(vec![MouseClick(p)])
            }
            Self::Selected(op) => Ok(tap(op.key()).into()),
            Self::Advance(preset) => Ok(vec![
                KeyDown(Key::Escape),
                Wait(preset.delay()),
                KeyDown(Key::PauseBattle),
                Wait(HOLD),
                KeyUp(Key::Escape),
                KeyUp(Key::PauseBattle),
            ]),
            Self::OneClick(p, _)
            | Self::Paused(p, _)
            | Self::PauseSelect(p)
            | Self::SwitchView(p) => {
                validate_point(size, p)?;
                if let Self::OneClick(_, op) = self {
                    let mut steps = vec![MouseClick(p), Wait(timing.click_delay)];
                    steps.extend(tap(op.key()));
                    return Ok(steps);
                }
                let pause_button = |permille: i64| Point {
                    x: (i64::from(size.width) * permille / 1000) as i32,
                    y: (i64::from(size.height) * 70 / 1000) as i32,
                };
                let mut steps = vec![
                    TouchTap(pause_button(940)),
                    TouchTap(p),
                    TouchTap(pause_button(965)),
                ];
                let settle = Duration::from_micros(u64::from(timing.frame_ms) * 1500);
                match self {
                    Self::SwitchView(_) => steps.push(TouchTap(p)),
                    Self::Paused(_, op) => steps.extend([
                        Wait(timing.click_delay),
                        KeyDown(op.key()),
                        Wait(settle.saturating_sub(timing.click_delay)),
                        RestorePointer(p),
                        Wait(HOLD),
                        KeyUp(op.key()),
                    ]),
                    _ => steps.extend([Wait(settle), RestorePointer(p)]),
                }
                Ok(steps)
            }
            Self::Deploy(params) => plan_deploy(params, size),
        }
    }
}

fn validate_point(size: ClientSize, p: Point) -> Result<(), PlanError> {
    if !(0..size.width).contains(&p.x) || !(0..size.height).contains(&p.y) {
        return Err(PlanError::OutsideClient(p));
    }
    Ok(())
}

fn plan_deploy(params: DeployParams, size: ClientSize) -> Result<Vec<Step>, PlanError> {
    use Step::{TouchDown, TouchUp, Wait};
    validate_point(size, params.card)?;
    validate_point(size, params.target)?;
    let distance = f64::from(params.card.x - params.target.x)
        .hypot(f64::from(params.card.y - params.target.y));
    let ticks = (distance * 0.075).ceil().clamp(30.0, 150.0) as u32;
    let mut steps = vec![TouchDown(params.card)];
    drag(&mut steps, params.card, params.target, ticks);
    steps.extend([Wait(Duration::from_millis(50)), TouchUp(params.target)]);
    let scaled = |pixels: i64| (i64::from(size.height) * pixels / 720).max(1) as i32;
    let length = scaled(400);
    let radius = scaled(100);
    let offset = match params.direction {
        Direction::Up => (0, -length),
        Direction::Down => (0, length),
        Direction::Left => (-length, 0),
        Direction::Right => (length, 0),
        Direction::None => return Ok(steps),
    };
    // Shift the whole swipe into the client, preserving its direction at the edges.
    let segment = |origin: i32, delta: i32, extent: i32| {
        let delta = delta.clamp(1 - extent, extent - 1);
        let end = origin.saturating_add(delta).clamp(0, extent - 1);
        let shift = (end - delta - origin).clamp(-radius, radius);
        (origin + shift, end)
    };
    let (x, end_x) = segment(params.target.x, offset.0, size.width);
    let (y, end_y) = segment(params.target.y, offset.1, size.height);
    let start = Point { x, y };
    let end = Point { x: end_x, y: end_y };
    steps.extend([Wait(Duration::from_millis(200)), TouchDown(start)]);
    drag(&mut steps, start, end, 15);
    steps.extend([TouchUp(end), Wait(Duration::from_millis(150))]);
    Ok(steps)
}

fn drag(steps: &mut Vec<Step>, start: Point, end: Point, ticks: u32) {
    for tick in 1..=ticks {
        let t = f64::from(tick) / f64::from(ticks);
        let progress = 1.0 - (1.0 - t).powi(3);
        let coordinate =
            |a: i32, b: i32| (f64::from(a) + f64::from(b - a) * progress).round() as i32;
        steps.extend([
            Step::Wait(Duration::from_millis(10)),
            Step::TouchMove(Point {
                x: coordinate(start.x, end.x),
                y: coordinate(start.y, end.y),
            }),
        ]);
    }
}

#[derive(Clone, Default)]
pub struct AbortSignal(Arc<AtomicBool>);

impl AbortSignal {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn abort(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_aborted(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct ExecutionTiming {
    /// 首个输入前至动作结束的总耗时（不含排队与动作编排）。
    pub elapsed: Duration,
    /// 所有显式等待中，从前一输入完成到下一输入开始分派，超过计划间隔的最大值。
    pub max_wait_overrun: Duration,
}
