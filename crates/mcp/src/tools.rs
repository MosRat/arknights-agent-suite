use crate::{base64, catalog, *};
use arknights_observe::{overlay::OverlayMode, projection::ViewMode};
use arknights_plan::{
    DistillOptions, Outcome, PlanDocument, StageMap, TileKind, compile, distill_trace_to_plan,
};
use arknights_runtime::{
    ClickCoords, DeployTarget, EnterConfig, ReplayOptions, UiClickOptions, UnitTarget,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

pub(crate) struct ToolOutput {
    pub data: Value,
    pub png: Option<Vec<u8>>,
}
impl From<Value> for ToolOutput {
    fn from(data: Value) -> Self {
        Self { data, png: None }
    }
}
impl ToolOutput {
    pub fn content(self) -> Value {
        let mut text = json!({"type":"text"});
        text["text"] = self.data.to_string().into();
        let mut blocks = vec![text];
        if let Some(bytes) = self.png {
            let mut image = json!({"type":"image","mimeType":"image/png"});
            image["data"] = base64::encode(&bytes).into();
            blocks.push(image);
        }
        let mut result = Value::Object(Default::default());
        result["content"] = Value::Array(blocks);
        result
    }
}

struct Args<'a>(&'a Value);
impl Args<'_> {
    fn get<T: DeserializeOwned>(&self, k: &str) -> Result<T, ToolError> {
        serde_json::from_value(self.0[k].clone())
            .map_err(|e| ToolError::invalid(format!("{k}: {e}")))
    }
    fn name(&self) -> Option<&str> {
        self.0["operator_name"].as_str()
    }
    fn unit(&self) -> Result<UnitTarget, ToolError> {
        match self.name() {
            Some(n) => Ok(UnitTarget::Name(n.into())),
            None => Ok(UnitTarget::Tile(self.get("tile")?)),
        }
    }
    fn battle(&self, tool: &str) -> Result<BattleAction, ToolError> {
        Ok(match tool {
            "squad_bind_slot" => {
                BattleAction::Bind(self.get("slot_index")?, self.get("operator_name")?)
            }
            "battle_set_paused" => BattleAction::Pause(self.get("paused")?),
            "battle_advance" => match self.0["delta_frames"].as_u64() {
                Some(n) => BattleAction::Delta(n),
                None => BattleAction::Advance(self.get("to_frame")?),
            },
            "battle_deploy" => BattleAction::Deploy(
                match self.name() {
                    Some(n) => DeployTarget::Name(n.into()),
                    None => DeployTarget::Slot(self.get("slot_index")?),
                },
                self.get("tile")?,
                self.get("direction")?,
            ),
            "battle_skill" => BattleAction::Skill(self.unit()?),
            "battle_retreat" => BattleAction::Retreat(self.unit()?),
            "battle_toggle_speed" => BattleAction::ToggleSpeed,
            "stage_restart" => BattleAction::Restart {
                wait_start_pause: self.0["wait_start_pause"].as_bool().unwrap_or(true),
                cn_1_7_practice: self.0["cn_1_7_practice"].as_bool().unwrap_or(false),
            },
            _ => return Err(ToolError::invalid("unknown battle action")),
        })
    }
}

fn map_info(id: &str, map: &StageMap) -> Value {
    let mut groups =
        json!({"ground":[],"high":[],"door_red":[],"door_blue":[],"device":[],"forbidden":[]});
    for (pos, kind) in &map.tiles {
        let group = match kind {
            TileKind::Ground => "ground",
            TileKind::High => "high",
            TileKind::DoorRed => "door_red",
            TileKind::DoorBlue => "door_blue",
            TileKind::Device => "device",
            TileKind::Forbidden => "forbidden",
        };
        groups[group].as_array_mut().unwrap().push(json!(pos));
    }
    json!({"stage_id":id,"width":map.width,"height":map.height,"tiles":groups})
}

