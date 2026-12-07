use crate::ToolError;
use serde_json::{Value, json};

pub(crate) struct Tool {
    pub name: &'static str,
    description: &'static str,
    pub read_only_hint: bool,
    required: &'static [&'static str],
    optional: &'static [&'static str],
    exclusive: &'static [&'static str],
}

macro_rules! tool {
    ($name:literal, $desc:literal, $read:literal, $req:expr, $opt:expr, $xor:expr) => {
        Tool {
            name: $name,
            description: $desc,
            read_only_hint: $read,
            required: $req,
            optional: $opt,
            exclusive: $xor,
        }
    };
}

pub(crate) const TOOLS: &[Tool] = &[
    tool!(
        "session_attach",
        "Attach to a visible game window and optionally load a stage. Returns the initial revision.",
        false,
        &[],
        &[
            "stage_id",
            "pid",
            "region",
            "data_dir",
            "cost_recovery_required",
            "ui_scaler",
            "current_frame",
            "slot_count",
            "read_only"
        ],
        &[]
    ),
    tool!(
        "session_status",
        "Inspect attachment, clock, revision, trace count and control flags.",
        true,
        &[],
        &[],
        &[]
    ),
    tool!(
        "session_abort",
        "Interrupt the attached session, including an in-flight action or replay.",
        false,
        &[],
        &["reason"],
        &[]
    ),
    tool!(
        "observe_state",
        "Read one clock sample, field roster, slot bindings, revision and deterministic summary. Supports compact mode and since_rev conditional polling.",
        true,
        &[],
        &["detail", "since_rev"],
        &[]
    ),
    tool!(
        "observe_screen",
        "Read a state snapshot and PNG of the same capture. Optionally overlay deployed/preview operator ranges and facing arrows, or save PNG to disk.",
        false,
        &[],
        &[
            "overlay",
            "view_mode",
            "max_width",
            "save_path",
            "include_image",
            "show_ranges",
            "preview_deploy"
        ],
        &[]
    ),
    tool!(
        "session_set_stage",
        "Load or switch the attached stage map without restarting capture.",
        true,
        &["stage_id"],
        &["data_dir"],
        &[]
    ),
    tool!(
        "ui_click",
        "Click a physical client point and wait for a settled capture.",
        false,
        &["point", "expected_rev"],
        &["coords", "settle_ms", "allow_in_battle", "dry_run"],
        &[]
    ),
    tool!(
        "stage_enter",
        "Start from the squad screen, reset the clock and confirm battle entry.",
        false,
        &["expected_rev"],
        &["start_button", "pause_on_start", "timeout_ms", "dry_run"],
        &[]
    ),
    tool!(
        "stage_map_info",
        "List map dimensions and grid coordinates grouped by terrain.",
        true,
        &[],
        &["stage_id"],
        &[]
    ),
    tool!(
        "intel_stage",
        "Inspect stage metadata, enemy stats, routes and nominal wave times. Clear gates, random branches and combat can change actual timing.",
        true,
        &[],
        &[
            "stage_id",
            "include_waves",
            "wave_index",
            "route_index",
            "detail",
            "include_enemies",
            "include_terrain",
            "include_routes",
            "gamedata_dir",
            "data_dir"
        ],
        &[]
    ),
    tool!(
        "intel_coverage",
        "Rank legal placements by distinct active routes hit at explicit waypoints, or inspect one tile and facing.",
        true,
        &["operator"],
        &[
            "stage_id",
            "tile",
            "direction",
            "elite",
            "level",
            "skill_level",
            "skill_index",
            "use_profile",
            "top_k",
            "gamedata_dir",
            "data_dir"
        ],
        &[]
    ),
    tool!(
        "intel_operator",
        "Inspect operator stats, talents and skills. Range offsets use top-left [x,y]. Rotate Right [dx,dy] to Up [dy,-dx], Down [-dy,dx], Left [-dx,-dy].",
        true,
        &["operator"],
        &[
            "elite",
            "level",
            "skill_level",
            "use_profile",
            "gamedata_dir",
            "data_dir"
        ],
        &[]
    ),
    tool!(
        "intel_enemy",
        "Inspect an enemy's stats, immunities and abilities at a given level.",
        true,
        &["enemy"],
        &["level", "gamedata_dir", "data_dir"],
        &[]
    ),
    tool!(
        "intel_search",
        "Search stages, operators and enemies by ID, code or name.",
        true,
        &["query"],
        &["kind", "limit", "gamedata_dir", "data_dir"],
        &[]
    ),
    tool!(
        "squad_bind_slot",
        "Bind a zero-based deployment slot to an operator.",
        false,
        &["slot_index", "operator_name", "expected_rev"],
        &["dry_run"],
        &[]
    ),
    tool!(
        "squad_bind_batch",
        "Atomically bind multiple zero-based deployment slots in one revision, either explicitly or from a named squad preset.",
        false,
        &["expected_rev"],
        &["dry_run"],
        &["bindings", "squad_name"]
    ),
    tool!(
        "squad_profile_get",
        "Read the player's saved operator investment and named squad preset profile (works offline without attachment).",
        true,
        &[],
        &["squad_name", "operator"],
        &[]
    ),
    tool!(
        "squad_profile_update",
        "Update or delete operator investments and named squad presets in the player profile file.",
        false,
        &[],
        &[
            "operators",
            "squads",
            "delete_operators",
            "delete_squads",
            "dry_run"
        ],
        &[]
    ),
    tool!(
        "battle_set_paused",
        "Pause or resume at the current 1x or 2x speed and confirm.",
        false,
        &["paused", "expected_rev"],
        &["dry_run"],
        &[]
    ),
    tool!(
        "battle_advance",
        "Advance from trusted 1x pause to an exact logical frame.",
        false,
        &["expected_rev"],
        &["dry_run"],
        &["delta_frames", "to_frame"]
    ),
    tool!(
        "battle_deploy",
        "Deploy a card to a logical tile and confirm at the paused frame.",
        false,
        &["tile", "direction", "expected_rev"],
        &["dry_run"],
        &["operator_name", "slot_index"]
    ),
    tool!(
        "battle_skill",
        "Activate a deployed operator or a device at its tile.",
        false,
        &["expected_rev"],
        &["dry_run"],
        &["operator_name", "tile"]
    ),
    tool!(
        "battle_retreat",
        "Retreat the operator occupying the selected tile.",
        false,
        &["expected_rev"],
        &["dry_run"],
        &["operator_name", "tile"]
    ),
    tool!(
        "battle_toggle_speed",
        "Toggle between 1x and 2x and confirm the new battle state.",
        false,
        &["expected_rev"],
        &["dry_run"],
        &[]
    ),
    tool!(
        "stage_restart",
        "Abandon and start the stage again. Confirm departure and optionally wait for 1x pause.",
        false,
        &["expected_rev"],
        &["wait_start_pause", "cn_1_7_practice", "dry_run"],
        &[]
    ),
    tool!(
        "trace_export_plan",
        "Distill confirmed trace actions into a frame_exact plan and lint it. Optionally save JSON.",
        false,
        &[],
        &["title", "output_path", "include_asserts"],
        &[]
    ),
    tool!(
        "plan_validate",
        "Parse and lint a plan offline. An optional stage ID enables tile checks.",
        true,
        &[],
        &["stage_id"],
        &["plan_path", "plan_json"]
    ),
    tool!(
        "plan_replay",
        "Compile and replay a frame_exact plan. Returns a complete per-action replay report.",
        false,
        &[],
        &[
            "start_from_frame",
            "allow_frame_drift",
            "failure_screenshot_dir",
            "dry_run"
        ],
        &["plan_path", "plan_json"]
    ),
];

