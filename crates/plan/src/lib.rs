//! Platform-independent lock-frame battle plans and their static validator.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "[i32; 2]", into = "[i32; 2]")]
pub struct GridPos {
    pub x: i32,
    pub y: i32,
}

impl From<[i32; 2]> for GridPos {
    fn from([x, y]: [i32; 2]) -> Self {
        Self { x, y }
    }
}
impl From<GridPos> for [i32; 2] {
    fn from(p: GridPos) -> Self {
        [p.x, p.y]
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
    None,
}

impl TryFrom<String> for Direction {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.to_ascii_lowercase().as_str() {
            "up" | "上" => Ok(Self::Up),
            "down" | "下" => Ok(Self::Down),
            "left" | "左" => Ok(Self::Left),
            "right" | "右" => Ok(Self::Right),
            "none" | "无" => Ok(Self::None),
            _ => Err(format!("unknown direction {value:?}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileKind {
    Ground,
    High,
    DoorRed,
    DoorBlue,
    Device,
    Forbidden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageMap {
    pub width: i32,
    pub height: i32,
    #[serde(default, with = "tile_cells")]
    pub tiles: BTreeMap<GridPos, TileKind>,
}

impl StageMap {
    pub fn tile_at(&self, pos: GridPos) -> Option<TileKind> {
        self.tiles.get(&pos).copied()
    }
}

mod tile_cells {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};
    #[derive(Serialize, Deserialize)]
    struct TileCell {
        location: GridPos,
        kind: TileKind,
    }
    pub fn serialize<S: Serializer>(
        tiles: &BTreeMap<GridPos, TileKind>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            tiles
                .iter()
                .map(|(&location, &kind)| TileCell { location, kind }),
        )
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        de: D,
    ) -> Result<BTreeMap<GridPos, TileKind>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Cells(Vec<TileCell>),
            Legacy(BTreeMap<String, Value>),
        }
        let cells = match Repr::deserialize(de)? {
            Repr::Cells(cells) => cells,
            Repr::Legacy(map) if map.is_empty() => return Ok(BTreeMap::new()),
            _ => return Err(D::Error::custom("expected an array of tile cells")),
        };
        let mut tiles = BTreeMap::new();
        for cell in cells {
            if tiles.insert(cell.location, cell.kind).is_some() {
                return Err(D::Error::custom("duplicate tile location"));
            }
        }
        Ok(tiles)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanDocument {
    #[serde(default = "schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub stage_name: Option<String>,
    #[serde(default)]
    pub doc: DocumentMeta,
    #[serde(default)]
    pub plan: PlanMeta,
    #[serde(default)]
    pub opers: Vec<OperatorSpec>,
    #[serde(default, deserialize_with = "deserialize_actions")]
    pub actions: Vec<ActionSpec>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocumentMeta {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub details: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanMeta {
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default = "default_speed")]
    pub speed_policy: String,
    #[serde(default = "default_after_last")]
    pub after_last_action: String,
    #[serde(default = "default_recovery")]
    pub cost_recovery_required: f64,
    #[serde(default)]
    pub ui_scaler_hint: Option<f64>,
    #[serde(default)]
    pub deferred_targets: Vec<String>,
    #[serde(default)]
    pub assumptions: BTreeMap<String, Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for PlanMeta {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            speed_policy: default_speed(),
            after_last_action: default_after_last(),
            cost_recovery_required: default_recovery(),
            ui_scaler_hint: None,
            deferred_targets: Vec::new(),
            assumptions: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}
fn schema_version() -> u32 {
    1
}
fn default_mode() -> String {
    "frame_exact".into()
}
fn default_speed() -> String {
    "1x".into()
}
fn default_after_last() -> String {
    "pause".into()
}
fn default_recovery() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperatorSpec {
    pub name: String,
    #[serde(default)]
    pub skill: Option<u8>,
    #[serde(default)]
    pub skill_usage: Option<u8>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    Frame {
        frame: u64,
    },
    Condition {
        #[serde(default)]
        min_cost: Option<i32>,
        #[serde(default)]
        min_kills: Option<u32>,
        #[serde(default)]
        cost_changes: Option<i32>,
        #[serde(default)]
        after_ms: Option<u64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ActionType {
    #[default]
    #[serde(alias = "部署")]
    Deploy,
    #[serde(alias = "技能")]
    Skill,
    #[serde(alias = "撤退")]
    Retreat,
    Assert,
    #[serde(alias = "输出", alias = "打印")]
    Output,
    #[serde(alias = "二倍速")]
    SpeedUp,
    #[serde(alias = "子弹时间")]
    BulletTime,
    #[serde(alias = "技能用法")]
    SkillUsage,
    #[serde(alias = "摆完挂机")]
    SkillDaemon,
    #[serde(alias = "移动镜头")]
    MoveCamera,
    #[serde(alias = "抽卡")]
    DrawCard,
    #[serde(alias = "检查是否重开")]
    CheckIfStartOver,
    #[serde(alias = "重置全局计时器")]
    ResetStopwatch,
    #[serde(alias = "点击")]
    Click,
    #[serde(alias = "滑动")]
    Swipe,
    #[serde(alias = "设置单位坐标")]
    SetUnitLocation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionSpec {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default, rename = "type")]
    pub action_type: ActionType,
    pub trigger: Trigger,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub location: Option<GridPos>,
    #[serde(default)]
    pub direction: Option<Direction>,
    #[serde(default)]
    pub expect: Option<Expectation>,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Expectation {
    #[serde(default)]
    pub battle_state: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warning,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub action_index: Option<usize>,
    pub action_id: Option<String>,
    pub message: String,
    pub hint: Option<String>,
}
#[derive(Debug, Clone)]
pub struct CompiledPlan {
    pub document: PlanDocument,
    pub actions: Vec<CompiledAction>,
}
#[derive(Debug, Clone)]
pub struct CompiledAction {
    pub index: usize,
    pub frame: u64,
    pub action: ActionSpec,
}
#[derive(Debug, Clone)]
pub struct CompileResult {
    pub plan: Option<CompiledPlan>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn compile(doc: &PlanDocument, stage_map: Option<&StageMap>) -> CompileResult {
    let mut diagnostics = Vec::new();
    let mut global = |severity, code: &str, message: &str, hint: &str| {
        diagnostics.push(Diagnostic {
            severity,
            code: code.into(),
            action_index: None,
            action_id: None,
            message: message.into(),
            hint: Some(hint.into()),
        })
    };
    if doc.schema_version != 1 || doc.plan.mode != "frame_exact" || doc.plan.speed_policy != "1x" {
        global(
            Severity::Error,
            "E_MODE",
            "unsupported schema or execution mode",
            "use schema 1 with frame_exact and speed_policy 1x",
        );
    }
    if doc
        .stage_name
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        global(
            Severity::Error,
            "E_STAGE",
            "missing stage name",
            "provide stage_name",
        );
    }
    if !doc.plan.cost_recovery_required.is_finite() || doc.plan.cost_recovery_required <= 0.0 {
        global(
            Severity::Error,
            "E_RECOVERY",
            "invalid cost recovery",
            "set a positive cost_recovery_required",
        );
    }
    if stage_map.is_none() {
        global(
            Severity::Warning,
            "W_NO_MAP",
            "tile bounds unchecked",
            "supply a stage map",
        );
    }
    let mut actions = Vec::with_capacity(doc.actions.len());
    let mut last_frame = 0;
    let mut deployed = BTreeMap::<GridPos, String>::new();
    for (index, action) in doc.actions.iter().cloned().enumerate() {
        if !matches!(
            action.action_type,
            ActionType::Deploy
                | ActionType::Retreat
                | ActionType::Skill
                | ActionType::Output
                | ActionType::Assert
        ) {
            diagnostics.push(diag(
                Severity::Error,
                "E_UNSUPPORTED_ACTION",
                index,
                &action,
                &format!("{:?} is unsupported in frame_exact", action.action_type),
                Some("replace with supported lock-frame actions"),
            ));
            continue;
        }
        let frame = match action.trigger {
            Trigger::Frame { frame } => frame,
            Trigger::Condition { .. } => {
                diagnostics.push(diag(
                    Severity::Error,
                    "E_TRIGGER_CONDITION",
                    index,
                    &action,
                    "frame_exact actions require a frame trigger",
                    Some("replace the condition with the confirmed logical frame"),
                ));
                continue;
            }
        };
        if index > 0 && frame < last_frame {
            diagnostics.push(diag(
                Severity::Error,
                "E_FRAME_ORDER",
                index,
                &action,
                "action frames must be non-decreasing",
                Some("move this action to its confirmed frame"),
            ));
        }
        if index > 0
            && last_frame == frame
            && action.name.is_some()
            && doc.actions[index - 1].name == action.name
        {
            diagnostics.push(diag(
                Severity::Warning,
                "W_SAME_FRAME",
                index,
                &action,
                "consecutive actions target the same operator at one frame",
                Some("verify action order"),
            ));
        }
        if let Some(name) = &action.name
            && !(action.action_type == ActionType::Skill && action.location.is_some())
            && !doc.opers.iter().any(|op| &op.name == name)
            && !doc.plan.deferred_targets.contains(name)
        {
            diagnostics.push(diag(
                Severity::Warning,
                "W_UNDECLARED",
                index,
                &action,
                "undeclared target",
                Some("declare the operator or deferred target"),
            ));
        }
        last_frame = frame;
        if let Some(pos) = action.location
            && let Some(map) = stage_map
        {
            if pos.x < 0 || pos.y < 0 || pos.x >= map.width || pos.y >= map.height {
                diagnostics.push(diag(
                    Severity::Error,
                    "E_TILE_BOUNDS",
                    index,
                    &action,
                    "action location is outside the stage map",
                    None,
                ));
            }
            if action.action_type == ActionType::Deploy
                && matches!(
                    map.tile_at(pos),
                    Some(TileKind::Forbidden | TileKind::DoorRed | TileKind::DoorBlue)
                )
            {
                diagnostics.push(diag(
                    Severity::Error,
                    "E_TILE_FORBIDDEN",
                    index,
                    &action,
                    "action location is a forbidden tile",
                    None,
                ));
            }
        }
        match action.action_type {
            ActionType::Deploy => {
                if action.direction.is_none() || action.location.is_none() {
                    diagnostics.push(diag(
                        Severity::Error,
                        "E_DEPLOY_PARAMS",
                        index,
                        &action,
                        "missing direction or location",
                        Some("set both deployment fields"),
                    ));
                }
                if action.direction == Some(Direction::None) {
                    diagnostics.push(diag(
                        Severity::Warning,
                        "W_NO_DIRECTION",
                        index,
                        &action,
                        "directionless deployment",
                        Some("verify that the deployed unit accepts no facing direction"),
                    ));
                }
                if action.name.as_deref().is_none_or(|s| s.trim().is_empty()) {
                    diagnostics.push(diag(
                        Severity::Error,
                        "E_DEPLOY_NAME",
                        index,
                        &action,
                        "deploy action requires an operator name",
                        None,
                    ));
                }
                if let (Some(name), Some(pos)) = (&action.name, action.location) {
                    if deployed.values().any(|other| other == name) {
                        diagnostics.push(diag(
                            Severity::Error,
                            "E_DUPLICATE_DEPLOY",
                            index,
                            &action,
                            "operator is already deployed",
                            Some("retreat the operator first"),
                        ));
                    } else if let std::collections::btree_map::Entry::Vacant(entry) =
                        deployed.entry(pos)
                    {
                        entry.insert(name.clone());
                    } else {
                        diagnostics.push(diag(
                            Severity::Error,
                            "E_TILE_OCCUPIED",
                            index,
                            &action,
                            "another operator occupies the deployment tile",
                            Some("retreat its occupant first"),
                        ));
                    }
                }
            }
            ActionType::Skill | ActionType::Retreat => {
                if action.location.is_none() && action.name.is_none() {
                    diagnostics.push(diag(
                        Severity::Error,
                        "E_TARGET",
                        index,
                        &action,
                        "missing action target",
                        Some("provide an operator or a tile"),
                    ));
                }
                let pos = action.location.or_else(|| {
                    deployed.iter().find_map(|(pos, name)| {
                        (Some(name) == action.name.as_ref()).then_some(*pos)
                    })
                });
                if action.action_type == ActionType::Retreat {
                    if let Some(pos) = pos
                        && let Some(occupant) = deployed.get(&pos)
                        && action.name.as_ref().is_none_or(|name| name == occupant)
                    {
                        deployed.remove(&pos);
                    } else {
                        diagnostics.push(diag(
                            Severity::Error,
                            "E_OPERATOR_LIFECYCLE",
                            index,
                            &action,
                            "retreat target does not match a deployed operator at this tile",
                            Some("deploy the operator first"),
                        ));
                    }
                } else if pos.is_none() {
                    diagnostics.push(diag(
                        Severity::Error,
                        "E_OPERATOR_LIFECYCLE",
                        index,
                        &action,
                        "operator has not been deployed",
                        Some("deploy the operator first or provide a device location"),
                    ));
                }
            }
            _ => {}
        }
        actions.push(CompiledAction {
            index,
            frame,
            action,
        });
    }
    let plan = (!diagnostics.iter().any(|d| d.severity == Severity::Error)).then(|| CompiledPlan {
        document: doc.clone(),
        actions,
    });
    CompileResult { plan, diagnostics }
}

fn diag(
    severity: Severity,
    code: &str,
    index: usize,
    action: &ActionSpec,
    message: &str,
    hint: Option<&str>,
) -> Diagnostic {
    Diagnostic {
        severity,
        code: code.into(),
        action_index: Some(index),
        action_id: action.id.clone(),
        message: message.into(),
        hint: hint.map(str::to_owned),
    }
}

fn deserialize_actions<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Vec<ActionSpec>, D::Error> {
    let actions = Vec::<Value>::deserialize(de)?;
    actions
        .into_iter()
        .map(|mut value| {
            if let Some(action) = value.as_object_mut()
                && !action.contains_key("trigger")
            {
                let trigger = match action.remove("frame") {
                    Some(frame) => serde_json::json!({"kind":"frame","frame":frame}),
                    None => serde_json::json!({
                        "kind":"condition",
                        "min_cost":action.get("costs"),
                        "min_kills":action.get("kills"),
                        "cost_changes":action.get("cost_changes"),
                        "after_ms":action.get("pre_delay")
                    }),
                };
                action.insert("trigger".into(), trigger);
            }
            serde_json::from_value(value).map_err(serde::de::Error::custom)
        })
        .collect()
}
pub fn parse_json(input: &str) -> Result<PlanDocument, serde_json::Error> {
    serde_json::from_str(input)
}
pub fn to_json(doc: &PlanDocument) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(doc)
}

mod trace;
pub use trace::*;

mod schema;
pub use schema::plan_json_schema;
