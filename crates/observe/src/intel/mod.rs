//! Offline Arknights static intelligence (stages, waves, routes, operators, enemies).
//!
//! Reads user-supplied `ArknightsGameData` directories lazily and falls back to
//! MAA resource directories or stage packs when full gamedata is absent.
mod gamedata;
mod pack;
pub mod text;

use crate::data::{ExternalMaaResourceProvider, ResourceProvider};
use gamedata::*;
pub use pack::{
    INTEL_PACK_FILENAME, IntelPackManifest, IntelPackOptions, default_intel_cache_dir,
    install_intel_pack, pack_intel_directory,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

const FPS_30: f64 = 30.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    #[default]
    All,
    Stage,
    Operator,
    Enemy,
}

#[derive(Debug, Clone, Copy)]
pub struct StageIntelOptions {
    pub include_terrain: bool,
    pub include_routes: bool,
    pub include_waves: bool,
}

impl Default for StageIntelOptions {
    fn default() -> Self {
        Self {
            include_terrain: false,
            include_routes: true,
            include_waves: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct OperatorIntelOptions {
    pub elite: Option<u8>,
    pub level: Option<u32>,
    pub skill_level: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StageIntel {
    pub stage_id: String,
    pub code: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ap_cost: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub detail_level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<StageOptionsSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    pub enemies: Vec<StageEnemySummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waves: Option<Vec<WaveSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routes: Option<Vec<RouteSummary>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub predefines: Vec<PredefineSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StageOptionsSummary {
    pub character_limit: i32,
    pub max_life_point: i32,
    pub initial_cost: i32,
    pub max_cost: i32,
    pub cost_increase_time: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StageEnemySummary {
    pub id: String,
    pub name: String,
    pub level: i32,
    pub level_type: String,
    pub apply_way: String,
    pub motion: String,
    pub count: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub conditional_count: i32,
    pub mechanic_tags: Vec<String>,
    pub stats: EnemyStats,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub abilities: Vec<String>,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

fn is_false_bool(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Serialize)]
pub struct EnemyIntel {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<String>,
    pub name: String,
    pub level: i32,
    pub level_type: String,
    pub apply_way: String,
    pub motion: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub damage_type: Vec<String>,
    pub mechanic_tags: Vec<String>,
    pub stats: EnemyStats,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub immunities: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub abilities: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub talent_blackboard: Vec<EnemyTalentParameter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnemyTalentParameter {
    pub key: String,
    pub value: f64,
    #[serde(rename = "valueStr", default, skip_serializing_if = "Option::is_none")]
    pub value_str: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct EnemyStats {
    pub max_hp: i64,
    pub atk: i64,
    pub def: i64,
    pub magic_resistance: f64,
    pub move_speed: f64,
    pub base_attack_time: f64,
    pub range_radius: f64,
    pub mass_level: i32,
    pub life_point_reduce: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct WaveSummary {
    #[serde(skip)]
    pub start_time_sec: f64,
    #[serde(skip)]
    pub end_time_sec: f64,
    pub wave_index: usize,
    pub pre_delay: f64,
    pub post_delay: f64,
    pub spawns: Vec<SpawnEvent>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<StageAction>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StageAction {
    pub action_type: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub count: i32,
    pub interval: f64,
    pub start_time_sec: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpawnEvent {
    pub enemy_id: String,
    pub enemy_name: String,
    pub count: i32,
    pub interval: f64,
    pub start_time_sec: f64,
    pub start_frame_30fps: u64,
    pub route_index: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub random_group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteSummary {
    pub route_index: usize,
    pub motion_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<[i32; 2]>,
    pub checkpoints: Vec<CheckpointSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckpointSummary {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile: Option<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PredefineSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlaps_deployable: Option<bool>,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub hidden: bool,
    pub kind: &'static str,
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile: Option<[i32; 2]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OperatorIntel {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appellation: Option<String>,
    pub profession: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_profession: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trait_description: Option<String>,
    pub detail_level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaluated_at: Option<EvaluatedSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<OperatorStats>,
    /// Relative `[dx, dy]` tile offsets facing Right in top-left `GridPos` coordinates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attack_range_right: Option<Vec<[i32; 2]>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub talents: Vec<TalentSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<SkillSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvaluatedSpec {
    pub elite: u8,
    pub level: u32,
    pub skill_level: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct OperatorStats {
    pub max_hp: i64,
    pub atk: i64,
    pub def: i64,
    pub magic_resistance: f64,
    pub cost: i32,
    pub block_cnt: i32,
    pub base_attack_time: f64,
    pub respawn_time: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct TalentSummary {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillSummary {
    pub index: usize,
    pub skill_id: String,
    pub name: String,
    pub skill_type: &'static str,
    pub sp_type: &'static str,
    pub init_sp: i32,
    pub sp_cost: i32,
    pub max_charge: i32,
    pub duration_kind: &'static str,
    pub duration_sec: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_frames_30fps: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_right: Option<Vec<[i32; 2]>>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub query: String,
    pub stages: Vec<SearchHit>,
    pub operators: Vec<SearchHit>,
    pub enemies: Vec<SearchHit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct ResolvedRoots {
    pack_path: Option<PathBuf>,
    excel_dir: Option<PathBuf>,
    levels_dir: Option<PathBuf>,
    maa_root: Option<PathBuf>,
}

pub struct IntelProvider {
    roots: ResolvedRoots,
    pack_loaded: bool,
    ranges: Option<BTreeMap<String, Vec<[i32; 2]>>>,
    characters: Option<BTreeMap<String, RawCharacter>>,
    skills: Option<BTreeMap<String, RawSkill>>,
    stages: Option<BTreeMap<String, RawStageEntry>>,
    enemy_handbook: Option<BTreeMap<String, RawEnemyHandbookEntry>>,
    enemy_db: Option<BTreeMap<String, Vec<RawEnemyDbLevel>>>,
    packed_levels: Option<BTreeMap<String, Box<RawValue>>>,
}

impl IntelProvider {
    /// Discover intel packs, gamedata checkouts, and fallback MAA/stage-pack paths
    /// from explicit overrides, environment variables, and per-user cache directories.
    pub fn discover(gamedata_dir: Option<&Path>, data_dir: Option<&Path>) -> Self {
        let mut candidates: Vec<(PathBuf, bool)> = Vec::new();
        if let Some(p) = gamedata_dir {
            candidates.push((p.to_path_buf(), true));
        }
        if let Some(p) = std::env::var_os("ARKNIGHTS_GAMEDATA_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
        {
            candidates.push((p, true));
        }
        if let Some(p) = data_dir {
            candidates.push((p.to_path_buf(), false));
        }
        if let Some(p) = std::env::var_os("ARKNIGHTS_DATA_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
        {
            candidates.push((p, false));
        }
        if let Some(cache) = default_intel_cache_dir() {
            candidates.push((cache, false));
        }
        if let Some(cache) = ExternalMaaResourceProvider::default_cache_dir() {
            if let Some(parent) = cache.parent() {
                candidates.push((parent.join("gamedata"), false));
            }
            candidates.push((cache, false));
        }

        let mut roots = ResolvedRoots::default();
        for (cand, allow_any_file) in candidates {
            if roots.pack_path.is_none() && roots.excel_dir.is_none() {
                if let Some(pack) = probe_intel_pack(&cand, allow_any_file) {
                    roots.pack_path = Some(pack);
                } else {
                    let (excel, levels) = probe_gamedata(&cand);
                    if excel.is_some() || levels.is_some() {
                        roots.excel_dir = excel;
                        roots.levels_dir = levels;
                    }
                }
            } else if roots.pack_path.is_none()
                && (roots.excel_dir.is_none() || roots.levels_dir.is_none())
            {
                let (excel, levels) = probe_gamedata(&cand);
                if roots.excel_dir.is_none() {
                    roots.excel_dir = excel;
                }
                if roots.levels_dir.is_none() {
                    roots.levels_dir = levels;
                }
            }
            if roots.maa_root.is_none()
                && roots.pack_path.as_deref() != Some(cand.as_path())
                && looks_like_maa_or_pack(&cand)
            {
                roots.maa_root = Some(cand);
            }
        }
        Self {
            roots,
            pack_loaded: false,
            ranges: None,
            characters: None,
            skills: None,
            stages: None,
            enemy_handbook: None,
            enemy_db: None,
            packed_levels: None,
        }
    }

    fn has_full_source(&self) -> bool {
        self.roots.pack_path.is_some() || self.roots.excel_dir.is_some()
    }

    fn ensure_pack_loaded(&mut self) -> io::Result<bool> {
        let Some(ref path) = self.roots.pack_path else {
            return Ok(false);
        };
        if !self.pack_loaded {
            let bytes = fs::read(path)?;
            let pack = pack::RawIntelPack::decode(&bytes)?;
            self.ranges = Some(pack.ranges);
            self.characters = Some(pack.characters);
            self.skills = Some(pack.skills);
            self.stages = Some(pack.stages);
            self.enemy_handbook = Some(pack.enemy_handbook);
            self.enemy_db = Some(pack.enemy_db);
            self.packed_levels = Some(pack.levels);
            self.pack_loaded = true;
        }
        Ok(true)
    }

    pub fn stage_intel(&mut self, query: &str, opts: StageIntelOptions) -> io::Result<StageIntel> {
        if self.has_full_source()
            && let Some(stage_key) = self.resolve_stage_key(query)?
        {
            let entry = &self.stages()?.get(&stage_key).unwrap();
            let stage_id = if entry.stage_id.is_empty() {
                stage_key.clone()
            } else {
                entry.stage_id.clone()
            };
            let code = entry.code.clone();
            let name = entry.name.clone().unwrap_or_default();
            let level_id = entry.level_id.clone();
            let danger_level = entry.danger_level.clone().filter(|s| !s.is_empty());
            let ap_cost = Some(entry.ap_cost);
            let description = entry
                .description
                .as_deref()
                .map(text::strip_rich_text)
                .filter(|s| !s.is_empty());

            if let Some(ref lid) = level_id
                && let Some(level) = self.load_level(lid)?
            {
                return self.build_full_stage_intel(
                    stage_id,
                    code,
                    name,
                    Some(lid.clone()),
                    danger_level,
                    ap_cost,
                    description,
                    level,
                    opts,
                );
            }
            return Ok(StageIntel {
                stage_id,
                code,
                name,
                level_id,
                danger_level,
                ap_cost,
                description,
                detail_level: "metadata_only",
                hint: Some(
                    "Level file not found under gamedata/levels; waves and routes omitted.".into(),
                ),
                width: None,
                height: None,
                options: None,
                terrain: None,
                enemies: Vec::new(),
                waves: None,
                routes: None,
                predefines: Vec::new(),
            });
        }

        // Fallback to stage-pack / MAA overview if full gamedata is unavailable.
        if let Some(ref maa_root) = self.roots.maa_root {
            let mut provider = ExternalMaaResourceProvider::new(maa_root);
            let matched = {
                let index = provider.stage_index()?;
                find_maa_stage(index, query).map(|(key, entry)| {
                    let stage_id = if entry.stage_id.is_empty() {
                        key.clone()
                    } else {
                        entry.stage_id.clone()
                    };
                    (
                        key.clone(),
                        stage_id,
                        entry.code.clone(),
                        entry.name.clone(),
                        (!entry.level_id.is_empty()).then(|| entry.level_id.clone()),
                    )
                })
            };
            if let Some((key, stage_id, code, name, level_id)) = matched {
                let (width, height) = provider
                    .stage(&key)
                    .ok()
                    .map(|s| (Some(s.map.width), Some(s.map.height)))
                    .unwrap_or((None, None));
                return Ok(StageIntel {
                    stage_id,
                    code,
                    name,
                    level_id,
                    danger_level: None,
                    ap_cost: None,
                    description: None,
                    detail_level: "basic",
                    hint: Some(
                        "Set --gamedata-dir or ARKNIGHTS_GAMEDATA_DIR to an ArknightsGameData directory for enemy stats, waves and routes."
                            .into(),
                    ),
                    width,
                    height,
                    options: None,
                terrain: None,
                    enemies: Vec::new(),
                    waves: None,
                    routes: None,
                    predefines: Vec::new(),
                });
            }
        }

        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "stage {query:?} not found; configure --gamedata-dir / ARKNIGHTS_GAMEDATA_DIR or --data-dir"
            ),
        ))
    }

    pub fn operator_intel(
        &mut self,
        query: &str,
        opts: OperatorIntelOptions,
    ) -> io::Result<OperatorIntel> {
        if self.has_full_source()
            && let Some(char_id) = self.resolve_character_id(query)?
        {
            return self.build_full_operator_intel(&char_id, opts);
        }

        // Fallback to MAA battle_data.json if present.
        if let Some(ref maa_root) = self.roots.maa_root {
            let mut provider = ExternalMaaResourceProvider::new(maa_root);
            if let Ok(ops) = provider.operators()
                && let Some((id, op)) = find_maa_operator(ops, query)
            {
                return Ok(OperatorIntel {
                    id: id.clone(),
                    name: op.name.clone(),
                    appellation: None,
                    profession: op.profession.clone(),
                    sub_profession: None,
                    rarity: None,
                    position: None,
                    tags: Vec::new(),
                    trait_description: None,
                    detail_level: "basic",
                    hint: Some(
                        "Set --gamedata-dir or ARKNIGHTS_GAMEDATA_DIR to an ArknightsGameData directory for stats, attack range and skills."
                            .into(),
                    ),
                    evaluated_at: None,
                    stats: None,
                    attack_range_right: None,
                    talents: Vec::new(),
                    skills: Vec::new(),
                });
            }
        }

        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "operator {query:?} not found; configure --gamedata-dir / ARKNIGHTS_GAMEDATA_DIR"
            ),
        ))
    }

    pub fn enemy_intel(&mut self, query: &str, level: i32) -> io::Result<EnemyIntel> {
        if !self.has_full_source() && self.roots.levels_dir.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "enemy intelligence requires --gamedata-dir, ARKNIGHTS_GAMEDATA_DIR, or arknights-mcp sync-intel",
            ));
        }
        let id = self.resolve_enemy_id(query)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("enemy {query:?} not found"),
            )
        })?;
        if let Ok(db) = self.enemy_db()
            && let Some(levels) = db.get(&id)
            && !levels.iter().any(|entry| entry.level == level)
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("enemy {id} has no stat level {level}"),
            ));
        }
        self.build_enemy_intel(&id, level, None)
    }

    pub fn search(
        &mut self,
        query: &str,
        kind: SearchKind,
        limit: usize,
    ) -> io::Result<SearchResult> {
        let limit = limit.clamp(1, 30);
        let needle = query.trim().to_ascii_lowercase();
        let mut stages = Vec::new();
        let mut operators = Vec::new();
        let mut enemies = Vec::new();

        if matches!(kind, SearchKind::All | SearchKind::Stage) {
            if self.has_full_source()
                && let Ok(table) = self.stages()
            {
                let mut scored: Vec<(u8, SearchHit)> = table
                    .iter()
                    .filter(|(k, _)| !k.ends_with("#f#"))
                    .filter_map(|(k, e)| {
                        let id = if e.stage_id.is_empty() {
                            k
                        } else {
                            &e.stage_id
                        };
                        let name = e.name.as_deref().unwrap_or("");
                        let rank = best_match_rank(&needle, &[id, &e.code, name])?;
                        Some((
                            rank,
                            SearchHit {
                                id: id.to_owned(),
                                name: format!("{} {}", e.code, name).trim().to_owned(),
                                extra: e.danger_level.clone().filter(|s| !s.is_empty()),
                            },
                        ))
                    })
                    .collect();
                scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
                stages = scored.into_iter().take(limit).map(|(_, h)| h).collect();
            } else if let Some(ref maa_root) = self.roots.maa_root {
                let mut provider = ExternalMaaResourceProvider::new(maa_root);
                if let Ok(index) = provider.stage_index() {
                    let mut scored: Vec<(u8, SearchHit)> = index
                        .iter()
                        .filter(|(k, _)| !k.ends_with("#f#"))
                        .filter_map(|(k, e)| {
                            let id = if e.stage_id.is_empty() {
                                k
                            } else {
                                &e.stage_id
                            };
                            let rank = best_match_rank(&needle, &[id, &e.code, &e.name])?;
                            Some((
                                rank,
                                SearchHit {
                                    id: id.to_owned(),
                                    name: format!("{} {}", e.code, e.name).trim().to_owned(),
                                    extra: None,
                                },
                            ))
                        })
                        .collect();
                    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
                    stages = scored.into_iter().take(limit).map(|(_, h)| h).collect();
                }
            }
        }

        if matches!(kind, SearchKind::All | SearchKind::Operator) {
            if self.has_full_source()
                && let Ok(table) = self.characters()
            {
                let mut scored: Vec<(u8, SearchHit)> = table
                    .iter()
                    .filter(|(id, c)| {
                        id.starts_with("char_")
                            && !c.is_not_obtainable
                            && c.profession != "TOKEN"
                            && c.profession != "TRAP"
                    })
                    .filter_map(|(id, c)| {
                        let rank = best_match_rank(&needle, &[id, &c.name, &c.appellation])?;
                        Some((
                            rank,
                            SearchHit {
                                id: id.clone(),
                                name: c.name.clone(),
                                extra: Some(format!(
                                    "{}* {} ({})",
                                    parse_rarity(&c.rarity),
                                    c.profession,
                                    c.appellation
                                )),
                            },
                        ))
                    })
                    .collect();
                scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
                operators = scored.into_iter().take(limit).map(|(_, h)| h).collect();
            } else if let Some(ref maa_root) = self.roots.maa_root {
                let mut provider = ExternalMaaResourceProvider::new(maa_root);
                if let Ok(ops) = provider.operators() {
                    let mut scored: Vec<(u8, SearchHit)> = ops
                        .iter()
                        .filter_map(|(id, op)| {
                            let rank = best_match_rank(&needle, &[id, &op.name])?;
                            Some((
                                rank,
                                SearchHit {
                                    id: id.clone(),
                                    name: op.name.clone(),
                                    extra: (!op.profession.is_empty())
                                        .then(|| op.profession.clone()),
                                },
                            ))
                        })
                        .collect();
                    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
                    operators = scored.into_iter().take(limit).map(|(_, h)| h).collect();
                }
            }
        }

        if matches!(kind, SearchKind::All | SearchKind::Enemy) {
            let mut seen_ids = BTreeSet::new();
            let mut scored: Vec<(u8, SearchHit)> = Vec::new();
            if let Ok(handbook) = self.enemy_handbook() {
                for (id, e) in handbook {
                    seen_ids.insert(id.clone());
                    if let Some(rank) = best_match_rank(&needle, &[id, &e.enemy_index, &e.name]) {
                        scored.push((
                            rank,
                            SearchHit {
                                id: id.clone(),
                                name: e.name.clone(),
                                extra: (!e.enemy_level.is_empty()).then(|| e.enemy_level.clone()),
                            },
                        ));
                    }
                }
            }
            if let Ok(db) = self.enemy_db() {
                for (id, levels) in db {
                    if seen_ids.contains(id) {
                        continue;
                    }
                    let base = levels
                        .iter()
                        .find(|l| l.level == 0)
                        .or_else(|| levels.first());
                    let name = base
                        .and_then(|l| l.enemy_data.name.value())
                        .unwrap_or_default();
                    let level_type = base
                        .and_then(|l| l.enemy_data.level_type.value())
                        .map(|v| parse_level_type(&v).to_owned());
                    if let Some(rank) = best_match_rank(&needle, &[id, &name]) {
                        scored.push((
                            rank,
                            SearchHit {
                                id: id.clone(),
                                name: if name.is_empty() { id.clone() } else { name },
                                extra: level_type,
                            },
                        ));
                    }
                }
            }
            scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
            enemies = scored.into_iter().take(limit).map(|(_, h)| h).collect();
        }

        Ok(SearchResult {
            query: query.to_owned(),
            stages,
            operators,
            enemies,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn build_full_stage_intel(
        &mut self,
        stage_id: String,
        code: String,
        name: String,
        level_id: Option<String>,
        danger_level: Option<String>,
        ap_cost: Option<i32>,
        description: Option<String>,
        mut level: RawLevel,
        opts: StageIntelOptions,
    ) -> io::Result<StageIntel> {
        let (width, height) = level.map_data.dimensions();

        level.map_data.compact();
        let terrain = level.map_data.terrain;

        // Count guaranteed vs conditional (random-group) spawns per enemy ID across waves.
        let mut spawn_counts: BTreeMap<String, i32> = BTreeMap::new();
        let mut conditional_counts: BTreeMap<String, i32> = BTreeMap::new();
        for wave in &level.waves {
            for frag in &wave.fragments {
                for act in &frag.actions {
                    if is_spawn_action(&act.action_type)
                        && let Some(key) = act.key.as_deref().filter(|s| !s.is_empty())
                    {
                        let n = act.count.max(1);
                        if act
                            .random_spawn_group_key
                            .as_deref()
                            .is_some_and(|s| !s.is_empty())
                        {
                            *conditional_counts.entry(key.to_owned()).or_default() += n;
                        } else {
                            *spawn_counts.entry(key.to_owned()).or_default() += n;
                        }
                    }
                }
            }
        }

        // Resolve enemy stats using enemyDbRefs (includes per-stage overrides).
        let mut enemies = Vec::new();
        let mut name_map: BTreeMap<String, String> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let any_spawns = !spawn_counts.is_empty() || !conditional_counts.is_empty();
        for db_ref in &level.enemy_db_refs {
            if !seen.insert(db_ref.id.clone()) {
                continue;
            }
            let count = spawn_counts.get(&db_ref.id).copied().unwrap_or(0);
            let conditional_count = conditional_counts.get(&db_ref.id).copied().unwrap_or(0);
            if count == 0 && conditional_count == 0 && any_spawns {
                continue;
            }
            let detail = self
                .build_enemy_intel(&db_ref.id, db_ref.level, db_ref.overwritten_data.as_ref())
                .unwrap_or_else(|_| EnemyIntel {
                    id: db_ref.id.clone(),
                    index: None,
                    name: db_ref.id.clone(),
                    level: db_ref.level,
                    level_type: "normal".into(),
                    apply_way: "unknown".into(),
                    motion: "walk".into(),
                    description: None,
                    damage_type: Vec::new(),
                    mechanic_tags: vec![],
                    stats: EnemyStats::default(),
                    immunities: Vec::new(),
                    talent_blackboard: Vec::new(),
                    abilities: Vec::new(),
                });
            name_map.insert(db_ref.id.clone(), detail.name.clone());
            enemies.push(StageEnemySummary {
                id: detail.id,
                name: detail.name,
                level: detail.level,
                level_type: detail.level_type,
                apply_way: detail.apply_way,
                motion: detail.motion,
                count,
                conditional_count,
                stats: detail.stats,
                mechanic_tags: detail.mechanic_tags,
                abilities: detail.abilities,
            });
        }

        let waves = opts.include_waves.then(|| {
            let mut cursor = 0.0_f64;
            level
                .waves
                .iter()
                .enumerate()
                .map(|(wave_index, wave)| {
                    cursor += wave.pre_delay.max(0.0);
                    let wave_start = cursor;
                    let mut frag_cursor = cursor;
                    let mut spawns = Vec::new();
                    let mut actions = Vec::new();
                    for frag in &wave.fragments {
                        frag_cursor += frag.pre_delay.max(0.0);
                        let mut frag_end = frag_cursor;
                        for act in &frag.actions {
                            let start = frag_cursor + act.pre_delay.max(0.0);
                            let count = act.count.max(1);
                            let end = start + f64::from((count - 1).max(0)) * act.interval.max(0.0);
                            if end > frag_end {
                                frag_end = end;
                            }
                            if !is_spawn_action(&act.action_type) {
                                actions.push(StageAction {
                                    action_type: act.action_type.clone(),
                                    key: act.key.clone(),
                                    count,
                                    interval: round2(act.interval),
                                    start_time_sec: round2(start),
                                });
                                continue;
                            }
                            let Some(key) = act.key.as_deref().filter(|s| !s.is_empty()) else {
                                continue;
                            };
                            let random_group =
                                act.random_spawn_group_key.clone().filter(|s| !s.is_empty());
                            let weight =
                                (random_group.is_some() && act.weight > 0).then_some(act.weight);
                            spawns.push(SpawnEvent {
                                enemy_id: key.to_owned(),
                                enemy_name: name_map
                                    .get(key)
                                    .cloned()
                                    .unwrap_or_else(|| key.to_owned()),
                                count,
                                interval: round2(act.interval),
                                start_time_sec: round2(start),
                                start_frame_30fps: (start * FPS_30).round().max(0.0) as u64,
                                route_index: act.route_index,
                                random_group,
                                weight,
                            });
                        }
                        frag_cursor = frag_end;
                    }
                    cursor = frag_cursor + wave.post_delay.max(0.0);
                    WaveSummary {
                        start_time_sec: round2(wave_start),
                        end_time_sec: round2(frag_cursor),
                        wave_index,
                        pre_delay: round2(wave.pre_delay),
                        post_delay: round2(wave.post_delay),
                        spawns,
                        actions,
                    }
                })
                .collect()
        });

        let to_grid = |pos: RawGridOffset| -> [i32; 2] {
            if height > 0 {
                [pos.col, height - 1 - pos.row]
            } else {
                [pos.col, pos.row]
            }
        };

        let routes = opts.include_routes.then(|| {
            level
                .routes
                .iter()
                .enumerate()
                .filter_map(|(route_index, route)| {
                    let route = route.as_ref()?;
                    let checkpoints = route
                        .checkpoints
                        .iter()
                        .map(|cp| {
                            let kind = parse_checkpoint_type(&cp.kind);
                            let tile = cp
                                .position
                                .filter(|_| !kind.starts_with("wait_"))
                                .map(to_grid);
                            CheckpointSummary {
                                kind,
                                tile,
                                time: (cp.time > 0.0).then(|| round2(cp.time)),
                            }
                        })
                        .collect();
                    Some(RouteSummary {
                        route_index,
                        motion_mode: parse_motion(&route.motion_mode).to_owned(),
                        start: route.start_position.map(to_grid),
                        end: route.end_position.map(to_grid),
                        checkpoints,
                    })
                })
                .collect()
        });

        let mut predefines = Vec::new();
        if let Some(pre) = &level.predefines {
            for inst in &pre.token_insts {
                if let Some(ch) = &inst.inst {
                    predefines.push(PredefineSummary {
                        kind: "token",
                        key: ch.character_key.clone(),
                        alias: inst.alias.clone().filter(|s| !s.is_empty()),
                        hidden: inst.hidden,
                        overlaps_deployable: terrain.as_ref().zip(inst.position.map(to_grid)).map(
                            |(t, pos)| {
                                t.ground_buildable.contains(&pos) || t.high_buildable.contains(&pos)
                            },
                        ),
                        tile: inst.position.map(to_grid),
                    });
                }
            }
            for inst in &pre.character_insts {
                if let Some(ch) = &inst.inst {
                    predefines.push(PredefineSummary {
                        kind: "character",
                        key: ch.character_key.clone(),
                        alias: inst.alias.clone().filter(|s| !s.is_empty()),
                        hidden: inst.hidden,
                        overlaps_deployable: terrain.as_ref().zip(inst.position.map(to_grid)).map(
                            |(t, pos)| {
                                t.ground_buildable.contains(&pos) || t.high_buildable.contains(&pos)
                            },
                        ),
                        tile: inst.position.map(to_grid),
                    });
                }
            }
        }

        Ok(StageIntel {
            stage_id,
            code,
            name,
            level_id,
            danger_level,
            ap_cost,
            description,
            detail_level: "full",
            hint: None,
            width: (width > 0).then_some(width),
            height: (height > 0).then_some(height),
            options: Some(StageOptionsSummary {
                character_limit: level.options.character_limit,
                max_life_point: level.options.max_life_point,
                initial_cost: level.options.initial_cost,
                max_cost: level.options.max_cost,
                cost_increase_time: round2(level.options.cost_increase_time),
            }),
            enemies,
            waves,
            routes,
            terrain: terrain.filter(|_| opts.include_terrain),
            predefines,
        })
    }

    fn build_full_operator_intel(
        &mut self,
        char_id: &str,
        opts: OperatorIntelOptions,
    ) -> io::Result<OperatorIntel> {
        let _ = self.ranges();
        let _ = self.skills();
        let _ = self.characters()?;
        let ch = self
            .characters
            .as_ref()
            .and_then(|m| m.get(char_id))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "character missing"))?;
        let ranges = self.ranges.as_ref();
        let skill_table = self.skills.as_ref();

        let max_elite = ch.phases.len().saturating_sub(1) as u8;
        let elite = opts.elite.map(|e| e.min(max_elite)).unwrap_or(max_elite);
        let phase = ch.phases.get(elite as usize);
        let max_level = phase.map(|p| p.max_level).unwrap_or(1).max(1);
        let level = opts
            .level
            .map(|l| l.clamp(1, max_level))
            .unwrap_or(max_level);
        let skill_level = opts.skill_level.unwrap_or(10).clamp(1, 10);

        let stats = phase.and_then(|p| interpolate_stats(&p.attributes_key_frames, level));
        let attack_range_right = phase
            .and_then(|p| p.range_id.as_deref())
            .and_then(|rid| ranges?.get(rid).cloned());

        let mut talents = Vec::new();
        if let Some(raw_talents) = &ch.talents {
            for t in raw_talents {
                if let Some(candidates) = &t.candidates
                    && let Some(best) = select_talent_candidate(candidates, elite, level)
                {
                    let bb = to_blackboard(&best.blackboard);
                    let t_name = best.name.as_deref().unwrap_or("").trim();
                    let t_desc = best
                        .description
                        .as_deref()
                        .map(|d| text::render_template(d, &bb))
                        .unwrap_or_default();
                    if !t_name.is_empty() || !t_desc.is_empty() {
                        talents.push(TalentSummary {
                            name: t_name.to_owned(),
                            description: t_desc,
                        });
                    }
                }
            }
        }

        let mut skills = Vec::new();
        if let Some(skill_table) = skill_table {
            for (idx, sref) in ch.skills.iter().enumerate() {
                if let Some(cond) = &sref.unlock_cond {
                    let req_phase = parse_phase(&cond.phase);
                    if elite < req_phase || (elite == req_phase && level < cond.level) {
                        continue;
                    }
                }
                let Some(sid) = sref.skill_id.as_deref() else {
                    continue;
                };
                let Some(raw_skill) = skill_table.get(sid) else {
                    continue;
                };
                if raw_skill.levels.is_empty() {
                    continue;
                }
                let lvl_idx = (skill_level as usize)
                    .saturating_sub(1)
                    .min(raw_skill.levels.len() - 1);
                let sl = &raw_skill.levels[lvl_idx];
                let mut bb = to_blackboard(&sl.blackboard);
                bb.entry("duration".into()).or_insert(sl.duration);
                let range_right = sl
                    .range_id
                    .as_deref()
                    .and_then(|rid| ranges?.get(rid).cloned());
                let duration_frames =
                    (sl.duration > 0.0).then(|| (sl.duration * FPS_30).round() as u64);
                let skill_type = parse_skill_type(&sl.skill_type);
                let duration_kind = if skill_type == "passive" {
                    "passive"
                } else if sl.duration < 0.0 {
                    "infinite"
                } else if sl.duration == 0.0 {
                    "instant"
                } else {
                    "timed"
                };
                skills.push(SkillSummary {
                    index: idx + 1,
                    skill_id: sid.to_owned(),
                    name: sl.name.clone(),
                    skill_type,
                    duration_kind,
                    sp_type: parse_sp_type(&sl.sp_data.sp_type),
                    init_sp: sl.sp_data.init_sp,
                    sp_cost: sl.sp_data.sp_cost,
                    max_charge: sl.sp_data.max_charge_time.max(1),
                    duration_sec: round2(sl.duration),
                    duration_frames_30fps: duration_frames,
                    range_right,
                    description: sl
                        .description
                        .as_deref()
                        .map(|d| text::render_template(d, &bb))
                        .unwrap_or_default(),
                });
            }
        }

        let trait_candidate = ch
            .trait_data
            .as_ref()
            .and_then(|t| t.candidates.as_deref())
            .and_then(|c| select_talent_candidate(c, elite, level));
        let trait_description = trait_candidate
            .and_then(|c| c.description.as_deref())
            .filter(|s| !s.is_empty())
            .or(ch.description.as_deref())
            .map(|s| match trait_candidate {
                Some(c) => text::render_template(s, &to_blackboard(&c.blackboard)),
                None => text::strip_rich_text(s),
            })
            .filter(|s| !s.is_empty());
        Ok(OperatorIntel {
            id: char_id.to_owned(),
            name: ch.name.clone(),
            appellation: (!ch.appellation.is_empty()).then(|| ch.appellation.clone()),
            profession: ch.profession.clone(),
            sub_profession: (!ch.sub_profession_id.is_empty())
                .then(|| ch.sub_profession_id.clone()),
            rarity: Some(parse_rarity(&ch.rarity)),
            position: (!ch.position.is_empty()).then(|| ch.position.clone()),
            tags: ch.tag_list.clone().unwrap_or_default(),
            trait_description,
            detail_level: "full",
            hint: None,
            evaluated_at: Some(EvaluatedSpec {
                elite,
                level,
                skill_level,
            }),
            stats,
            attack_range_right,
            talents,
            skills,
        })
    }

    fn build_enemy_intel(
        &mut self,
        id: &str,
        level: i32,
        stage_override: Option<&RawEnemyData>,
    ) -> io::Result<EnemyIntel> {
        let handbook = self.enemy_handbook().ok().and_then(|m| m.get(id)).cloned();
        let mut merged = ResolvedEnemy::default();
        if let Ok(db) = self.enemy_db()
            && let Some(levels) = db.get(id)
        {
            if let Some(base) = levels
                .iter()
                .find(|l| l.level == 0)
                .or_else(|| levels.first())
            {
                merged.apply(&base.enemy_data);
            }
            if level > 0
                && let Some(lvl) = levels.iter().find(|l| l.level == level)
            {
                merged.apply(&lvl.enemy_data);
            }
        }
        if let Some(ov) = stage_override {
            merged.apply(ov);
        }

        let name = if !merged.name.is_empty() {
            merged.name
        } else if let Some(h) = &handbook {
            h.name.clone()
        } else {
            id.to_owned()
        };
        let description = merged
            .description
            .or_else(|| handbook.as_ref().and_then(|h| h.description.clone()))
            .map(|s| text::strip_rich_text(&s))
            .filter(|s| !s.is_empty());
        let abilities: Vec<String> = handbook
            .as_ref()
            .map(|h| {
                h.ability_list
                    .iter()
                    .map(|a| text::strip_rich_text(&a.text))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let level_type = merged
            .level_type
            .or_else(|| {
                handbook
                    .as_ref()
                    .filter(|h| !h.enemy_level.is_empty())
                    .map(|h| h.enemy_level.to_ascii_lowercase())
            })
            .unwrap_or_else(|| "normal".into());

        let mut immunities = Vec::new();
        if merged.stun_immune {
            immunities.push("stun");
        }
        if merged.silence_immune {
            immunities.push("silence");
        }
        if merged.sleep_immune {
            immunities.push("sleep");
        }
        if merged.frozen_immune {
            immunities.push("frozen");
        }
        if merged.levitate_immune {
            immunities.push("levitate");
        }

        let mut tags = BTreeSet::new();
        if merged.motion.as_deref() == Some("fly") {
            tags.insert("flying".to_owned());
        }
        if merged.apply_way.as_deref() == Some("ranged") {
            tags.insert("ranged".to_owned());
        }
        let evidence = abilities
            .iter()
            .map(String::as_str)
            .chain(merged.talent_blackboard.iter().map(|p| p.key.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        for (tag, patterns) in [
            (
                "aoe_splash",
                &[
                    "splash",
                    "溅射",
                    "范围法术伤害",
                    "范围物理伤害",
                    "目标及其周围",
                ][..],
            ),
            ("stealth", &["stealth", "invisible", "隐匿", "隐形"]),
            (
                "unblockable",
                &["unblockable", "cannot be blocked", "无法被阻挡", "不可阻挡"],
            ),
            (
                "revive_or_phase2",
                &["reborn", "revive", "重生", "复活", "第二形态"],
            ),
            (
                "elemental_damage",
                &[
                    "elemental damage",
                    "元素损伤",
                    "凋亡损伤",
                    "灼燃损伤",
                    "侵蚀损伤",
                    "神经损伤",
                ],
            ),
        ] {
            if patterns.iter().any(|p| evidence.contains(p)) {
                tags.insert(tag.to_owned());
            }
        }
        tags.extend(immunities.iter().map(|i| format!("status_immune:{i}")));
        Ok(EnemyIntel {
            mechanic_tags: tags.into_iter().collect(),
            id: id.to_owned(),
            index: handbook
                .as_ref()
                .map(|h| h.enemy_index.clone())
                .filter(|s| !s.is_empty()),
            name,
            level,
            level_type,
            apply_way: merged.apply_way.unwrap_or_else(|| "unknown".into()),
            motion: merged.motion.unwrap_or_else(|| "walk".into()),
            description,
            damage_type: handbook
                .as_ref()
                .map(|h| h.damage_type.clone())
                .unwrap_or_default(),
            stats: merged.stats,
            immunities,
            abilities,
            talent_blackboard: merged.talent_blackboard,
        })
    }

    fn resolve_stage_key(&mut self, query: &str) -> io::Result<Option<String>> {
        let stages = self.stages()?;
        if stages.contains_key(query) {
            return Ok(Some(query.to_owned()));
        }
        let needle = query.trim();
        let lower = needle.to_ascii_lowercase();
        let mut matches: Vec<(&String, &RawStageEntry)> = stages
            .iter()
            .filter(|(k, e)| {
                k.eq_ignore_ascii_case(needle)
                    || e.stage_id.eq_ignore_ascii_case(needle)
                    || e.code.eq_ignore_ascii_case(needle)
                    || e.name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(needle))
                    || e.level_id
                        .as_deref()
                        .is_some_and(|l| l.to_ascii_lowercase() == lower)
            })
            .collect();
        if matches.is_empty() {
            return Ok(None);
        }
        matches.sort_by_key(|(k, _)| {
            let is_challenge = k.ends_with("#f#");
            let variant_rank: u8 = if k.starts_with("main_") {
                0
            } else if k.starts_with("easy_") || k.starts_with("tough_") || k.starts_with("hard_") {
                2
            } else {
                1
            };
            (is_challenge, variant_rank, k.as_str())
        });
        Ok(Some(matches[0].0.clone()))
    }

    fn resolve_character_id(&mut self, query: &str) -> io::Result<Option<String>> {
        let chars = self.characters()?;
        if chars.contains_key(query) {
            return Ok(Some(query.to_owned()));
        }
        let needle = query.trim().to_ascii_lowercase();
        let mut best: Option<(u8, String)> = None;
        for (id, c) in chars {
            let Some(mut rank) = best_match_rank(&needle, &[id, &c.name, &c.appellation]) else {
                continue;
            };
            // Prefer playable operators over tokens/traps on tie.
            if !id.starts_with("char_") || c.is_not_obtainable {
                rank = rank.saturating_add(10);
            }
            if best
                .as_ref()
                .is_none_or(|(r, prev)| rank < *r || (rank == *r && id < prev))
            {
                best = Some((rank, id.clone()));
            }
        }
        Ok(best.map(|(_, id)| id))
    }

    fn resolve_enemy_id(&mut self, query: &str) -> io::Result<Option<String>> {
        if let Ok(db) = self.enemy_db()
            && db.contains_key(query)
        {
            return Ok(Some(query.to_owned()));
        }
        let needle = query.trim().to_ascii_lowercase();
        if let Ok(handbook) = self.enemy_handbook() {
            let mut best: Option<(u8, String)> = None;
            for (id, e) in handbook {
                let Some(rank) = best_match_rank(&needle, &[id, &e.enemy_index, &e.name]) else {
                    continue;
                };
                if best
                    .as_ref()
                    .is_none_or(|(r, prev)| rank < *r || (rank == *r && id < prev))
                {
                    best = Some((rank, id.clone()));
                }
            }
            if let Some((_, id)) = best {
                return Ok(Some(id));
            }
        }
        if let Ok(db) = self.enemy_db() {
            for (id, levels) in db {
                let name = levels
                    .first()
                    .and_then(|l| l.enemy_data.name.value())
                    .unwrap_or_default();
                if best_match_rank(&needle, &[id, &name]).is_some() {
                    return Ok(Some(id.clone()));
                }
            }
        }
        Ok(None)
    }

    fn load_level(&mut self, level_id: &str) -> io::Result<Option<RawLevel>> {
        if self.ensure_pack_loaded()? {
            let norm = level_id
                .trim_start_matches(['/', '\\'])
                .to_ascii_lowercase();
            let Some(raw) = self
                .packed_levels
                .as_ref()
                .and_then(|m| m.get(&norm).or_else(|| m.get(level_id)))
            else {
                return Ok(None);
            };
            return serde_json::from_str(raw.get()).map(Some).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("{level_id}: {e}"))
            });
        }
        let Some(ref levels_dir) = self.roots.levels_dir else {
            return Ok(None);
        };
        let rel = format!("{}.json", level_id.trim_start_matches(['/', '\\']));
        let direct = levels_dir.join(&rel);
        let lower = levels_dir.join(rel.to_ascii_lowercase());
        let path = if direct.is_file() {
            direct
        } else if lower.is_file() {
            lower
        } else {
            return Ok(None);
        };
        let bytes = fs::read(&path)?;
        serde_json::from_slice(&bytes).map(Some).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", path.display()),
            )
        })
    }

    fn ranges(&mut self) -> io::Result<&BTreeMap<String, Vec<[i32; 2]>>> {
        if self.ensure_pack_loaded()? {
            return Ok(self.ranges.as_ref().unwrap());
        }
        if self.ranges.is_none() {
            let path = self.excel_file("range_table.json")?;
            let raw: BTreeMap<String, RawRange> = read_json(&path)?;
            let map = raw
                .into_iter()
                .map(|(k, v)| {
                    // Convert ArknightsGameData (row=up, col=right) to GridPos offset (dx=col, dy=-row).
                    let grids = v.grids.into_iter().map(|g| [g.col, -g.row]).collect();
                    (k, grids)
                })
                .collect();
            self.ranges = Some(map);
        }
        Ok(self.ranges.as_ref().unwrap())
    }

    fn characters(&mut self) -> io::Result<&BTreeMap<String, RawCharacter>> {
        if self.ensure_pack_loaded()? {
            return Ok(self.characters.as_ref().unwrap());
        }
        if self.characters.is_none() {
            let path = self.excel_file("character_table.json")?;
            self.characters = Some(read_json(&path)?);
        }
        Ok(self.characters.as_ref().unwrap())
    }

    fn skills(&mut self) -> io::Result<&BTreeMap<String, RawSkill>> {
        if self.ensure_pack_loaded()? {
            return Ok(self.skills.as_ref().unwrap());
        }
        if self.skills.is_none() {
            let path = self.excel_file("skill_table.json")?;
            self.skills = Some(read_json(&path)?);
        }
        Ok(self.skills.as_ref().unwrap())
    }

    fn stages(&mut self) -> io::Result<&BTreeMap<String, RawStageEntry>> {
        if self.ensure_pack_loaded()? {
            return Ok(self.stages.as_ref().unwrap());
        }
        if self.stages.is_none() {
            let path = self.excel_file("stage_table.json")?;
            let file: RawStageTable = read_json(&path)?;
            self.stages = Some(file.stages);
        }
        Ok(self.stages.as_ref().unwrap())
    }

    fn enemy_handbook(&mut self) -> io::Result<&BTreeMap<String, RawEnemyHandbookEntry>> {
        if self.ensure_pack_loaded()? {
            return Ok(self.enemy_handbook.as_ref().unwrap());
        }
        if self.enemy_handbook.is_none() {
            let path = self.excel_file("enemy_handbook_table.json")?;
            let file: RawEnemyHandbookFile = read_json(&path)?;
            let entries = if let Some(map) = file.enemy_data {
                map
            } else {
                file.flat
                    .into_iter()
                    .filter_map(|(k, v)| {
                        serde_json::from_value::<RawEnemyHandbookEntry>(v)
                            .ok()
                            .map(|e| (k, e))
                    })
                    .collect()
            };
            self.enemy_handbook = Some(entries);
        }
        Ok(self.enemy_handbook.as_ref().unwrap())
    }

    fn enemy_db(&mut self) -> io::Result<&BTreeMap<String, Vec<RawEnemyDbLevel>>> {
        if self.ensure_pack_loaded()? {
            return Ok(self.enemy_db.as_ref().unwrap());
        }
        if self.enemy_db.is_none() {
            let levels_dir = self.roots.levels_dir.as_ref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "gamedata/levels/enemydata/enemy_database.json not found",
                )
            })?;
            let path = levels_dir.join("enemydata").join("enemy_database.json");
            let file: RawEnemyDatabase = read_json(&path)?;
            let map = file
                .enemies
                .into_iter()
                .map(|item| (item.key, item.value))
                .collect();
            self.enemy_db = Some(map);
        }
        Ok(self.enemy_db.as_ref().unwrap())
    }