impl<S: SessionHandle + ?Sized, F: SessionFactory<S>> Server<F, S> {
    fn session(&mut self) -> Result<&mut S, ToolError> {
        self.live
            .as_mut()
            .map(|s| s.attachment.session.as_mut())
            .ok_or_else(|| {
                ToolError::new(
                    "NotAttached",
                    "no session attached",
                    "Call session_attach first.",
                )
            })
    }
    pub(super) fn read_only(&self) -> bool {
        self.options.read_only || self.live.as_ref().is_some_and(|s| s.read_only)
    }
    fn status(&mut self) -> Value {
        let read_only = self.read_only();
        let mut info = json!({"attached":false,"read_only":read_only,"dry_run":self.options.dry_run,"aborted":false,"state_rev":null,"recorded_actions":0,"clock":null});
        if let Some(live) = &mut self.live {
            let session = &mut live.attachment.session;
            info["attached"] = true.into();
            info["aborted"] = session.abort_signal().is_aborted().into();
            info["clock"] = match session.state() {
                Ok(s) => json!({"available":true,"sample":s.sample}),
                Err(e) => json!({"available":false,"error":e.to_string()}),
            };
            info["state_rev"] = session.state_rev().into();
            info["recorded_actions"] = session.trace().entries.len().into();
            info["stage_id"] = json!(session.map_opt().map(|_| &session.trace().stage_name));
        }
        info
    }

    fn attach(&mut self, args: &Value) -> Result<Value, ToolError> {
        let mut opts: AttachOptions =
            serde_json::from_value(args.clone()).map_err(|e| ToolError::invalid(e.to_string()))?;
        opts.data_dir = opts.data_dir.or_else(|| self.options.data_dir.clone());
        opts.read_only |= self.options.read_only;
        let mut attachment = self.factory.attach(&opts).map_err(|e| {
            ToolError::new(
                "AttachFailed",
                e.to_string(),
                "Check the game window, PID, region and MAA resource directory.",
            )
        })?;
        let state = attachment.session.state()?;
        let info = json!({"attached":true,"stage_id":args["stage_id"],"state_rev":state.state_rev,"read_only":opts.read_only,"dry_run":self.options.dry_run,"info":attachment.info});
        {
            let mut interrupt = self.interrupt.lock().unwrap();
            interrupt.attach(attachment.session.abort_signal());
            if self.hud.enabled() {
                self.hud.emit(HudEvent::Attached {
                    pid: attachment.info["pid"]
                        .as_u64()
                        .and_then(|p| p.try_into().ok())
                        .or(opts.pid),
                    hwnd: attachment.info["hwnd"]
                        .as_i64()
                        .and_then(|h| h.try_into().ok()),
                    stage_id: (!opts.stage_id.is_empty()).then(|| hud::compact(&opts.stage_id)),
                    read_only: opts.read_only,
                    state_rev: state.state_rev,
                });
                if interrupt.pending > 0 {
                    self.hud.emit(HudEvent::Aborted {
                        reason: interrupt.abort_reason.clone(),
                    });
                }
                self.hud.emit(HudEvent::Snapshot {
                    state_rev: Some(state.state_rev),
                    frame: Some(state.sample.elapsed_frames),
                    battle_state: Some(state.sample.battle_state.as_str().into()),
                });
            }
        }
        self.live = Some(LiveSession {
            attachment,
            read_only: opts.read_only,
            data_dir: opts.data_dir,
        });
        Ok(info)
    }

