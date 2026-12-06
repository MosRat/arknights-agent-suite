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
        "Read one clock sample, field roster, slot bindings and revision.",
        true,
        &[],
        &[],
        &[]
    ),
    tool!(
        "observe_screen",
        "Read a state snapshot and PNG of the same capture. Optionally save the PNG to a server-side path.",
        false,
        &[],
        &[
            "overlay",
            "view_mode",
            "max_width",
            "save_path",
            "include_image"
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
        "squad_bind_slot",
        "Bind a zero-based deployment slot to an operator.",
        false,
        &["slot_index", "operator_name", "expected_rev"],
        &["dry_run"],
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

fn property(key: &str) -> Value {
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
            properties.insert(key.to_string(), property(key));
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
            let schema = property(key);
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
                Some("array")
                    if key == "start_button" || (key == "point" && args["coords"] != "pixels") =>
                {
                    serde_json::from_value::<[f64; 2]>(value.clone())
                        .is_ok_and(|p| p.iter().all(|v| (0.0..=1.0).contains(v)))
                }
                Some("array") => serde_json::from_value::<[i32; 2]>(value.clone()).is_ok(),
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