    fn excel_file(&self, name: &str) -> io::Result<PathBuf> {
        let dir = self.roots.excel_dir.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "gamedata/excel/{name} not found; set --gamedata-dir or ARKNIGHTS_GAMEDATA_DIR"
                ),
            )
        })?;
        Ok(dir.join(name))
    }
}

#[derive(Default)]
struct ResolvedEnemy {
    talent_blackboard: Vec<EnemyTalentParameter>,
    name: String,
    description: Option<String>,
    level_type: Option<String>,
    apply_way: Option<String>,
    motion: Option<String>,
    stats: EnemyStats,
    stun_immune: bool,
    silence_immune: bool,
    sleep_immune: bool,
    frozen_immune: bool,
    levitate_immune: bool,
}

impl ResolvedEnemy {
    fn apply(&mut self, data: &RawEnemyData) {
        if let Some(params) = &data.talent_blackboard {
            self.talent_blackboard.clone_from(params);
        }
        if let Some(v) = data.name.value() {
            self.name = v;
        }
        if let Some(v) = data.description.value() {
            self.description = Some(v);
        }
        if let Some(v) = data.level_type.value() {
            self.level_type = Some(parse_level_type(&v).to_owned());
        }
        if let Some(v) = data.apply_way.value() {
            self.apply_way = Some(parse_apply_way(&v).to_owned());
        }
        if let Some(v) = data.motion.value() {
            self.motion = Some(parse_motion(&v).to_owned());
        }
        if let Some(v) = data.life_point_reduce.value() {
            self.stats.life_point_reduce = v;
        }
        if let Some(v) = data.range_radius.value() {
            self.stats.range_radius = round2(v);
        }
        let a = &data.attributes;
        if let Some(v) = a.max_hp.value() {
            self.stats.max_hp = v.round() as i64;
        }
        if let Some(v) = a.atk.value() {
            self.stats.atk = v.round() as i64;
        }
        if let Some(v) = a.def.value() {
            self.stats.def = v.round() as i64;
        }
        if let Some(v) = a.magic_resistance.value() {
            self.stats.magic_resistance = round2(v);
        }
        if let Some(v) = a.move_speed.value() {
            self.stats.move_speed = round2(v);
        }
        if let Some(v) = a.base_attack_time.value() {
            self.stats.base_attack_time = round2(v);
        }
        if let Some(v) = a.mass_level.value() {
            self.stats.mass_level = v;
        }
        if let Some(v) = a.stun_immune.value() {
            self.stun_immune = v;
        }
        if let Some(v) = a.silence_immune.value() {
            self.silence_immune = v;
        }
        if let Some(v) = a.sleep_immune.value() {
            self.sleep_immune = v;
        }
        if let Some(v) = a.frozen_immune.value() {
            self.frozen_immune = v;
        }
        if let Some(v) = a.levitate_immune.value() {
            self.levitate_immune = v;
        }
    }
}

