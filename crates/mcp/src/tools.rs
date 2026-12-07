use crate::{base64, catalog, profile, *};
use arknights_observe::{
    intel::{IntelProvider, OperatorIntelOptions, SearchKind, StageIntelOptions},
    overlay::{OverlayMode, UnitOverlay},
    projection::ViewMode,
    vision::{Binding, SlotState},
};
use arknights_plan::{
    Direction, DistillOptions, GridPos, Outcome, PlanDocument, StageMap, TileKind, compile,
    distill_trace_to_plan,
};
use arknights_runtime::{
    ClickCoords, DeployTarget, DeploymentMeta, EnterConfig, ReplayOptions, StateSnapshot,
    UiClickOptions, UnitTarget, barrier::ensure_paused_barrier,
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
        self.intel = None;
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
    fn with_intel<T>(
        &mut self,
        gamedata_override: Option<&PathBuf>,
        data_override: Option<&PathBuf>,
        f: impl FnOnce(&mut IntelProvider) -> io::Result<T>,
    ) -> Result<T, ToolError> {
        let default_gd = self.options.gamedata_dir.as_deref();
        let default_data = self
            .live
            .as_ref()
            .and_then(|s| s.data_dir.as_deref())
            .or(self.options.data_dir.as_deref());
        let res = if gamedata_override.is_some() || data_override.is_some() {
            let mut provider = IntelProvider::discover(
                gamedata_override.map(PathBuf::as_path).or(default_gd),
                data_override.map(PathBuf::as_path).or(default_data),
            );
            f(&mut provider)
        } else {
            let provider = self
                .intel
                .get_or_insert_with(|| IntelProvider::discover(default_gd, default_data));
            f(provider)
        };
        res.map_err(|e| {
            let code = if e.kind() == io::ErrorKind::NotFound {
                "IntelNotFound"
            } else {
                "IntelError"
            };
            ToolError::new(
                code,
                e.to_string(),
                "Check the query, run `arknights-mcp sync-intel`, or configure --gamedata-dir / ARKNIGHTS_GAMEDATA_DIR.",
            )
        })
    }

    fn intel_stage_id(&mut self, args: &Value) -> Result<String, ToolError> {
        Ok(match args["stage_id"].as_str() {
            Some(id) => id.to_owned(),
            None => {
                let s = self.session()?;
                if s.map_opt().is_none() {
                    return Err(ToolError::new(
                        "NoStageLoaded",
                        "no stage loaded",
                        "Pass stage_id or call session_set_stage first.",
                    ));
                }
                s.trace().stage_name.clone()
            }
        })
    }
    fn stage_intel_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let stage_id = self.intel_stage_id(args)?;
        let a = Args(args);
        let summary = args["detail"] == "summary";
        let route_index: Option<usize> = a.get("route_index")?;
        let wave_index: Option<usize> = a.get("wave_index")?;
        let waves = args["include_waves"]
            .as_bool()
            .unwrap_or(!summary || wave_index.is_some());
        let routes = args["include_routes"]
            .as_bool()
            .unwrap_or(!summary || route_index.is_some());
        let opts = StageIntelOptions {
            include_terrain: args["include_terrain"] == true,
            include_waves: waves || summary,
            include_routes: routes || summary,
        };
        let gd: Option<PathBuf> = a.get("gamedata_dir")?;
        let dd: Option<PathBuf> = a.get("data_dir")?;
        if route_index.is_some() && !routes {
            return Err(ToolError::invalid("route_index requires include_routes"));
        }
        if wave_index.is_some() && !waves {
            return Err(ToolError::invalid("wave_index requires include_waves"));
        }
        let mut intel =
            self.with_intel(gd.as_ref(), dd.as_ref(), |p| p.stage_intel(&stage_id, opts))?;
        let mut result = serde_json::Map::new();
        if summary && intel.detail_level == "full" {
            use std::collections::BTreeSet;
            let all_waves = intel.waves.as_deref().unwrap_or_default();
            let all_routes = intel.routes.as_deref().unwrap_or_default();
            let summaries: Vec<_> = all_waves.iter().map(|w| json!({
                "wave_index":w.wave_index, "spawn_count":w.spawns.iter().map(|s|s.count).sum::<i32>(),
                "start_time_sec":w.start_time_sec, "end_time_sec":w.end_time_sec,
                "start_frame_30fps":(w.start_time_sec*30.0).round() as u64,
                "enemy_ids":w.spawns.iter().map(|s|&s.enemy_id).collect::<BTreeSet<_>>(),
                "route_indices":w.spawns.iter().map(|s|s.route_index).collect::<BTreeSet<_>>(),
                "non_spawn_events":w.actions.iter().map(|a|a.count).sum::<i32>()
            })).collect();
            let active_indices: BTreeSet<usize> = all_waves
                .iter()
                .flat_map(|w| {
                    w.spawns
                        .iter()
                        .filter_map(|s| usize::try_from(s.route_index).ok())
                })
                .collect();
            let active_routes: Vec<_> = all_routes
                .iter()
                .filter(|r| active_indices.contains(&r.route_index))
                .collect();
            result.insert("wave_summaries".into(), json!(summaries));
            result.insert(
                "route_summary".into(),
                json!({
                    "total_routes": all_routes.len(),
                    "active_route_count": active_routes.len(),
                    "start_tiles": active_routes.iter().filter_map(|r| r.start).collect::<BTreeSet<_>>(),
                    "end_tiles": active_routes.iter().filter_map(|r| r.end).collect::<BTreeSet<_>>()
                }),
            );
            if intel.predefines.is_empty() {
                result.insert("predefines".into(), json!([]));
            }
            intel.detail_level = "summary";
        }
        if !waves {
            intel.waves = None;
        }
        if !routes {
            intel.routes = None;
        }
        if let Some(index) = route_index {
            let route = intel
                .routes
                .take()
                .unwrap_or_default()
                .into_iter()
                .find(|r| r.route_index == index)
                .ok_or_else(|| {
                    ToolError::invalid(format!("route {index} unavailable for {stage_id}"))
                })?;
            intel.routes = Some(vec![route]);
        }
        if let Some(index) = wave_index {
            let waves = intel
                .waves
                .as_mut()
                .filter(|w| index < w.len())
                .ok_or_else(|| {
                    ToolError::invalid(format!("wave {index} unavailable for {stage_id}"))
                })?;
            waves.retain(|w| w.wave_index == index);
        }
        let enemies = std::mem::take(&mut intel.enemies);
        let Value::Object(fields) = json!(intel) else {
            unreachable!()
        };
        result.extend(fields);
        if args["include_enemies"] == false {
            result.remove("enemies");
        } else if summary {
            result.insert(
                "enemy_stat_fields".into(),
                json!(["max_hp", "atk", "def", "magic_resistance"]),
            );
            let rows = enemies
                .iter()
                .map(|e| {
                    let mut row = json!({
                        "id":e.id, "name":e.name, "level":e.level, "level_type":e.level_type,
                        "apply_way":e.apply_way, "motion":e.motion, "count":e.count,
                        "stats":[e.stats.max_hp,e.stats.atk,e.stats.def,e.stats.magic_resistance]
                    });
                    if e.conditional_count > 0 {
                        row["conditional_count"] = json!(e.conditional_count);
                    }
                    if !e.mechanic_tags.is_empty() {
                        row["mechanic_tags"] = json!(e.mechanic_tags);
                    }
                    row
                })
                .collect();
            result.insert("enemies".into(), Value::Array(rows));
        } else {
            result.insert("enemies".into(), json!(enemies));
        }
        Ok(Value::Object(result))
    }

    fn state_summary(
        state: &StateSnapshot,
        meta: &std::collections::BTreeMap<String, DeploymentMeta>,
    ) -> (Value, Value) {
        let can_step = ensure_paused_barrier(&state.sample, None).is_ok();
        let occupied_slots = state
            .slots
            .iter()
            .filter(|s| s.state == SlotState::Occupied)
            .count();
        let bound_slots = state
            .slots
            .iter()
            .filter(|s| matches!(s.binding, Binding::Bound { .. }))
            .count();
        let mut details = serde_json::Map::new();
        for (name, &pos) in &state.deployed {
            if let Some(m) = meta.get(name) {
                details.insert(
                    name.clone(),
                    json!({
                        "tile": m.tile,
                        "direction": m.direction,
                        "deployed_frame": m.deployed_frame,
                        "on_field_frames": state.sample.elapsed_frames.saturating_sub(m.deployed_frame),
                        "source": m.source
                    }),
                );
            } else {
                details.insert(name.clone(), json!({"tile": pos}));
            }
        }
        let elapsed_sec = ((state.sample.elapsed_frames as f64 / 30.0) * 100.0).round() / 100.0;
        let summary = json!({
            "can_step_frames": can_step,
            "battle_state": state.sample.battle_state.as_str(),
            "elapsed_frames": state.sample.elapsed_frames,
            "elapsed_sec": elapsed_sec,
            "cursor_blocked": state.sample.cursor_blocked,
            "deployed_count": state.deployed.len(),
            "occupied_slot_count": occupied_slots,
            "bound_slot_count": bound_slots
        });
        (summary, Value::Object(details))
    }

    fn format_state_response(
        state: &StateSnapshot,
        meta: &std::collections::BTreeMap<String, DeploymentMeta>,
        compact: bool,
        since_rev: Option<u64>,
    ) -> Value {
        let (summary, deployed_details) = Self::state_summary(state, meta);
        if since_rev == Some(state.state_rev) {
            return json!({
                "unchanged": true,
                "state_rev": state.state_rev,
                "frame_id": state.sample.frame_id,
                "summary": summary
            });
        }
        if compact {
            let slots: Vec<Value> = state
                .slots
                .iter()
                .map(|s| {
                    let mut row = json!({"index": s.index, "state": s.state});
                    if let Binding::Bound { name, .. } = &s.binding {
                        row["operator_name"] = json!(name);
                    }
                    row
                })
                .collect();
            return json!({
                "state_rev": state.state_rev,
                "frame_id": state.sample.frame_id,
                "elapsed_frames": state.sample.elapsed_frames,
                "battle_state": state.sample.battle_state.as_str(),
                "cursor_blocked": state.sample.cursor_blocked,
                "summary": summary,
                "deployed_details": deployed_details,
                "slots": slots
            });
        }
        let mut data = json!(state);
        data["summary"] = summary;
        data["deployed_details"] = deployed_details;
        data
    }

    fn profile_investment(
        &self,
        operator: &str,
        use_profile: bool,
    ) -> Result<Option<profile::OperatorInvestment>, ToolError> {
        if !use_profile {
            return Ok(None);
        }
        let (prof, _) = self.profile.load().map_err(|e| {
            ToolError::new(
                "ProfileError",
                e.to_string(),
                "Check --profile or ARKNIGHTS_PROFILE JSON syntax and schema_version.",
            )
        })?;
        Ok(prof.operators.get(operator).cloned().or_else(|| {
            let needle = operator.trim();
            prof.operators
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(needle))
                .map(|(_, v)| v.clone())
        }))
    }

    fn build_unit_overlays(
        &mut self,
        show_ranges: bool,
        preview: Option<&Value>,
    ) -> Result<(Vec<UnitOverlay>, Vec<String>), ToolError> {
        if !show_ranges && preview.is_none() {
            return Ok((Vec::new(), Vec::new()));
        }
        let (width, height, deployed_meta) = {
            let s = self.session()?;
            let map = s.map_opt().ok_or_else(|| {
                ToolError::new(
                    "NoStageLoaded",
                    "range overlay requires a loaded stage",
                    "Call session_set_stage first.",
                )
            })?;
            (map.width, map.height, s.deployed_meta())
        };
        let mut overlays = Vec::new();
        let mut skipped = Vec::new();

        if show_ranges {
            for (name, meta) in deployed_meta {
                if name.starts_with("slot[") || meta.direction == Direction::None {
                    skipped.push(name);
                    continue;
                }
                let opts = self
                    .profile_investment(&name, true)
                    .ok()
                    .flatten()
                    .map(|p| OperatorIntelOptions {
                        elite: p.elite,
                        level: p.level,
                        skill_level: p.skill_level,
                    })
                    .unwrap_or_default();
                let range = self
                    .with_intel(None, None, |p| p.operator_intel(&name, opts))
                    .ok()
                    .and_then(|op| op.attack_range_right);
                let Some(offsets) = range else {
                    skipped.push(name);
                    continue;
                };
                let covered_tiles = crate::coverage::rotate_and_clip(
                    &offsets,
                    meta.tile,
                    meta.direction,
                    width,
                    height,
                );
                overlays.push(UnitOverlay {
                    label: name,
                    tile: meta.tile,
                    direction: meta.direction,
                    covered_tiles,
                    is_preview: false,
                });
            }
        }

        if let Some(p) = preview {
            let op_name = p["operator_name"].as_str().unwrap();
            let [x, y]: [i32; 2] = serde_json::from_value(p["tile"].clone())
                .map_err(|e| ToolError::invalid(format!("preview_deploy.tile: {e}")))?;
            if !(0..width).contains(&x) || !(0..height).contains(&y) {
                return Err(ToolError::invalid(format!(
                    "preview_deploy.tile [{x},{y}] is outside stage bounds {width}x{height}"
                )));
            }
            let dir: Direction = serde_json::from_value(p["direction"].clone())
                .map_err(|e| ToolError::invalid(format!("preview_deploy.direction: {e}")))?;
            let skill_index = p["skill_index"].as_u64().map(|n| n as usize);
            let prof = self.profile_investment(op_name, true).ok().flatten();
            let opts = prof
                .as_ref()
                .map(|p| OperatorIntelOptions {
                    elite: p.elite,
                    level: p.level,
                    skill_level: p.skill_level,
                })
                .unwrap_or_default();
            let op = self.with_intel(None, None, |prov| prov.operator_intel(op_name, opts))?;
            let offsets = if let Some(si) = skill_index {
                op.skills
                    .iter()
                    .find(|s| s.index == si)
                    .ok_or_else(|| {
                        ToolError::invalid(format!("skill {si} unavailable for {}", op.name))
                    })?
                    .range_right
                    .as_ref()
                    .or(op.attack_range_right.as_ref())
            } else {
                op.attack_range_right.as_ref()
            }
            .ok_or_else(|| {
                ToolError::new(
                    "IntelNotFound",
                    format!("attack range unavailable for {op_name}"),
                    "Configure --gamedata-dir or run `arknights-mcp sync-intel`.",
                )
            })?;
            let tile = GridPos { x, y };
            let covered_tiles = crate::coverage::rotate_and_clip(offsets, tile, dir, width, height);
            let label = match skill_index {
                Some(si) => format!("P:S{si}"),
                None => "PREVIEW".into(),
            };
            overlays.push(UnitOverlay {
                label,
                tile,
                direction: dir,
                covered_tiles,
                is_preview: true,
            });
        }
        Ok((overlays, skipped))
    }

    pub(crate) fn resource(&mut self, uri: &str) -> Result<Value, ToolError> {
        match uri {
            "arknights://session/state" => Ok(json!(self.session()?.state()?)),
            "arknights://session/trace" => Ok(json!(self.session()?.trace())),
            "arknights://stage/map" => self.stage_info(None),
            "arknights://stage/intel" => self.stage_intel_tool(&json!({})),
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
                    self.intel = None;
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
            "observe_state" => {
                let s = self.session()?;
                let state = s.state()?;
                let meta = s.deployed_meta();
                Self::format_state_response(
                    &state,
                    &meta,
                    args["detail"] == "compact",
                    args["since_rev"].as_u64(),
                )
            }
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
                let show_ranges = args["show_ranges"] == true;
                let preview = args.get("preview_deploy");
                let (units, skipped) = self.build_unit_overlays(show_ranges, preview)?;
                let (state, bytes, meta) = {
                    let s = self.session()?;
                    let (state, bytes) = s.screen_with_units(
                        mode,
                        overlay,
                        a.get::<Option<u32>>("max_width")?.unwrap_or(1280),
                        &units,
                    )?;
                    let meta = s.deployed_meta();
                    (state, bytes, meta)
                };
                let mut data = Self::format_state_response(&state, &meta, false, None);
                if show_ranges || preview.is_some() {
                    data["range_overlays_drawn"] = json!(units.len());
                    if !skipped.is_empty() {
                        data["range_overlays_skipped"] = json!(skipped);
                    }
                }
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
            "intel_stage" => self.stage_intel_tool(args)?,
            "intel_coverage" => {
                let stage_id = self.intel_stage_id(args)?;
                let operator = args["operator"].as_str().unwrap();
                let tile: Option<[i32; 2]> = a.get("tile")?;
                let direction = args["direction"].as_str();
                if tile.is_some() != direction.is_some() {
                    return Err(ToolError::invalid("supply tile and direction together"));
                }
                let gd: Option<PathBuf> = a.get("gamedata_dir")?;
                let dd: Option<PathBuf> = a.get("data_dir")?;
                let prof = self.profile_investment(operator, args["use_profile"] == true)?;
                let opts = OperatorIntelOptions {
                    elite: a
                        .get::<Option<u8>>("elite")?
                        .or(prof.as_ref().and_then(|p| p.elite)),
                    level: a
                        .get::<Option<u32>>("level")?
                        .or(prof.as_ref().and_then(|p| p.level)),
                    skill_level: a
                        .get::<Option<u8>>("skill_level")?
                        .or(prof.as_ref().and_then(|p| p.skill_level)),
                };
                let skill_index = a
                    .get::<Option<usize>>("skill_index")?
                    .or(prof.as_ref().and_then(|p| p.skill_index));
                let (stage, op) = self.with_intel(gd.as_ref(), dd.as_ref(), |p| {
                    Ok((
                        p.stage_intel(
                            &stage_id,
                            StageIntelOptions {
                                include_terrain: true,
                                ..Default::default()
                            },
                        )?,
                        p.operator_intel(operator, opts)?,
                    ))
                })?;
                crate::coverage::evaluate(
                    &stage,
                    &op,
                    tile,
                    direction,
                    skill_index,
                    args["top_k"].as_u64().unwrap_or(5) as usize,
                )?
            }
            "intel_operator" => {
                let query: String = a.get("operator")?;
                let prof = self.profile_investment(&query, args["use_profile"] == true)?;
                let opts = OperatorIntelOptions {
                    elite: a
                        .get::<Option<u8>>("elite")?
                        .or(prof.as_ref().and_then(|p| p.elite)),
                    level: a
                        .get::<Option<u32>>("level")?
                        .or(prof.as_ref().and_then(|p| p.level)),
                    skill_level: a
                        .get::<Option<u8>>("skill_level")?
                        .or(prof.as_ref().and_then(|p| p.skill_level)),
                };
                let gd: Option<PathBuf> = a.get("gamedata_dir")?;
                let dd: Option<PathBuf> = a.get("data_dir")?;
                json!(self.with_intel(gd.as_ref(), dd.as_ref(), |p| {
                    p.operator_intel(&query, opts)
                })?)
            }
            "squad_bind_batch" => {
                let list: Vec<(usize, String)> =
                    if let Some(squad_name) = args["squad_name"].as_str() {
                        let (prof, _) = self.profile.load().map_err(|e| {
                            ToolError::new(
                                "ProfileError",
                                e.to_string(),
                                "Check --profile or ARKNIGHTS_PROFILE.",
                            )
                        })?;
                        let slots = prof.squads.get(squad_name).ok_or_else(|| {
                            ToolError::new(
                                "ProfileNotFound",
                                format!("squad {squad_name:?} not found in profile"),
                                "Use squad_profile_get or squad_profile_update first.",
                            )
                        })?;
                        slots
                            .iter()
                            .map(|b| (b.slot_index, b.operator_name.clone()))
                            .collect()
                    } else {
                        let bindings: Vec<profile::SquadSlotBinding> = a.get("bindings")?;
                        bindings
                            .into_iter()
                            .map(|b| (b.slot_index, b.operator_name))
                            .collect()
                    };
                json!(self.session()?.action(
                    BattleAction::BindBatch(list),
                    a.get("expected_rev")?,
                    dry
                )?)
            }
            "squad_profile_get" => {
                let (prof, exists) = self.profile.load().map_err(|e| {
                    ToolError::new(
                        "ProfileError",
                        e.to_string(),
                        "Check --profile or ARKNIGHTS_PROFILE.",
                    )
                })?;
                let path = self.profile.path().map(|p| p.display().to_string());
                if let Some(squad_name) = args["squad_name"].as_str() {
                    let slots = prof.squads.get(squad_name).ok_or_else(|| {
                        ToolError::new(
                            "ProfileNotFound",
                            format!("squad {squad_name:?} not found in profile"),
                            "Use squad_profile_get({}) to list available squads.",
                        )
                    })?;
                    json!({"exists": exists, "path": path, "squad_name": squad_name, "bindings": slots})
                } else if let Some(operator) = args["operator"].as_str() {
                    let inv = prof.operators.get(operator).ok_or_else(|| {
                        ToolError::new(
                            "ProfileNotFound",
                            format!("operator {operator:?} not found in profile"),
                            "Use squad_profile_get({}) to list saved operators.",
                        )
                    })?;
                    json!({"exists": exists, "path": path, "operator": operator, "investment": inv})
                } else {
                    json!({"exists": exists, "path": path, "profile": prof})
                }
            }
            "squad_profile_update" => {
                let patch: profile::ProfileUpdate = serde_json::from_value(args.clone())
                    .map_err(|e| ToolError::invalid(e.to_string()))?;
                let updated = self.profile.update(patch, dry).map_err(|e| {
                    if e.kind() == io::ErrorKind::InvalidInput {
                        ToolError::invalid(e.to_string())
                    } else {
                        ToolError::new(
                            "ProfileError",
                            e.to_string(),
                            "Check --profile path permissions and JSON validity.",
                        )
                    }
                })?;
                json!({
                    "dry_run": dry,
                    "written": !dry,
                    "path": self.profile.path().map(|p| p.display().to_string()),
                    "profile": updated
                })
            }
            "intel_enemy" => {
                let query: String = a.get("enemy")?;
                let level = args["level"].as_i64().unwrap_or(0) as i32;
                let gd: Option<PathBuf> = a.get("gamedata_dir")?;
                let dd: Option<PathBuf> = a.get("data_dir")?;
                json!(self.with_intel(gd.as_ref(), dd.as_ref(), |p| p.enemy_intel(&query, level))?)
            }
            "intel_search" => {
                let query: String = a.get("query")?;
                let kind: SearchKind = a.get::<Option<SearchKind>>("kind")?.unwrap_or_default();
                let limit = args["limit"].as_u64().unwrap_or(10) as usize;
                let gd: Option<PathBuf> = a.get("gamedata_dir")?;
                let dd: Option<PathBuf> = a.get("data_dir")?;
                json!(self.with_intel(gd.as_ref(), dd.as_ref(), |p| {
                    p.search(&query, kind, limit)
                })?)
            }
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