fn property(tool: &str, key: &str) -> Value {
    match key {
        "pid" => {
            json!({"type":"integer","minimum":1,"maximum":u32::MAX,"description":"Windows game process ID; defaults to the foreground or largest matching client."})
        }
        "region" => {
            json!({"type":"string","enum":["cn","tw","jp","kr","en","global"],"default":"cn"})
        }
        "stage_id" => {
            json!({"type":"string","minLength":1,"description":"MAA stage ID or unambiguous overview key."})
        }
        "data_dir" => {
            json!({"type":"string","minLength":1,"description":"Stage pack or external resource directory. Overrides the server default."})
        }
        "gamedata_dir" => {
            json!({"type":"string","minLength":1,"description":"intel-pack.json.gz file, intel cache dir, or ArknightsGameData directory. Overrides the server default."})
        }
        "operator" => {
            json!({"type":"string","minLength":1,"description":"Operator Chinese name, English appellation or char_id."})
        }
        "enemy" => {
            json!({"type":"string","minLength":1,"description":"Enemy name, handbook index or enemy_id."})
        }
        "query" => {
            json!({"type":"string","minLength":1,"description":"Search keyword for stage ID/code/name, operator or enemy."})
        }
        "kind" => {
            json!({"type":"string","enum":["all","stage","operator","enemy"],"default":"all"})
        }
        "limit" => json!({"type":"integer","minimum":1,"maximum":30,"default":10}),
        "elite" => {
            json!({"type":"integer","minimum":0,"maximum":2,"description":"Elite promotion phase (0..2). Defaults to max elite."})
        }
        "level" => {
            json!({"type":"integer","minimum":0,"maximum":90,"description":"Operator level (1..90) or enemy stat level (0..2)."})
        }
        "skill_level" => {
            json!({"type":"integer","minimum":1,"maximum":10,"default":10,"description":"Skill level (1..7, 8=M1, 9=M2, 10=M3)."})
        }
        "detail" if tool == "observe_state" => {
            json!({"type":"string","enum":["full","compact"],"default":"full","description":"Return full snapshot or compact summary with slim slot/deployment rows."})
        }
        "detail" => json!({"type":"string","enum":["full","summary"],"default":"full"}),
        "since_rev" => {
            json!({"type":"integer","minimum":0,"description":"Return unchanged:true if current state_rev matches this revision."})
        }
        "show_ranges" | "use_profile" => json!({"type":"boolean","default":false}),
        "preview_deploy" => json!({
            "type": "object",
            "required": ["operator_name", "tile", "direction"],
            "additionalProperties": false,
            "properties": {
                "operator_name": {"type": "string", "minLength": 1},
                "tile": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2},
                "direction": {"type": "string", "enum": ["Up", "Down", "Left", "Right"]},
                "skill_index": {"type": "integer", "minimum": 1, "maximum": 3}
            },
            "description": "Hypothetical placement to overlay on the screenshot before deploying."
        }),
        "squad_name" => {
            json!({"type":"string","minLength":1,"description":"Named squad preset key in the player profile."})
        }
        "bindings" => json!({
            "type": "array",
            "minItems": 1,
            "items": {
                "type": "object",
                "required": ["slot_index", "operator_name"],
                "additionalProperties": false,
                "properties": {
                    "slot_index": {"type": "integer", "minimum": 0},
                    "operator_name": {"type": "string", "minLength": 1}
                }
            }
        }),
        "operators" => json!({
            "type": "object",
            "description": "Map of operator name to {elite?, level?, skill_index?, skill_level?}."
        }),
        "squads" => json!({
            "type": "object",
            "description": "Map of squad name to [{slot_index, operator_name}]."
        }),
        "delete_operators" | "delete_squads" => json!({
            "type": "array",
            "items": {"type": "string", "minLength": 1}
        }),
        "include_terrain" => json!({"type":"boolean","default":false}),
        "route_index" => json!({"type":"integer","minimum":0}),
        "skill_index" => json!({"type":"integer","minimum":1,"maximum":3}),
        "top_k" => json!({"type":"integer","minimum":1,"maximum":15,"default":5}),
        "include_waves" | "include_routes" => {
            json!({"type":"boolean","description":"Defaults to true in full mode and false in summary mode unless an index is requested."})
        }
        "include_enemies" => json!({"type":"boolean","default":true}),
        "wave_index" => {
            json!({"type":"integer","minimum":0,"description":"Return one zero-based wave with stage-wide timestamps and enemy totals. Set include_routes=false to reduce payload further."})
        }
        "cost_recovery_required" => json!({"type":"number","exclusiveMinimum":0,"default":1.0}),
        "ui_scaler" => {
            json!({"type":"number","minimum":0,"maximum":1,"description":"Client UI scale. Omit to detect from settings."})
        }
        "current_frame" => {
            json!({"type":"integer","minimum":0,"maximum":i32::MAX,"default":0,"description":"Independently known frame at attachment."})
        }
        "slot_count" => json!({"type":"integer","minimum":1,"default":12}),
        "read_only" | "dry_run" | "allow_frame_drift" | "include_asserts" => {
            json!({"type":"boolean","default":false})
        }
        "wait_start_pause" => json!({"type":"boolean","default":true}),
        "cn_1_7_practice" => {
            json!({"type":"boolean","default":false,"description":"Use the screen-verified CN 1-7 rehearsal route at 2560x1440 and minimum UI scale."})
        }
        "paused" => json!({"type":"boolean"}),
        "reason" | "title" => json!({"type":"string"}),
        "overlay" => {
            json!({"type":"string","enum":["none","ui_grid","tile_grid","full"]})
        }
        "point" => json!({"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}),
        "start_button" => {
            json!({"type":"array","items":{"type":"number","minimum":0,"maximum":1},"minItems":2,"maxItems":2,"default":[0.822,0.681]})
        }
        "coords" => json!({"type":"string","enum":["normalized","pixels"],"default":"normalized"}),
        "settle_ms" => json!({"type":"integer","minimum":0,"default":200}),
        "timeout_ms" => json!({"type":"integer","minimum":0,"default":30000}),
        "save_path" => json!({"type":"string","minLength":1}),
        "include_image" | "pause_on_start" => json!({"type":"boolean","default":true}),
        "allow_in_battle" => json!({"type":"boolean","default":false}),
        "view_mode" => json!({"type":"string","enum":["normal","deploy_side"],"default":"normal"}),
        "max_width" => json!({"type":"integer","minimum":1,"maximum":u32::MAX,"default":1280}),
        "expected_rev" => {
            json!({"type":"integer","minimum":0,"description":"state_rev from the last observation or action receipt."})
        }
        "slot_index" => {
            json!({"type":"integer","minimum":0,"description":"Zero-based deployment bar index."})
        }
        "operator_name" | "output_path" | "plan_path" | "failure_screenshot_dir" => {
            json!({"type":"string","minLength":1})
        }
        "delta_frames" | "to_frame" => json!({"type":"integer","minimum":0}),
        "start_from_frame" => {
            json!({"type":"integer","minimum":0,"description":"Skip actions through this frame; the live clock must already be in the continuation interval."})
        }
        "tile" => {
            json!({"type":"array","items":{"type":"integer","minimum":i32::MIN,"maximum":i32::MAX},"minItems":2,"maxItems":2,"description":"Logical [x,y] from stage_map_info."})
        }
        "direction" if tool == "intel_coverage" => {
            json!({"type":"string","enum":["Up","Down","Left","Right"]})
        }
        "direction" if tool == "intel_coverage" => {
            json!({"type":"string","enum":["Up","Down","Left","Right"]})
        }
        "direction" => json!({"type":"string","enum":["Up","Down","Left","Right","None"]}),
        "plan_json" => {
            json!({"type":["object","string"],"description":"Inline frame_exact PlanDocument or its serialized JSON text."})
        }
        _ => unreachable!("unknown tool property"),
    }
}

impl Tool {
    pub fn definition(&self) -> Value {
        let mut properties = serde_json::Map::new();
        for &key in self
            .required
            .iter()
            .chain(self.optional)
            .chain(self.exclusive)
        {
            properties.insert(key.to_string(), property(self.name, key));
        }
        let mut schema = json!({"type":"object","properties":properties,"required":self.required,"additionalProperties":false});
        if !self.exclusive.is_empty() {
            schema["oneOf"] = self
                .exclusive
                .iter()
                .map(|k| json!({"required":[k]}))
                .collect();
        }
        json!({"name":self.name,"description":self.description,"inputSchema":schema,"annotations":{"readOnlyHint":self.read_only_hint}})
    }
    pub fn validate(&self, args: &Value) -> Result<(), ToolError> {
        let obj = args
            .as_object()
            .ok_or_else(|| ToolError::invalid("arguments must be an object"))?;
        for key in self.required {
            if !obj.contains_key(*key) {
                return Err(ToolError::invalid(format!("missing {key}")));
            }
        }
        if !self.exclusive.is_empty()
            && self
                .exclusive
                .iter()
                .filter(|k| obj.contains_key(**k))
                .count()
                != 1
        {
            return Err(ToolError::invalid(format!(
                "supply exactly one of {}",
                self.exclusive.join(", ")
            )));
        }
        for (key, value) in obj {
            if !self
                .required
                .iter()
                .chain(self.optional)
                .chain(self.exclusive)
                .any(|s| *s == key)
            {
                return Err(ToolError::invalid(format!("unknown argument {key}")));
            }
            let schema = property(self.name, key);
            let valid = match schema["type"].as_str() {
                Some("string") => {
                    value
                        .as_str()
                        .is_some_and(|s| schema.get("minLength").is_none() || !s.trim().is_empty())
                        && schema["enum"]
                            .as_array()
                            .is_none_or(|opts| opts.contains(value))
                }
                None if key == "plan_json" => value.is_object() || value.is_string(),
                Some("array") if key == "bindings" => validate_bindings_array(value),
                Some("array") if matches!(key.as_str(), "delete_operators" | "delete_squads") => {
                    value.as_array().is_some_and(|arr| {
                        arr.iter()
                            .all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
                    })
                }
                Some("array")
                    if key == "start_button" || (key == "point" && args["coords"] != "pixels") =>
                {
                    serde_json::from_value::<[f64; 2]>(value.clone())
                        .is_ok_and(|p| p.iter().all(|v| (0.0..=1.0).contains(v)))
                }
                Some("array") => serde_json::from_value::<[i32; 2]>(value.clone()).is_ok(),
                Some("object") if key == "preview_deploy" => validate_preview_deploy(value),
                Some("object") if key == "operators" => validate_profile_operators(value),
                Some("object") if key == "squads" => validate_profile_squads(value),
                Some("boolean") => value.is_boolean(),
                Some("integer") => value.as_u64().is_some_and(|n| {
                    n >= schema["minimum"].as_u64().unwrap_or(0)
                        && schema["maximum"].as_u64().is_none_or(|max| n <= max)
                }),
                Some("number") => value.as_f64().is_some_and(|n| {
                    schema["exclusiveMinimum"].as_f64().is_none_or(|m| n > m)
                        && schema["minimum"].as_f64().is_none_or(|m| n >= m)
                        && schema["maximum"].as_f64().is_none_or(|m| n <= m)
                }),
                _ => false,
            };
            if !valid {
                return Err(ToolError::invalid(format!(
                    "invalid {key}; expected {schema}"
                )));
            }
        }
        Ok(())
    }
}

pub(crate) fn lookup(name: &str) -> Result<&'static Tool, ToolError> {
    TOOLS.iter().find(|t| t.name == name).ok_or_else(|| {
        ToolError::new(
            "UnknownTool",
            format!("unknown tool {name}"),
            "Use tools/list.",
        )
    })
}