fn probe_intel_pack(path: &Path, allow_any_file: bool) -> Option<PathBuf> {
    if path.is_file() {
        let name = path.file_name()?.to_string_lossy();
        if name.starts_with("stage-pack") {
            return None;
        }
        if name.starts_with("intel-pack")
            || (allow_any_file && (name.ends_with(".json.gz") || name.ends_with(".json")))
        {
            return Some(path.to_path_buf());
        }
        return None;
    }
    [INTEL_PACK_FILENAME, "intel-pack.json"]
        .iter()
        .map(|name| path.join(name))
        .find(|p| p.is_file())
}

pub(super) fn probe_gamedata(root: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    if !root.is_dir() {
        return (None, None);
    }
    if root.join("character_table.json").is_file() || root.join("stage_table.json").is_file() {
        let levels = root
            .parent()
            .map(|p| p.join("levels"))
            .filter(|p| p.is_dir());
        return (Some(root.to_path_buf()), levels);
    }
    let candidates = [
        root.to_path_buf(),
        root.join("gamedata"),
        root.join("zh_CN").join("gamedata"),
        root.join("en_US").join("gamedata"),
        root.join("ja_JP").join("gamedata"),
        root.join("ko_KR").join("gamedata"),
    ];
    for base in candidates {
        let excel = base.join("excel");
        let levels = base.join("levels");
        let has_excel = excel.is_dir()
            && (excel.join("character_table.json").is_file()
                || excel.join("stage_table.json").is_file()
                || excel.join("enemy_handbook_table.json").is_file());
        let has_levels = levels.is_dir();
        if has_excel || has_levels {
            return (has_excel.then_some(excel), has_levels.then_some(levels));
        }
    }
    (None, None)
}

