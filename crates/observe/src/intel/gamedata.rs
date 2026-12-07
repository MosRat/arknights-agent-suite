//! Tolerant ArknightsGameData JSON deserialization and compact serialization helpers.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawRange {
    #[serde(default)]
    pub grids: Vec<RawGridOffset>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct RawGridOffset {
    pub row: i32,
    pub col: i32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawCharacter {
    #[serde(rename = "trait", default, skip_serializing_if = "Option::is_none")]
    pub trait_data: Option<RawTalent>,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub appellation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub profession: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sub_profession_id: String,
    #[serde(default)]
    pub rarity: Value,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub position: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_list: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_not_obtainable: bool,
    #[serde(default)]
    pub phases: Vec<RawPhase>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<RawCharSkill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talents: Option<Vec<RawTalent>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawPhase {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range_id: Option<String>,
    #[serde(default)]
    pub max_level: u32,
    #[serde(default)]
    pub attributes_key_frames: Vec<RawAttrKeyFrame>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawAttrKeyFrame {
    pub level: u32,
    pub data: RawAttrData,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawAttrData {
    #[serde(default)]
    pub max_hp: f64,
    #[serde(default)]
    pub atk: f64,
    #[serde(default)]
    pub def: f64,
    #[serde(default)]
    pub magic_resistance: f64,
    #[serde(default)]
    pub cost: i32,
    #[serde(default)]
    pub block_cnt: i32,
    #[serde(default)]
    pub base_attack_time: f64,
    #[serde(default)]
    pub respawn_time: i32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawCharSkill {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock_cond: Option<RawUnlockCondition>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RawTalent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidates: Option<Vec<RawTalentCandidate>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawTalentCandidate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        alias = "overrideDescripton",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    #[serde(default)]
    pub required_potential_rank: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock_condition: Option<RawUnlockCondition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blackboard: Vec<RawBlackboardEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RawUnlockCondition {
    #[serde(default)]
    pub phase: Value,
    #[serde(default)]
    pub level: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RawBlackboardEntry {
    pub key: String,
    #[serde(default)]
    pub value: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RawSkill {
    #[serde(default)]
    pub levels: Vec<RawSkillLevel>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawSkillLevel {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub skill_type: Value,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub sp_data: RawSpData,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blackboard: Vec<RawBlackboardEntry>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawSpData {
    #[serde(default)]
    pub sp_type: Value,
    #[serde(default)]
    pub sp_cost: i32,
    #[serde(default)]
    pub init_sp: i32,
    #[serde(default)]
    pub max_charge_time: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawStageTable {
    #[serde(default)]
    pub stages: BTreeMap<String, RawStageEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawStageEntry {
    #[serde(default)]
    pub stage_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger_level: Option<String>,
    #[serde(default)]
    pub ap_cost: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_story_only: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawEnemyHandbookFile {
    #[serde(rename = "enemyData", default)]
    pub enemy_data: Option<BTreeMap<String, RawEnemyHandbookEntry>>,
    #[serde(flatten)]
    pub flat: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawEnemyHandbookEntry {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub enemy_index: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub enemy_level: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ability_list: Vec<RawEnemyAbility>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub damage_type: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawEnemyAbility {
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawEnemyDatabase {
    #[serde(default)]
    pub enemies: Vec<RawEnemyDbItem>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawEnemyDbItem {
    #[serde(rename = "Key")]
    pub key: String,
    #[serde(rename = "Value", default)]
    pub value: Vec<RawEnemyDbLevel>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawEnemyDbLevel {
    #[serde(default)]
    pub level: i32,
    #[serde(default)]
    pub enemy_data: RawEnemyData,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct Defined<T> {
    #[serde(default)]
    pub m_defined: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub m_value: Option<T>,
}

impl<T: Clone> Defined<T> {
    pub fn value(&self) -> Option<T> {
        if self.m_defined {
            self.m_value.clone()
        } else {
            None
        }
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_undefined<T>(d: &Defined<T>) -> bool {
    !d.m_defined
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawEnemyData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talent_blackboard: Option<Vec<super::EnemyTalentParameter>>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub name: Defined<String>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub description: Defined<String>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub level_type: Defined<Value>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub apply_way: Defined<Value>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub motion: Defined<Value>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub life_point_reduce: Defined<i32>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub range_radius: Defined<f64>,
    #[serde(default)]
    pub attributes: RawEnemyAttributes,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawEnemyAttributes {
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub max_hp: Defined<f64>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub atk: Defined<f64>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub def: Defined<f64>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub magic_resistance: Defined<f64>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub move_speed: Defined<f64>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub base_attack_time: Defined<f64>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub mass_level: Defined<i32>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub stun_immune: Defined<bool>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub silence_immune: Defined<bool>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub sleep_immune: Defined<bool>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub frozen_immune: Defined<bool>,
    #[serde(default, skip_serializing_if = "is_undefined")]
    pub levitate_immune: Defined<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawLevel {
    #[serde(default)]
    pub options: RawLevelOptions,
    #[serde(default)]
    pub map_data: RawLevelMapData,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enemy_db_refs: Vec<RawEnemyDbRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<Option<RawRoute>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waves: Vec<RawWave>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predefines: Option<RawPredefines>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawLevelOptions {
    #[serde(default)]
    pub character_limit: i32,
    #[serde(default)]
    pub max_life_point: i32,
    #[serde(default)]
    pub initial_cost: i32,
    #[serde(default)]
    pub max_cost: i32,
    #[serde(default)]
    pub cost_increase_time: f64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct RawLevelMapData {
    #[serde(default, skip_serializing)]
    tiles: Vec<RawTerrainTile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map: Vec<Vec<i32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTerrainTile {
    #[serde(default)]
    tile_key: String,
    #[serde(default)]
    buildable_type: Value,
    #[serde(default)]
    passable_mask: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Terrain {
    pub ground_buildable: Vec<[i32; 2]>,
    pub high_buildable: Vec<[i32; 2]>,
    pub ground_passable_only: Vec<[i32; 2]>,
    pub door_red: Vec<[i32; 2]>,
    pub door_blue: Vec<[i32; 2]>,
    pub device: Vec<[i32; 2]>,
    pub hole: Vec<[i32; 2]>,
    pub forbidden: Vec<[i32; 2]>,
}

impl RawLevelMapData {
    pub fn dimensions(&self) -> (i32, i32) {
        let h = self.height.unwrap_or(self.map.len() as i32);
        let w = self
            .width
            .unwrap_or_else(|| self.map.first().map(|r| r.len() as i32).unwrap_or(0));
        (w, h)
    }

    pub fn compact(&mut self) {
        let (w, h) = self.dimensions();
        if w > 0 && h > 0 {
            self.width = Some(w);
            self.height = Some(h);
        }
        if !self.tiles.is_empty() && !self.map.is_empty() {
            let mut terrain = Terrain::default();
            for (y, row) in self.map.iter().enumerate() {
                for (x, index) in row.iter().enumerate() {
                    let Some(tile) = self.tiles.get(*index as usize) else {
                        continue;
                    };
                    let pos = [x as i32, y as i32];
                    let build = &tile.buildable_type;
                    if build == "MELEE" || build == "ALL" || build == 1 || build == 3 {
                        terrain.ground_buildable.push(pos);
                    }
                    if build == "RANGED" || build == "ALL" || build == 2 || build == 3 {
                        terrain.high_buildable.push(pos);
                    }
                    let pass = &tile.passable_mask;
                    if (build == "NONE" || build == 0)
                        && (pass == "ALL" || pass == "WALK_ONLY" || pass == 1 || pass == 3)
                    {
                        terrain.ground_passable_only.push(pos);
                    }
                    match tile.tile_key.as_str() {
                        "tile_start" | "tile_flystart" => terrain.door_red.push(pos),
                        "tile_end" => terrain.door_blue.push(pos),
                        "tile_hole" => terrain.hole.push(pos),
                        "tile_forbidden" => terrain.forbidden.push(pos),
                        "tile_device" => terrain.device.push(pos),
                        _ => {}
                    }
                }
            }
            self.terrain = Some(terrain);
        }
        self.tiles.clear();
        self.map.clear();
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawEnemyDbRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub level: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwritten_data: Option<RawEnemyData>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawRoute {
    #[serde(default)]
    pub motion_mode: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_position: Option<RawGridOffset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_position: Option<RawGridOffset>,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub checkpoints: Vec<RawCheckpoint>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RawCheckpoint {
    #[serde(rename = "type", default)]
    pub kind: Value,
    #[serde(default)]
    pub time: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<RawGridOffset>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawWave {
    #[serde(default)]
    pub pre_delay: f64,
    #[serde(default)]
    pub post_delay: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fragments: Vec<RawFragment>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawFragment {
    #[serde(default)]
    pub pre_delay: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RawWaveAction>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawWaveAction {
    #[serde(default)]
    pub action_type: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default)]
    pub count: i32,
    #[serde(default)]
    pub pre_delay: f64,
    #[serde(default)]
    pub interval: f64,
    #[serde(default)]
    pub route_index: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_spawn_group_key: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub weight: i32,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawPredefines {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub token_insts: Vec<RawPredefineInst>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub character_insts: Vec<RawPredefineInst>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RawPredefineInst {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<RawGridOffset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inst: Option<RawPredefineChar>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawPredefineChar {
    #[serde(default)]
    pub character_key: String,
}

pub(crate) fn parse_rarity(v: &Value) -> u8 {
    if let Some(n) = v.as_u64() {
        return (n + 1).min(6) as u8;
    }
    if let Some(s) = v.as_str()
        && let Some(rest) = s.strip_prefix("TIER_")
        && let Ok(n) = rest.parse::<u8>()
    {
        return n;
    }
    0
}

pub(crate) fn parse_phase(v: &Value) -> u8 {
    if let Some(n) = v.as_u64() {
        return n as u8;
    }
    if let Some(s) = v.as_str()
        && let Some(rest) = s.strip_prefix("PHASE_")
        && let Ok(n) = rest.parse::<u8>()
    {
        return n;
    }
    0
}

pub(crate) fn parse_skill_type(v: &Value) -> &'static str {
    match v.as_str() {
        Some("PASSIVE") => "passive",
        Some("MANUAL") => "manual",
        Some("AUTO") => "auto",
        _ => match v.as_u64() {
            Some(0) => "passive",
            Some(1) => "manual",
            Some(2) => "auto",
            _ => "unknown",
        },
    }
}

pub(crate) fn parse_sp_type(v: &Value) -> &'static str {
    match v.as_str() {
        Some("INCREASE_WITH_TIME") => "auto_recovery",
        Some("INCREASE_WHEN_ATTACK") => "offensive_recovery",
        Some("INCREASE_WHEN_TAKEN_DAMAGE") => "defensive_recovery",
        Some("8") | Some("PASSIVE") => "passive",
        _ => match v.as_u64() {
            Some(1) => "auto_recovery",
            Some(2) => "offensive_recovery",
            Some(4) => "defensive_recovery",
            Some(8) => "passive",
            _ => "unknown",
        },
    }
}

pub(crate) fn parse_level_type(v: &Value) -> &'static str {
    match v.as_str() {
        Some("NORMAL") => "normal",
        Some("ELITE") => "elite",
        Some("BOSS") => "boss",
        _ => match v.as_u64() {
            Some(0) => "normal",
            Some(1) => "elite",
            Some(2) => "boss",
            _ => "normal",
        },
    }
}

pub(crate) fn parse_apply_way(v: &Value) -> &'static str {
    match v.as_str() {
        Some("NONE") => "none",
        Some("MELEE") => "melee",
        Some("RANGED") => "ranged",
        Some("ALL") => "all",
        _ => match v.as_u64() {
            Some(0) => "none",
            Some(1) => "melee",
            Some(2) => "ranged",
            Some(3) => "all",
            _ => "unknown",
        },
    }
}

pub(crate) fn parse_motion(v: &Value) -> &'static str {
    match v.as_str() {
        Some("WALK") => "walk",
        Some("FLY") => "fly",
        _ => match v.as_u64() {
            Some(0) => "walk",
            Some(1) => "fly",
            _ => "walk",
        },
    }
}

pub(crate) fn parse_checkpoint_type(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_ascii_lowercase();
    }
    match v.as_u64() {
        Some(0) => "move".into(),
        Some(1) => "wait_for_seconds".into(),
        Some(2) => "wait_for_play_time".into(),
        Some(3) => "wait_current_fragment_time".into(),
        Some(4) => "wait_current_wave_time".into(),
        Some(5) => "disappear".into(),
        Some(6) => "appear_at_pos".into(),
        Some(7) => "alert".into(),
        Some(8) => "patrol_move".into(),
        _ => "move".into(),
    }
}

pub(crate) fn is_spawn_action(v: &Value) -> bool {
    v.as_str() == Some("SPAWN") || v.as_u64() == Some(0)
}
