use arknights_observe::{
    data::{ExternalMaaResourceProvider, ResourceProvider, StageData},
    overlay::{OverlayMode, UnitOverlay},
    projection::ViewMode,
};
use arknights_plan::{CompiledPlan, Direction, GridPos, ReplayReport, SessionTrace, StageMap};
use arknights_runtime::*;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
pub struct AttachOptions {
    /// Empty when attached without a preset stage.
    #[serde(default)]
    pub stage_id: String,
    pub pid: Option<u32>,
    pub region: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub ui_scaler: Option<f64>,
    pub cost_recovery_required: Option<f64>,
    pub current_frame: Option<u64>,
    pub slot_count: Option<usize>,
    #[serde(default)]
    pub read_only: bool,
}

pub enum BattleAction {
    Bind(usize, String),
    BindBatch(Vec<(usize, String)>),
    Pause(bool),
    Delta(u64),
    Advance(u64),
    Deploy(DeployTarget, GridPos, Direction),
    Skill(UnitTarget),
    Retreat(UnitTarget),
    ToggleSpeed,
    Restart {
        wait_start_pause: bool,
        cn_1_7_practice: bool,
    },
}

pub trait SessionHandle {
    fn state_rev(&self) -> u64;
    fn state(&mut self) -> Result<StateSnapshot, RuntimeError>;
    fn screen(
        &mut self,
        mode: ViewMode,
        grid: bool,
        details: bool,
        width: u32,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError>;
    fn action(
        &mut self,
        action: BattleAction,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError>;
    fn replay(
        &mut self,
        plan: &CompiledPlan,
        options: ReplayOptions,
    ) -> Result<ReplayReport, RuntimeError>;
    fn trace(&self) -> &SessionTrace;
    fn map(&self) -> &StageMap;
    fn map_opt(&self) -> Option<&StageMap> {
        Some(self.map())
    }
    fn deployed_meta(&self) -> BTreeMap<String, DeploymentMeta> {
        BTreeMap::new()
    }
    fn screen_mode(
        &mut self,
        view: ViewMode,
        overlay: OverlayMode,
        width: u32,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        self.screen(
            view,
            overlay != OverlayMode::None,
            overlay == OverlayMode::Full,
            width,
        )
    }
    fn screen_with_units(
        &mut self,
        view: ViewMode,
        overlay: OverlayMode,
        width: u32,
        units: &[UnitOverlay],
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        if units.is_empty() {
            return self.screen_mode(view, overlay, width);
        }
        Err(unsupported())
    }
    fn set_stage(&mut self, _id: String, _stage: StageData) -> Result<(), RuntimeError> {
        Err(unsupported())
    }
    fn ui_click(
        &mut self,
        _options: UiClickOptions,
        _rev: u64,
        _dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        Err(unsupported())
    }
    fn stage_enter(
        &mut self,
        _config: &EnterConfig,
        _rev: u64,
        _dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        Err(unsupported())
    }
    fn abort_signal(&self) -> AbortSignal;
}
fn unsupported() -> RuntimeError {
    RuntimeError::Io(io::Error::new(
        io::ErrorKind::Unsupported,
        "session backend does not support navigation",
    ))
}
impl<C: ClockBackend, I: InputBackend> SessionHandle for AgentSession<C, I> {
    fn state_rev(&self) -> u64 {
        self.state_rev()
    }
    fn state(&mut self) -> Result<StateSnapshot, RuntimeError> {
        self.observe_state()
    }
    fn screen(
        &mut self,
        mode: ViewMode,
        grid: bool,
        details: bool,
        width: u32,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        self.observe_screen_layers(mode, grid, details, Some(width))
    }
    fn action(
        &mut self,
        action: BattleAction,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        match action {
            BattleAction::Bind(i, n) => self.bind_slot_with_preview(i, n, rev, dry),
            BattleAction::BindBatch(list) => self.bind_slots_with_preview(&list, rev, dry),
            BattleAction::Pause(true) => self.pause(rev, dry),
            BattleAction::Pause(false) => self.resume(rev, dry),
            BattleAction::Delta(n) => self.advance_delta(n, rev, dry),
            BattleAction::Advance(n) => self.advance_to_frame(n, rev, dry),
            BattleAction::Deploy(t, p, d) => self.deploy(t, p, d, rev, dry),
            BattleAction::Skill(t) => self.skill(t, rev, dry),
            BattleAction::Retreat(t) => self.retreat(t, rev, dry),
            BattleAction::ToggleSpeed => self.toggle_speed(rev, dry),
            BattleAction::Restart {
                wait_start_pause,
                cn_1_7_practice,
            } => self.stage_restart(
                &RestartConfig {
                    wait_start_pause,
                    cn_1_7_practice,
                    ..Default::default()
                },
                rev,
                dry,
            ),
        }
    }
    fn replay(
        &mut self,
        plan: &CompiledPlan,
        options: ReplayOptions,
    ) -> Result<ReplayReport, RuntimeError> {
        ReplayRunner::new(self).run(plan, options)
    }
    fn trace(&self) -> &SessionTrace {
        self.trace()
    }
    fn map(&self) -> &StageMap {
        &self.stage().map
    }
    fn map_opt(&self) -> Option<&StageMap> {
        self.stage_opt().map(|s| &s.map)
    }
    fn deployed_meta(&self) -> BTreeMap<String, DeploymentMeta> {
        self.roster().deployed_meta().clone()
    }
    fn screen_mode(
        &mut self,
        view: ViewMode,
        overlay: OverlayMode,
        width: u32,
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        self.observe_screen_mode(view, overlay, Some(width))
    }
    fn screen_with_units(
        &mut self,
        view: ViewMode,
        overlay: OverlayMode,
        width: u32,
        units: &[UnitOverlay],
    ) -> Result<(StateSnapshot, Vec<u8>), RuntimeError> {
        self.observe_screen_with_units(view, overlay, units, Some(width))
    }
    fn set_stage(&mut self, id: String, stage: StageData) -> Result<(), RuntimeError> {
        self.set_stage(id, stage);
        Ok(())
    }
    fn ui_click(
        &mut self,
        options: UiClickOptions,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.ui_click(options, rev, dry)
    }
    fn stage_enter(
        &mut self,
        config: &EnterConfig,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        self.stage_enter(config, rev, dry)
    }
    fn abort_signal(&self) -> AbortSignal {
        self.abort_signal()
    }
}

pub struct Attachment<S: SessionHandle + ?Sized = dyn SessionHandle> {
    pub session: Box<S>,
    pub info: Value,
}
pub trait SessionFactory<S: SessionHandle + ?Sized = dyn SessionHandle> {
    fn attach(&mut self, options: &AttachOptions) -> io::Result<Attachment<S>>;
    fn stage_data(&mut self, id: &str, dir: Option<&Path>) -> io::Result<StageData> {
        Ok(provider(dir)?.stage(id)?.clone())
    }
    fn stage_map(&mut self, id: &str, dir: Option<&Path>) -> io::Result<StageMap> {
        Ok(self.stage_data(id, dir)?.map)
    }
}
fn provider(dir: Option<&Path>) -> io::Result<ExternalMaaResourceProvider> {
    dir.map_or_else(ExternalMaaResourceProvider::from_default_locations, |d| {
        Ok(ExternalMaaResourceProvider::new(d))
    })
}

pub struct NativeFactory;
impl SessionFactory for NativeFactory {
    fn attach(&mut self, opts: &AttachOptions) -> io::Result<Attachment> {
        let attachment = HttpNativeFactory.attach(opts)?;
        Ok(Attachment {
            session: attachment.session,
            info: attachment.info,
        })
    }
}

pub struct HttpNativeFactory;
impl SessionFactory<dyn SessionHandle + Send> for HttpNativeFactory {
    #[cfg(not(windows))]
    fn attach(&mut self, _: &AttachOptions) -> io::Result<Attachment<dyn SessionHandle + Send>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "live attachment requires a Windows interactive desktop",
        ))
    }
    #[cfg(windows)]
    fn attach(&mut self, opts: &AttachOptions) -> io::Result<Attachment<dyn SessionHandle + Send>> {
        use arknights_frame_ops::Timing;
        use arknights_frame_win32::{
            Region, detect_frame_rate, detect_key_bindings_with_source, detect_ui_scaler,
            find_game_windows,
        };
        use arknights_observe::{
            analysis::roi::DEFAULT_UI_SCALER, capture::wgc::WgcController,
            clock::EmbeddedRulerClock,
        };
        use serde_json::json;
        let region = match opts.region.as_deref().unwrap_or("cn") {
            "cn" => Region::China,
            "tw" => Region::Taiwan,
            "jp" => Region::Japan,
            "kr" => Region::Korea,
            "en" | "global" => Region::Global,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unknown region",
                ));
            }
        };
        let stage = if opts.stage_id.is_empty() {
            None
        } else {
            Some(self.stage_data(&opts.stage_id, opts.data_dir.as_deref())?)
        };
        let window = find_game_windows()?
            .into_iter()
            .filter(|w| opts.pid.is_none_or(|p| w.pid == p))
            .max_by_key(|w| {
                (
                    w.foreground,
                    i64::from(w.size.width) * i64::from(w.size.height),
                )
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "no matching visible Arknights client",
                )
            })?;
        let scaler = match opts.ui_scaler {
            Some(s) => s,
            None => detect_ui_scaler(region)?.unwrap_or(DEFAULT_UI_SCALER),
        };
        let rate = detect_frame_rate(window.pid, region);
        let (fps, source) = match rate {
            Ok(r) => (r.fps, format!("{:?}", r.source)),
            Err(e) => {
                eprintln!("FPS detection: {e}; using 60 FPS");
                (std::num::NonZeroU32::new(60).unwrap(), "fallback".into())
            }
        };
        let (bindings, origin) = detect_key_bindings_with_source(region)?;
        let required = opts.cost_recovery_required.unwrap_or(1.);
        let clock = EmbeddedRulerClock::start_at(
            WgcController::new(Some(window.hwnd), None, None),
            required,
            scaler,
            opts.current_frame.unwrap_or(0),
        )?;
        let info = json!({"pid":window.pid,"hwnd":window.hwnd,"width":window.size.width,"height":window.size.height,"fps":fps,"fps_source":source,
            "ui_scaler":scaler,"cost_recovery_required":required,"binding_source":format!("{origin:?}"),"stage_width":stage.as_ref().map(|s| s.map.width),"stage_height":stage.as_ref().map(|s| s.map.height),
            "bindings":{"pause":bindings.pause,"speed":bindings.speed,"skill":bindings.skill,"retreat":bindings.retreat}});
        let session = AgentSession::with_optional_stage(
            clock,
            WindowsInput {
                pid: window.pid,
                bindings,
            },
            stage.map(|s| (opts.stage_id.clone(), s)),
            SessionConfig {
                timing: Timing::default().with_detected_fps(fps),
                ui_scaler: scaler,
                slot_count: opts.slot_count.unwrap_or(12),
                ..Default::default()
            },
            arknights_plan::PlanMeta {
                cost_recovery_required: required,
                ui_scaler_hint: Some(scaler),
                ..Default::default()
            },
        );
        Ok(Attachment {
            session: Box::new(session),
            info,
        })
    }
}