fn looks_like_maa_or_pack(path: &Path) -> bool {
    if path.is_file() {
        return path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| !n.starts_with("intel-pack"));
    }
    path.join("battle_data.json").is_file()
        || path.join("overview.json").is_file()
        || path
            .join("Arknights-Tile-Pos")
            .join("overview.json")
            .is_file()
        || path.join(crate::data::PACK_FILENAME).is_file()
        || path.join("stage-pack.json").is_file()
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    let bytes = fs::read(path)?;
    serde_json::from_slice(&bytes).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", path.display()),
        )
    })
}

fn to_blackboard(entries: &[RawBlackboardEntry]) -> BTreeMap<String, f64> {
    entries
        .iter()
        .map(|e| (e.key.to_ascii_lowercase(), e.value))
        .collect()
}

fn interpolate_stats(frames: &[RawAttrKeyFrame], level: u32) -> Option<OperatorStats> {
    let first = frames.first()?;
    let last = frames.last()?;
    let ratio = if last.level <= first.level {
        1.0
    } else {
        f64::from(level.saturating_sub(first.level)) / f64::from(last.level - first.level)
    }
    .clamp(0.0, 1.0);
    let lerp = |a: f64, b: f64| a + (b - a) * ratio;
    let a = &first.data;
    let b = &last.data;
    Some(OperatorStats {
        max_hp: lerp(a.max_hp, b.max_hp).round() as i64,
        atk: lerp(a.atk, b.atk).round() as i64,
        def: lerp(a.def, b.def).round() as i64,
        magic_resistance: round2(lerp(a.magic_resistance, b.magic_resistance)),
        cost: a.cost,
        block_cnt: a.block_cnt,
        base_attack_time: round2(a.base_attack_time),
        respawn_time: a.respawn_time,
    })
}