fn validate_bindings_array(value: &Value) -> bool {
    let Some(arr) = value.as_array() else {
        return false;
    };
    if arr.is_empty() {
        return false;
    }
    arr.iter().all(|item| {
        let Some(obj) = item.as_object() else {
            return false;
        };
        obj.len() == 2
            && obj.get("slot_index").and_then(Value::as_u64).is_some()
            && obj
                .get("operator_name")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
    })
}

fn validate_preview_deploy(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if !obj.keys().all(|k| {
        matches!(
            k.as_str(),
            "operator_name" | "tile" | "direction" | "skill_index"
        )
    }) {
        return false;
    }
    let name_ok = obj
        .get("operator_name")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    let tile_ok = obj
        .get("tile")
        .is_some_and(|t| serde_json::from_value::<[i32; 2]>(t.clone()).is_ok());
    let dir_ok = obj
        .get("direction")
        .and_then(Value::as_str)
        .is_some_and(|d| matches!(d, "Up" | "Down" | "Left" | "Right"));
    let skill_ok = obj
        .get("skill_index")
        .is_none_or(|s| s.as_u64().is_some_and(|n| (1..=3).contains(&n)));
    name_ok && tile_ok && dir_ok && skill_ok
}

fn validate_profile_operators(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    map.iter().all(|(name, spec)| {
        if name.trim().is_empty() {
            return false;
        }
        let Some(obj) = spec.as_object() else {
            return false;
        };
        obj.iter().all(|(k, v)| match k.as_str() {
            "elite" => v.as_u64().is_some_and(|n| n <= 2),
            "level" => v.as_u64().is_some_and(|n| (1..=90).contains(&n)),
            "skill_index" => v.as_u64().is_some_and(|n| (1..=3).contains(&n)),
            "skill_level" => v.as_u64().is_some_and(|n| (1..=10).contains(&n)),
            _ => false,
        })
    })
}

fn validate_profile_squads(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    map.iter()
        .all(|(name, list)| !name.trim().is_empty() && validate_bindings_array(list))
}