    fn load_map(&mut self, id: &str) -> Result<StageMap, ToolError> {
        if let Some(live) = &self.live
            && id == live.attachment.session.trace().stage_name
            && let Some(map) = live.attachment.session.map_opt()
        {
            return Ok(map.clone());
        }
        let dir = self
            .live
            .as_ref()
            .and_then(|s| s.data_dir.as_deref())
            .or(self.options.data_dir.as_deref());
        Ok(self.factory.stage_map(id, dir)?)
    }
    fn stage_info(&mut self, id: Option<&str>) -> Result<Value, ToolError> {
        if let Some(id) = id {
            return Ok(map_info(id, &self.load_map(id)?));
        }
        let s = self.session()?;
        let map = s.map_opt().ok_or_else(|| {
            ToolError::new(
                "NoStageLoaded",
                "no stage loaded",
                "Call session_set_stage first.",
            )
        })?;
        Ok(map_info(&s.trace().stage_name, map))
    }
    pub(crate) fn resource(&mut self, uri: &str) -> Result<Value, ToolError> {
        match uri {
            "arknights://session/state" => Ok(json!(self.session()?.state()?)),
            "arknights://session/trace" => Ok(json!(self.session()?.trace())),
            "arknights://stage/map" => self.stage_info(None),
            _ => Err(ToolError::new(
                "UnknownResource",
                format!("unknown resource {uri}"),
                "Use resources/list.",
            )),
        }
    }
    pub(crate) fn call(&mut self, name: &str, args: &Value) -> Result<ToolOutput, ToolError> {
        let tool = catalog::lookup(name)?;
        tool.validate(args)?;
        let a = Args(args);
        let dry = self.options.dry_run || args["dry_run"].as_bool() == Some(true);
        let permitted = tool.read_only_hint
            || match name {
                "session_attach" | "session_abort" => true,
                "plan_replay" => dry,
                "observe_screen" => args.get("save_path").is_none(),
                "trace_export_plan" => args.get("output_path").is_none(),
                _ => false,
            };
        if self.read_only() && !permitted {
            return Err(ToolError::new(
                "ReadOnly",
                format!("{name} is disabled in read-only mode"),
                "Use observation tools or preview the replay with dry_run.",
            ));
        }
        let data = match name {
            "session_attach" => self.attach(args)?,
            "session_status" => self.status(),
            "session_set_stage" => {
                self.session()?;
                let id: String = a.get("stage_id")?;
                let dir: Option<PathBuf> = a.get("data_dir")?;
                let live = self.live.as_mut().unwrap();
                let stage = self
                    .factory
                    .stage_data(&id, dir.as_deref().or(live.data_dir.as_deref()))?;
                let (width, height) = (stage.map.width, stage.map.height);
                live.attachment.session.set_stage(id.clone(), stage)?;
                if self.hud.enabled() {
                    self.hud.emit(HudEvent::StageChanged {
                        stage_id: hud::compact(&id),
                        state_rev: live.attachment.session.state_rev(),
                    });
                }
                if dir.is_some() {
                    live.data_dir = dir;
                }
                json!({"stage_id":id,"stage_width":width,"stage_height":height,"state_rev":live.attachment.session.state_rev()})
            }
            "ui_click" => {
                let coords = if args["coords"] == "pixels" {
                    let [x, y]: [i32; 2] = a.get("point")?;
                    ClickCoords::Pixels(x, y)
                } else {
                    let [x, y] = a.get("point")?;
                    ClickCoords::Normalized(x, y)
                };
                let mut opts = UiClickOptions::new(coords);
                if let Some(ms) = args["settle_ms"].as_u64() {
                    opts.settle_ms = ms;
                }
                opts.allow_in_battle = args["allow_in_battle"] == true;
                json!(
                    self.session()?
                        .ui_click(opts, a.get("expected_rev")?, dry)?
                )
            }
            "stage_enter" => {
                let mut config = EnterConfig::default();
                if let Some(button) = a.get("start_button")? {
                    config.start_button = button;
                }
                if let Some(ms) = args["timeout_ms"].as_u64() {
                    config.timeout = std::time::Duration::from_millis(ms);
                }
                config.pause_on_start = args["pause_on_start"].as_bool().unwrap_or(true);
                json!(
                    self.session()?
                        .stage_enter(&config, a.get("expected_rev")?, dry)?
                )
            }
            "session_abort" => {
                self.session()?.abort_signal().abort();
                json!({"aborted":true})
            }
            "observe_state" => json!(self.session()?.state()?),
            "observe_screen" => {
                let overlay = match args["overlay"].as_str() {
                    Some("none") => OverlayMode::None,
                    Some("ui_grid") => OverlayMode::UiGrid,
                    Some("full") => OverlayMode::Full,
                    _ => OverlayMode::TileGrid,
                };
                let mode = if args["view_mode"] == "deploy_side" {
                    ViewMode::DeploySide
                } else {
                    ViewMode::Normal
                };
                let (state, bytes) = self.session()?.screen_mode(
                    mode,
                    overlay,
                    a.get::<Option<u32>>("max_width")?.unwrap_or(1280),
                )?;
                let mut data = json!(state);
                if let Some(path) = args["save_path"].as_str() {
                    if !dry {
                        fs::write(path, &bytes)?;
                        data["saved_path"] = path.into();
                    }
                    data["saved"] = (!dry).into();
                }
                return Ok(ToolOutput {
                    data,
                    png: (args["include_image"] != false).then_some(bytes),
                });
            }
            "stage_map_info" => self.stage_info(args["stage_id"].as_str())?,
            "trace_export_plan" => {
                let s = self.session()?;
                let doc = distill_trace_to_plan(
                    s.trace(),
                    DistillOptions {
                        title: a.get("title")?,
                        include_asserts: args["include_asserts"].as_bool().unwrap_or(false),
                    },
                );
                let lint = compile(&doc, s.map_opt());
                if !dry && let Some(path) = args["output_path"].as_str() {
                    fs::write(
                        path,
                        arknights_plan::to_json(&doc).map_err(io::Error::other)?,
                    )?;
                }
                json!({"plan":doc,"valid":lint.plan.is_some(),"diagnostics":lint.diagnostics, "written":!dry && args.get("output_path").is_some()})
            }
            "plan_validate" | "plan_replay" => self.plan(name, args, dry)?,
            _ => json!(
                self.session()?
                    .action(a.battle(name)?, a.get("expected_rev")?, dry)?
            ),
        };
        Ok(data.into())
    }
    fn plan(&mut self, name: &str, args: &Value, dry: bool) -> Result<Value, ToolError> {
        let parsed: Result<PlanDocument, _> = if let Some(path) = args["plan_path"].as_str() {
            arknights_plan::parse_json(&fs::read_to_string(path)?)
        } else if let Some(text) = args["plan_json"].as_str() {
            arknights_plan::parse_json(text)
        } else {
            serde_json::from_value(args["plan_json"].clone())
        };
        let doc = match parsed {
            Ok(doc) => doc,
            Err(e) if name == "plan_validate" => {
                let diagnostic = json!({
                    "severity":"Error", "code":"E_PARSE", "message":e.to_string(),
                    "hint":"Check the plan JSON and field types."
                });
                return Ok(json!({"valid":false, "diagnostics":[diagnostic]}));
            }
            Err(e) => {
                return Err(ToolError::new(
                    "PlanInvalid",
                    e.to_string(),
                    "Run plan_validate.",
                ));
            }
        };
        let requested = args["stage_id"]
            .as_str()
            .map(|id| self.load_map(id))
            .transpose()?;
        let attached = self.live.as_ref().map(|s| &s.attachment.session);
        let map = requested.as_ref().or_else(|| {
            attached
                .filter(|s| Some(s.trace().stage_name.as_str()) == doc.stage_name.as_deref())
                .and_then(|s| s.map_opt())
        });
        let lint = compile(&doc, map);
        if name == "plan_validate" {
            return Ok(json!({"valid":lint.plan.is_some(),"diagnostics":lint.diagnostics}));
        }
        let a = Args(args);
        let plan = lint.plan.ok_or_else(|| {
            ToolError::new(
                "PlanInvalid",
                "plan failed compilation",
                "Correct the reported diagnostics.",
            )
            .with("diagnostics", json!(lint.diagnostics))
        })?;
        let report = self.session()?.replay(
            &plan,
            ReplayOptions {
                start_from_frame: a.get("start_from_frame")?,
                allow_frame_drift: args["allow_frame_drift"].as_bool().unwrap_or(false),
                failure_screenshot_dir: if dry {
                    None
                } else {
                    a.get::<Option<PathBuf>>("failure_screenshot_dir")?
                },
                dry_run: dry,
            },
        )?;
        if matches!(report.outcome, Outcome::Failed | Outcome::Aborted) {
            let message = report
                .failure_context
                .as_ref()
                .and_then(|c| c.snapshot["error"].as_str())
                .unwrap_or("replay stopped");
            let code = if matches!(report.outcome, Outcome::Aborted) {
                "Aborted"
            } else {
                "ReplayFailed"
            };
            return Err(ToolError::new(
                code,
                message,
                "Inspect the failure context and current observation.",
            )
            .with("report", json!(report)));
        }
        Ok(json!(report))
    }
}