fn select_talent_candidate(
    candidates: &[RawTalentCandidate],
    elite: u8,
    level: u32,
) -> Option<&RawTalentCandidate> {
    candidates
        .iter()
        .filter(|c| c.required_potential_rank <= 0)
        .rfind(|c| {
            c.unlock_condition.as_ref().is_none_or(|u| {
                let req_phase = parse_phase(&u.phase);
                elite > req_phase || (elite == req_phase && level >= u.level)
            })
        })
}

fn find_maa_stage<'a>(
    index: &'a BTreeMap<String, crate::data::StageEntry>,
    query: &str,
) -> Option<(&'a String, &'a crate::data::StageEntry)> {
    if let Some((k, v)) = index.get_key_value(query) {
        return Some((k, v));
    }
    let mut matches: Vec<_> = index
        .iter()
        .filter(|(k, e)| {
            k.eq_ignore_ascii_case(query)
                || e.stage_id.eq_ignore_ascii_case(query)
                || e.code.eq_ignore_ascii_case(query)
                || e.name.eq_ignore_ascii_case(query)
                || e.level_id.eq_ignore_ascii_case(query)
        })
        .collect();
    matches.sort_by_key(|(k, _)| k.ends_with("#f#"));
    matches.first().copied()
}

fn find_maa_operator<'a>(
    ops: &'a BTreeMap<String, crate::data::Operator>,
    query: &str,
) -> Option<(&'a String, &'a crate::data::Operator)> {
    if let Some((k, v)) = ops.get_key_value(query) {
        return Some((k, v));
    }
    let needle = query.trim().to_ascii_lowercase();
    ops.iter()
        .filter_map(|(id, op)| best_match_rank(&needle, &[id, &op.name]).map(|r| (r, id, op)))
        .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)))
        .map(|(_, id, op)| (id, op))
}

fn best_match_rank(needle: &str, fields: &[&str]) -> Option<u8> {
    if needle.is_empty() {
        return Some(3);
    }
    let mut best = None;
    for field in fields {
        if field.is_empty() {
            continue;
        }
        let lower = field.to_ascii_lowercase();
        let rank = if lower == needle {
            0
        } else if lower.starts_with(needle) {
            1
        } else if lower.contains(needle) {
            2
        } else {
            continue;
        };
        if best.is_none_or(|b| rank < b) {
            best = Some(rank);
        }
    }
    best
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn nullable_stage_codes_and_route_checkpoints() {
        let stage: RawStageEntry = serde_json::from_value(json!({"code":null})).unwrap();
        let route: RawRoute = serde_json::from_value(json!({"checkpoints":null})).unwrap();
        assert!(stage.code.is_empty());
        assert!(route.checkpoints.is_empty());
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "arknights-intel-{}-{}-{label}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_fixture_gamedata(root: &Path) {
        let gd = root.join("zh_CN").join("gamedata");
        let excel = gd.join("excel");
        let levels = gd.join("levels");
        fs::create_dir_all(levels.join("obt/main")).unwrap();
        fs::create_dir_all(levels.join("enemydata")).unwrap();
        fs::create_dir_all(&excel).unwrap();

        fs::write(
            excel.join("range_table.json"),
            json!({
                "1-1": { "grids": [{ "row": 0, "col": 0 }, { "row": 0, "col": 1 }, { "row": 1, "col": 1 }] }
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            excel.join("character_table.json"),
            json!({
                "char_151_myrtle": {
                    "name": "桃金娘",
                    "appellation": "Myrtle",
                    "trait": {"candidates":[
                        {"unlockCondition":{"phase":0,"level":1},"overrideDescripton":"base {amount:0.0%}","blackboard":[{"key":"amount","value":0.125}]},
                        {"unlockCondition":{"phase":1,"level":1},"overrideDescripton":"<@test>elite</> {amount:0}","blackboard":[{"key":"amount","value":7.0}]}
                    ]},
                    "description": "阻挡数1，技能发动期间<@ba.kw>阻挡数变为0</>",
                    "profession": "PIONEER",
                    "subProfessionId": "bearer",
                    "rarity": "TIER_4",
                    "position": "MELEE",
                    "tagList": ["费用回复", "治疗"],
                    "phases": [
                        {
                            "rangeId": "1-1",
                            "maxLevel": 45,
                            "attributesKeyFrames": [
                                { "level": 1, "data": { "maxHp": 700, "atk": 200, "def": 100, "magicResistance": 0, "cost": 8, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } },
                                { "level": 45, "data": { "maxHp": 1000, "atk": 350, "def": 180, "magicResistance": 0, "cost": 8, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } }
                            ]
                        },
                        {
                            "rangeId": "1-1",
                            "maxLevel": 70,
                            "attributesKeyFrames": [
                                { "level": 1, "data": { "maxHp": 1200, "atk": 400, "def": 220, "magicResistance": 0, "cost": 10, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } },
                                { "level": 70, "data": { "maxHp": 1565, "atk": 520, "def": 300, "magicResistance": 0, "cost": 10, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } }
                            ]
                        }
                    ],
                    "skills": [{ "skillId": "skchr_myrtle_1" }],
                    "talents": [{
                        "candidates": [{
                            "name": "如沐春风",
                            "description": "在场时所有【先锋】干员每秒回复<@ba.vup>{hp_recovery_per_sec}</>点生命",
                            "requiredPotentialRank": 0,
                            "unlockCondition": { "phase": "PHASE_1", "level": 1 },
                            "blackboard": [{ "key": "hp_recovery_per_sec", "value": 25.0 }]
                        }]
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            excel.join("skill_table.json"),
            json!({
                "skchr_myrtle_1": {
                    "levels": [
                        {
                            "name": "支援号令·β型",
                            "description": "停止攻击，持续时间内逐渐回复<@ba.vup>{cost}</>点费用",
                            "skillType": "MANUAL",
                            "duration": 8.0,
                            "spData": { "spType": "INCREASE_WITH_TIME", "spCost": 28, "initSp": 10, "maxChargeTime": 1 },
                            "blackboard": [{ "key": "cost", "value": 14.0 }]
                        },
                        {
                            "name": "支援号令·β型",
                            "description": "持续{duration}秒，回复{cost}点费用",
                            "skillType": "MANUAL",
                            "duration": 8.0,
                            "spData": { "spType": "INCREASE_WITH_TIME", "spCost": 22, "initSp": 13, "maxChargeTime": 1 },
                            "blackboard": [{ "key": "cost", "value": 14.0 }]
                        }
                    ]
                }
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            excel.join("enemy_handbook_table.json"),
            json!({
                "enemyData": {
                    "enemy_1000_gopro": {
                        "enemyId": "enemy_1000_gopro",
                        "enemyIndex": "O1",
                        "name": "源石虫",
                        "description": "常见的感染生物",
                        "enemyLevel": "NORMAL",
                        "damageType": ["PHYSIC"],
                        "abilityList": [{ "text": "数量众多" }]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            levels.join("enemydata/enemy_database.json"),
            json!({
                "enemies": [{
                    "Key": "enemy_1000_gopro",
                    "Value": [{
                        "level": 0,
                        "enemyData": {
                            "name": { "m_defined": true, "m_value": "源石虫" },
                            "levelType": { "m_defined": true, "m_value": "NORMAL" },
                            "applyWay": { "m_defined": true, "m_value": "MELEE" },
                            "motion": { "m_defined": true, "m_value": "WALK" },
                            "lifePointReduce": { "m_defined": true, "m_value": 1 },
                            "rangeRadius": { "m_defined": true, "m_value": -1.0 },
                            "talentBlackboard": [{"key":"phase.duration","value":4.5,"valueStr":null}],
                            "attributes": {
                                "maxHp": { "m_defined": true, "m_value": 550.0 },
                                "atk": { "m_defined": true, "m_value": 130.0 },
                                "def": { "m_defined": true, "m_value": 0.0 },
                                "magicResistance": { "m_defined": true, "m_value": 0.0 },
                                "moveSpeed": { "m_defined": true, "m_value": 1.0 },
                                "baseAttackTime": { "m_defined": true, "m_value": 1.7 },
                                "massLevel": { "m_defined": true, "m_value": 0 },
                                "stunImmune": { "m_defined": true, "m_value": false }
                            }
                        }
                    }]
                }]
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            excel.join("stage_table.json"),
            json!({
                "stages": {
                    "main_01-07": {
                        "stageId": "main_01-07",
                        "levelId": "Obt/Main/level_main_01-07",
                        "code": "1-7",
                        "name": "暴君",
                        "dangerLevel": "Lv.10",
                        "apCost": 6,
                        "description": "固源岩产出关卡"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            levels.join("obt/main/level_main_01-07.json"),
            json!({
                "options": {
                    "characterLimit": 8,
                    "maxLifePoint": 3,
                    "initialCost": 10,
                    "maxCost": 99,
                    "costIncreaseTime": 1.0
                },
                "mapData": {
                    "map": [
                        [0, 1, 2, 3],
                        [0, 1, 2, 3],
                        [0, 1, 2, 3]
                    ]
                },
                "enemyDbRefs": [{
                    "id": "enemy_1000_gopro",
                    "level": 0,
                    "overwrittenData": {
                        "attributes": { "maxHp": { "m_defined": true, "m_value": 800.0 } }
                    }
                }],
                "routes": [{
                    "motionMode": "WALK",
                    "startPosition": { "row": 2, "col": 0 },
                    "endPosition": { "row": 0, "col": 3 },
                    "checkpoints": [
                        { "type": "MOVE", "time": 0.0, "position": { "row": 1, "col": 2 } },
                        { "type": "WAIT_FOR_SECONDS", "time": 2.5, "position": { "row": 1, "col": 2 } }
                    ]
                }],
                "waves": [{
                    "preDelay": 2.0,
                    "postDelay": 1.0,
                    "fragments": [{
                        "preDelay": 1.0,
                        "actions": [{
                            "actionType": "SPAWN",
                            "key": "enemy_1000_gopro",
                            "count": 3,
                            "preDelay": 0.5,
                            "interval": 2.0,
                            "routeIndex": 0
                        }, {"actionType":"ACTIVATE_PREDEFINED","key":"fixture#1","count":2,"preDelay":3,"interval":4}]
                    }, {"actions":[{"actionType":"SPAWN","key":"enemy_1000_gopro","count":1,"routeIndex":0}]}]
                }]
            })
            .to_string(),
        )
        .unwrap();
    }

    #[test]
    fn resolves_stage_operator_enemy_and_search_from_gamedata() {
        let dir = temp_dir("full");
        write_fixture_gamedata(&dir);
        let mut provider = IntelProvider::discover(Some(&dir), None);

        let stage = provider
            .stage_intel("1-7", StageIntelOptions::default())
            .unwrap();
        assert_eq!(stage.stage_id, "main_01-07");
        assert_eq!(stage.detail_level, "full");
        assert_eq!(stage.width, Some(4));
        assert_eq!(stage.height, Some(3));
        assert_eq!(stage.enemies.len(), 1);
        assert_eq!(stage.enemies[0].stats.max_hp, 800);
        assert_eq!(stage.enemies[0].count, 4);
        let waves = stage.waves.unwrap();
        assert_eq!(waves[0].spawns[0].start_time_sec, 3.5);
        assert_eq!(waves[0].spawns[0].start_frame_30fps, 105);
        assert_eq!(waves[0].actions[0].key.as_deref(), Some("fixture#1"));
        assert_eq!(waves[0].actions[0].start_time_sec, 6.0);
        assert_eq!(waves[0].spawns[1].start_time_sec, 10.0);
        let routes = stage.routes.unwrap();
        // height=3: row=2 -> y=0, row=0 -> y=2
        assert_eq!(routes[0].start, Some([0, 0]));
        assert_eq!(routes[0].end, Some([3, 2]));
        assert_eq!(routes[0].checkpoints[0].tile, Some([2, 1]));
        assert_eq!(routes[0].checkpoints[1].tile, None);
        assert_eq!(routes[0].checkpoints[1].time, Some(2.5));

        let op = provider
            .operator_intel("桃金娘", OperatorIntelOptions::default())
            .unwrap();
        assert_eq!(op.id, "char_151_myrtle");
        assert_eq!(op.trait_description.as_deref(), Some("elite 7"));
        let base = provider
            .operator_intel(
                "Myrtle",
                OperatorIntelOptions {
                    elite: Some(0),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(base.trait_description.as_deref(), Some("base 12.5%"));
        assert_eq!(op.stats.as_ref().unwrap().max_hp, 1565);
        assert_eq!(op.attack_range_right, Some(vec![[0, 0], [1, 0], [1, -1]]));
        assert_eq!(
            op.talents[0].description,
            "在场时所有【先锋】干员每秒回复25点生命"
        );
        assert_eq!(op.skills[0].sp_cost, 22);
        assert_eq!(op.skills[0].description, "持续8秒，回复14点费用");

        let enemy = provider.enemy_intel("源石虫", 0).unwrap();
        assert_eq!(enemy.id, "enemy_1000_gopro");
        assert_eq!(enemy.stats.max_hp, 550);
        assert_eq!(enemy.talent_blackboard[0].value, 4.5);
        assert!(provider.enemy_intel("源石虫", 2).is_err());

        let found = provider.search("桃", SearchKind::All, 10).unwrap();
        assert_eq!(found.operators.len(), 1);
        assert_eq!(found.operators[0].id, "char_151_myrtle");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pack_and_install_intel_filters_and_serves_full_intel() {
        let dir = temp_dir("pack");
        write_fixture_gamedata(&dir);
        let excel = dir.join("zh_CN").join("gamedata").join("excel");
        // Several stage IDs can share one level, including a challenge variant.
        fs::write(
            excel.join("stage_table.json"),
            json!({
                "stages": {
                    "main_01-07": {
                        "stageId": "main_01-07",
                        "levelId": "Obt/Main/level_main_01-07",
                        "code": "1-7",
                        "name": "暴君",
                        "apCost": 6
                    },
                    "main_01-07#f#": {
                        "levelId": "Obt/Main/level_main_01-07", "code":"1-7"
                    },
                    "guide_fixture": {
                        "levelId": "Obt/Main/level_main_01-07", "code":null
                    },
                    "main_01-08_story": {
                        "stageId": "main_01-08_story",
                        "levelId": "Obt/Main/level_main_01-07",
                        "code": "1-8",
                        "name": "剧情",
                        "isStoryOnly": true
                    },
                    "roguelike_01": {
                        "stageId": "roguelike_01",
                        "levelId": "Obt/Main/level_main_01-07",
                        "code": "RL-1",
                        "name": "肉鸽"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let out_pack = dir.join("dist").join(INTEL_PACK_FILENAME);
        let out_manifest = dir.join("dist").join("manifest.json");
        let opts = IntelPackOptions {
            stage_prefixes: vec!["main_".into(), "guide_".into()],
            include_unobtainable: false,
        };
        let manifest =
            pack_intel_directory(&dir, &out_pack, Some(&out_manifest), "test-source", &opts)
                .unwrap();
        assert_eq!(manifest.stage_count, 3);
        assert_eq!(manifest.level_count, 1);
        assert_eq!(manifest.operator_count, 1);
        assert_eq!(manifest.enemy_count, 1);

        let install_dir = dir.join("installed");
        let pack_bytes = fs::read(&out_pack).unwrap();
        let manifest_bytes = fs::read(&out_manifest).unwrap();
        let installed = install_intel_pack(
            &pack_bytes,
            Some(&manifest.sha256),
            Some(&manifest_bytes),
            &install_dir,
        )
        .unwrap();
        assert_eq!(installed.sha256, manifest.sha256);

        let mut provider = IntelProvider::discover(Some(&install_dir), None);
        let guide = provider
            .stage_intel("guide_fixture", StageIntelOptions::default())
            .unwrap();
        assert_eq!(guide.detail_level, "full");
        assert!(guide.code.is_empty());
        assert_eq!(
            provider.enemy_intel("源石虫", 0).unwrap().talent_blackboard[0].key,
            "phase.duration"
        );
        let stage = provider
            .stage_intel("1-7", StageIntelOptions::default())
            .unwrap();
        assert_eq!(stage.detail_level, "full");
        assert_eq!(stage.width, Some(4));
        assert_eq!(stage.height, Some(3));
        assert_eq!(stage.enemies[0].stats.max_hp, 800);
        assert!(
            provider
                .stage_intel("roguelike_01", StageIntelOptions::default())
                .is_err()
        );
        let op = provider
            .operator_intel("桃金娘", OperatorIntelOptions::default())
            .unwrap();
        assert_eq!(op.attack_range_right, Some(vec![[0, 0], [1, 0], [1, -1]]));
        assert_eq!(op.trait_description.as_deref(), Some("elite 7"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cross_review_regressions_unlock_random_hidden_variants_and_db_search() {
        let dir = temp_dir("cross-review");
        write_fixture_gamedata(&dir);
        let gd = dir.join("zh_CN").join("gamedata");
        let excel = gd.join("excel");
        let levels = gd.join("levels");

        // 1. Add a locked S2 requiring PHASE_1 on Myrtle.
        fs::write(
            excel.join("character_table.json"),
            json!({
                "char_151_myrtle": {
                    "name": "桃金娘",
                    "appellation": "Myrtle",
                    "profession": "PIONEER",
                    "rarity": "TIER_4",
                    "position": "MELEE",
                    "phases": [
                        { "rangeId": "1-1", "maxLevel": 45, "attributesKeyFrames": [{ "level": 1, "data": { "maxHp": 700, "atk": 200, "def": 100, "cost": 8, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } }] },
                        { "rangeId": "1-1", "maxLevel": 70, "attributesKeyFrames": [{ "level": 1, "data": { "maxHp": 1200, "atk": 400, "def": 220, "cost": 10, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } }] }
                    ],
                    "skills": [
                        { "skillId": "skchr_myrtle_1", "unlockCond": { "phase": "PHASE_0", "level": 1 } },
                        { "skillId": "skchr_myrtle_2", "unlockCond": { "phase": "PHASE_1", "level": 1 } }
                    ]
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            excel.join("skill_table.json"),
            json!({
                "skchr_myrtle_1": {
                    "levels": [{ "name": "S1", "description": "d1", "skillType": "MANUAL", "duration": 8.0, "spData": { "spType": "INCREASE_WITH_TIME", "spCost": 22, "initSp": 13, "maxChargeTime": 1 }, "blackboard": [] }]
                },
                "skchr_myrtle_2": {
                    "levels": [{ "name": "S2", "description": "d2", "skillType": "MANUAL", "duration": 16.0, "spData": { "spType": "INCREASE_WITH_TIME", "spCost": 24, "initSp": 12, "maxChargeTime": 1 }, "blackboard": [] }]
                }
            })
            .to_string(),
        )
        .unwrap();

        // 2. Add a DB-only enemy not present in enemy_handbook_table.
        fs::write(
            levels.join("enemydata/enemy_database.json"),
            json!({
                "enemies": [
                    {
                        "Key": "enemy_1000_gopro",
                        "Value": [{ "level": 0, "enemyData": { "name": { "m_defined": true, "m_value": "源石虫" }, "attributes": { "maxHp": { "m_defined": true, "m_value": 550.0 } } } }]
                    },
                    {
                        "Key": "enemy_5027_amotfd",
                        "Value": [{ "level": 0, "enemyData": { "name": { "m_defined": true, "m_value": "数据库独有怪" }, "attributes": { "maxHp": { "m_defined": true, "m_value": 1200.0 } } } }]
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        // 3. Add easy_ vs main_ stage code variants and a random spawn group + hidden predefine.
        fs::write(
            excel.join("stage_table.json"),
            json!({
                "stages": {
                    "easy_10-01": { "stageId": "easy_10-01", "levelId": "Obt/Main/level_main_01-07", "code": "10-2", "name": "体验", "apCost": 0 },
                    "main_10-01": { "stageId": "main_10-01", "levelId": "Obt/Main/level_main_01-07", "code": "10-2", "name": "标准", "apCost": 21 }
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            levels.join("obt/main/level_main_01-07.json"),
            json!({
                "options": { "characterLimit": 8, "maxLifePoint": 3, "initialCost": 10, "maxCost": 99, "costIncreaseTime": 1.0 },
                "mapData": { "map": [[0, 0], [0, 0]] },
                "enemyDbRefs": [
                    { "id": "enemy_1000_gopro", "level": 0 },
                    { "id": "enemy_5027_amotfd", "level": 0 }
                ],
                "routes": [{ "motionMode": "WALK", "startPosition": { "row": 1, "col": 0 }, "endPosition": { "row": 0, "col": 1 }, "checkpoints": [] }],
                "waves": [{
                    "preDelay": 0.0,
                    "postDelay": 0.0,
                    "fragments": [{
                        "preDelay": 0.0,
                        "actions": [
                            { "actionType": "SPAWN", "key": "enemy_1000_gopro", "count": 2, "preDelay": 0.0, "interval": 1.0, "routeIndex": 0 },
                            { "actionType": "SPAWN", "key": "enemy_5027_amotfd", "count": 3, "preDelay": 1.0, "interval": 1.0, "routeIndex": 0, "randomSpawnGroupKey": "r1", "weight": 50 }
                        ]
                    }]
                }],
                "predefines": {
                    "characterInsts": [{ "position": { "row": 0, "col": 0 }, "alias": "amiya", "hidden": true, "inst": { "characterKey": "char_002_amiya" } }]
                }
            })
            .to_string(),
        )
        .unwrap();

        let mut provider = IntelProvider::discover(Some(&dir), None);

        // Skill unlockCond: elite 0 only sees S1; elite 1 sees S1 + S2.
        let op_e0 = provider
            .operator_intel(
                "桃金娘",
                OperatorIntelOptions {
                    elite: Some(0),
                    level: Some(1),
                    skill_level: Some(1),
                },
            )
            .unwrap();
        assert_eq!(op_e0.skills.len(), 1);
        assert_eq!(op_e0.skills[0].index, 1);
        let op_e1 = provider
            .operator_intel("桃金娘", OperatorIntelOptions::default())
            .unwrap();
        assert_eq!(op_e1.skills.len(), 2);

        // Stage code "10-2" prefers main_10-01 over easy_10-01.
        let stage = provider
            .stage_intel("10-2", StageIntelOptions::default())
            .unwrap();
        assert_eq!(stage.stage_id, "main_10-01");
        assert_eq!(stage.enemies[0].count, 2);
        assert_eq!(stage.enemies[0].conditional_count, 0);
        assert_eq!(stage.enemies[1].count, 0);
        assert_eq!(stage.enemies[1].conditional_count, 3);
        assert_eq!(
            stage.waves.as_ref().unwrap()[0].spawns[1]
                .random_group
                .as_deref(),
            Some("r1")
        );
        assert_eq!(stage.waves.as_ref().unwrap()[0].spawns[1].weight, Some(50));
        assert!(stage.predefines[0].hidden);

        // DB-only enemy is discoverable via intel_search.
        let search = provider
            .search("enemy_5027_amotfd", SearchKind::Enemy, 10)
            .unwrap();
        assert_eq!(search.enemies.len(), 1);
        assert_eq!(search.enemies[0].name, "数据库独有怪");

        // Plain-JSON install records source_sha256 so sync freshness checks compare like-for-like.
        let plain_pack = dir.join("intel-plain.json");
        let plain_manifest = dir.join("manifest-plain.json");
        let packed = pack_intel_directory(
            &dir,
            &plain_pack,
            Some(&plain_manifest),
            "test-plain",
            &IntelPackOptions::default(),
        )
        .unwrap();
        let install_dir = dir.join("installed-plain");
        let installed = install_intel_pack(
            &fs::read(&plain_pack).unwrap(),
            Some(&packed.sha256),
            Some(&fs::read(&plain_manifest).unwrap()),
            &install_dir,
        )
        .unwrap();
        assert_eq!(
            installed.source_sha256.as_deref(),
            Some(packed.sha256.as_str())
        );
        assert_eq!(installed.source_size_bytes, Some(packed.size_bytes));
        assert_ne!(installed.sha256, packed.sha256);

        let _ = fs::remove_dir_all(&dir);
    }
}
