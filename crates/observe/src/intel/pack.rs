//! Filtered, gzipped Arknights intelligence pack (`intel-pack.json.gz`).
use super::{gamedata::*, probe_gamedata, read_json};
use crate::data::sha256_hex;
use flate2::{Compression, GzBuilder, read::MultiGzDecoder};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub const INTEL_PACK_FILENAME: &str = "intel-pack.json.gz";

fn default_filename() -> String {
    INTEL_PACK_FILENAME.to_owned()
}

fn invalid(message: impl Into<String>) -> io::Result<std::convert::Infallible> {
    Err(io::Error::new(io::ErrorKind::InvalidData, message.into()))
}

fn invalid_err(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn check_filename(name: &str) -> io::Result<()> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || name.ends_with(['.', ' '])
    {
        return Err(invalid_err(format!("invalid filename {name:?}")));
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct IntelPackOptions {
    /// If non-empty, only include stages whose `stage_id` starts with one of these prefixes.
    pub stage_prefixes: Vec<String>,
    /// Include `isNotObtainable` characters when true (default false).
    pub include_unobtainable: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntelPackManifest {
    pub schema_version: u32,
    pub source: String,
    pub generated_at: String,
    pub stage_count: usize,
    pub level_count: usize,
    pub operator_count: usize,
    pub enemy_count: usize,
    pub size_bytes: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_size_bytes: Option<u64>,
    #[serde(default = "default_filename")]
    pub pack_filename: String,
}

impl IntelPackManifest {
    pub fn validate(&self) -> io::Result<()> {
        check_filename(&self.pack_filename)?;
        if self.schema_version != 1
            || self.size_bytes == 0
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || (self.stage_count == 0 && self.operator_count == 0 && self.enemy_count == 0)
        {
            return Err(invalid_err("invalid intel-pack manifest"));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct RawIntelPack {
    pub schema_version: u32,
    pub source: String,
    pub generated_at: String,
    #[serde(default)]
    pub ranges: BTreeMap<String, Vec<[i32; 2]>>,
    #[serde(default)]
    pub characters: BTreeMap<String, RawCharacter>,
    #[serde(default)]
    pub skills: BTreeMap<String, RawSkill>,
    #[serde(default)]
    pub stages: BTreeMap<String, RawStageEntry>,
    #[serde(default)]
    pub enemy_handbook: BTreeMap<String, RawEnemyHandbookEntry>,
    #[serde(default)]
    pub enemy_db: BTreeMap<String, Vec<RawEnemyDbLevel>>,
    #[serde(default)]
    pub levels: BTreeMap<String, Box<RawValue>>,
}

impl RawIntelPack {
    pub(super) fn decode(bytes: &[u8]) -> io::Result<Self> {
        let pack: Self = if bytes.starts_with(&[0x1f, 0x8b]) {
            serde_json::from_reader(io::BufReader::new(MultiGzDecoder::new(bytes)))
        } else {
            serde_json::from_slice(bytes)
        }
        .map_err(|e| invalid_err(format!("invalid intel pack: {e}")))?;
        if pack.schema_version != 1 {
            let _ = invalid("expected intel pack with schema_version 1")?;
        }
        if pack.stages.is_empty() && pack.characters.is_empty() && pack.enemy_db.is_empty() {
            let _ = invalid("empty intel pack")?;
        }
        Ok(pack)
    }

    fn manifest(&self, filename: &str, size: usize, hash: String) -> IntelPackManifest {
        IntelPackManifest {
            schema_version: self.schema_version,
            source: self.source.clone(),
            generated_at: self.generated_at.clone(),
            stage_count: self.stages.len(),
            level_count: self.levels.len(),
            operator_count: self.characters.len(),
            enemy_count: self.enemy_handbook.len().max(self.enemy_db.len()),
            size_bytes: size as u64,
            sha256: hash,
            source_sha256: None,
            source_size_bytes: None,
            pack_filename: filename.to_owned(),
        }
    }
}

pub fn default_intel_cache_dir() -> Option<PathBuf> {
    fn env_path(key: &str) -> Option<PathBuf> {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
    #[cfg(windows)]
    let base = env_path("LOCALAPPDATA");
    #[cfg(not(windows))]
    let base =
        env_path("XDG_DATA_HOME").or_else(|| env_path("HOME").map(|p| p.join(".local/share")));
    base.map(|p| p.join("arknights-agent-suite/intel"))
}

fn gzip(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    encoder.finish()
}

struct PendingFile(PathBuf);
impl PendingFile {
    fn stage(dest: &Path, bytes: &[u8], other_output: Option<&Path>) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let temp = dest.with_file_name(format!(
                ".intel-pack-{}-{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let name = temp.file_name().unwrap();
            if [Some(dest), other_output]
                .into_iter()
                .flatten()
                .any(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            {
                continue;
            }
            let mut file = match File::create_new(&temp) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                other => other?,
            };
            let pending = Self(temp);
            file.write_all(bytes)?;
            file.sync_all()?;
            return Ok(pending);
        }
    }

    fn commit(self, dest: &Path) -> io::Result<()> {
        fs::rename(&self.0, dest)
    }
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn write_pack(output: &Path, bytes: &[u8], manifest: Option<(&Path, &[u8])>) -> io::Result<()> {
    let staged = PendingFile::stage(output, bytes, manifest.map(|(path, _)| path))?;
    let Some((path, json)) = manifest else {
        return staged.commit(output);
    };
    let full_path = |p: &Path| -> io::Result<PathBuf> {
        let p = std::path::absolute(p)?;
        let filename = p
            .file_name()
            .ok_or_else(|| invalid_err("missing output filename"))?;
        Ok(p.parent().unwrap().canonicalize()?.join(filename))
    };
    let a = full_path(output)?;
    let b = full_path(path)?;
    if a == b || (cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str())) {
        return Err(invalid_err(
            "manifest and pack require distinct output paths",
        ));
    }
    let sidecar = PendingFile::stage(path, json, Some(output))?;
    let previous = match fs::read(path) {
        Ok(old) => Some(PendingFile::stage(path, &old, Some(output))?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    sidecar.commit(path)?;
    if let Err(e) = staged.commit(output) {
        if let Some(previous) = previous {
            previous.commit(path)?;
        } else {
            fs::remove_file(path)?;
        }
        return Err(e);
    }
    Ok(())
}

fn resolve_level_path(levels_dir: &Path, level_id: &str) -> Option<PathBuf> {
    let rel = format!("{}.json", level_id.trim_start_matches(['/', '\\']));
    let direct = levels_dir.join(&rel);
    if direct.is_file() {
        return Some(direct);
    }
    let lower = levels_dir.join(rel.to_ascii_lowercase());
    lower.is_file().then_some(lower)
}

/// Filter and pack an `ArknightsGameData` checkout into a compact `intel-pack.json.gz`.
pub fn pack_intel_directory(
    input: &Path,
    output: &Path,
    manifest_out: Option<&Path>,
    source: &str,
    options: &IntelPackOptions,
) -> io::Result<IntelPackManifest> {
    let filename = output
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| invalid_err("expected a UTF-8 output filename"))?;
    check_filename(filename)?;
    let epoch: u64 = std::env::var("SOURCE_DATE_EPOCH")
        .unwrap_or_else(|_| "0".into())
        .parse()
        .map_err(|_| invalid_err("SOURCE_DATE_EPOCH must be Unix seconds"))?;

    let (excel_dir, levels_dir) = probe_gamedata(input);
    let excel_dir = excel_dir.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "no gamedata/excel directory found under {}",
                input.display()
            ),
        )
    })?;

    // 1. Filter playable operators and collect referenced skill/range IDs.
    let mut used_skills = BTreeSet::new();
    let mut used_ranges = BTreeSet::new();
    let mut characters = BTreeMap::new();
    let char_path = excel_dir.join("character_table.json");
    if char_path.is_file() {
        let all_chars: BTreeMap<String, RawCharacter> = read_json(&char_path)?;
        for (id, ch) in all_chars {
            if !id.starts_with("char_")
                || ch.profession == "TOKEN"
                || ch.profession == "TRAP"
                || (!options.include_unobtainable && ch.is_not_obtainable)
            {
                continue;
            }
            for phase in &ch.phases {
                if let Some(rid) = &phase.range_id {
                    used_ranges.insert(rid.clone());
                }
            }
            for skill in &ch.skills {
                if let Some(sid) = &skill.skill_id {
                    used_skills.insert(sid.clone());
                }
            }
            characters.insert(id, ch);
        }
    }

    // 2. Keep only skills referenced by retained operators, and collect their range IDs.
    let mut skills = BTreeMap::new();
    let skill_path = excel_dir.join("skill_table.json");
    if skill_path.is_file() {
        let all_skills: BTreeMap<String, RawSkill> = read_json(&skill_path)?;
        for sid in &used_skills {
            if let Some(skill) = all_skills.get(sid) {
                for lvl in &skill.levels {
                    if let Some(rid) = &lvl.range_id {
                        used_ranges.insert(rid.clone());
                    }
                }
            }
        }
        for (sid, skill) in all_skills {
            if used_skills.contains(&sid) {
                skills.insert(sid, skill);
            }
        }
    }

    // 3. Keep only referenced attack ranges, already converted to GridPos [dx, dy].
    let mut ranges = BTreeMap::new();
    let range_path = excel_dir.join("range_table.json");
    if range_path.is_file() {
        let all_ranges: BTreeMap<String, RawRange> = read_json(&range_path)?;
        for (rid, r) in all_ranges {
            if used_ranges.contains(&rid) {
                let grids = r.grids.into_iter().map(|g| [g.col, -g.row]).collect();
                ranges.insert(rid, grids);
            }
        }
    }

    // 4. Filter playable combat stages (skip story-only and missing levels; apply prefix filter).
    let mut stages = BTreeMap::new();
    let mut levels = BTreeMap::new();
    let stage_path = excel_dir.join("stage_table.json");
    if stage_path.is_file() {
        let table: RawStageTable = read_json(&stage_path)?;
        for (key, mut entry) in table.stages {
            if entry.is_story_only {
                continue;
            }
            let sid = if entry.stage_id.is_empty() {
                key.as_str()
            } else {
                entry.stage_id.as_str()
            };
            if !options.stage_prefixes.is_empty()
                && !options
                    .stage_prefixes
                    .iter()
                    .any(|p| sid.starts_with(p.as_str()))
            {
                continue;
            }
            let Some(ref lid) = entry.level_id else {
                continue;
            };
            let Some(ref ldir) = levels_dir else {
                continue;
            };
            let Some(lpath) = resolve_level_path(ldir, lid) else {
                continue;
            };
            let norm_lid = lid.trim_start_matches(['/', '\\']).to_ascii_lowercase();
            if !levels.contains_key(&norm_lid) {
                let mut raw_level: RawLevel = read_json(&lpath)?;
                raw_level.map_data.compact();
                levels.insert(
                    norm_lid.clone(),
                    serde_json::value::to_raw_value(&raw_level)?,
                );
            }
            entry.level_id = Some(norm_lid);
            stages.insert(key, entry);
        }
    }

    // 5. Load enemy handbook and enemy database (compact serialization omits m_defined=false).
    let mut enemy_handbook = BTreeMap::new();
    let handbook_path = excel_dir.join("enemy_handbook_table.json");
    if handbook_path.is_file() {
        let file: RawEnemyHandbookFile = read_json(&handbook_path)?;
        if let Some(map) = file.enemy_data {
            enemy_handbook = map;
        } else {
            for (k, v) in file.flat {
                if let Ok(entry) = serde_json::from_value::<RawEnemyHandbookEntry>(v) {
                    enemy_handbook.insert(k, entry);
                }
            }
        }
    }

    let mut enemy_db = BTreeMap::new();
    if let Some(ref ldir) = levels_dir {
        let db_path = ldir.join("enemydata").join("enemy_database.json");
        if db_path.is_file() {
            let db: RawEnemyDatabase = read_json(&db_path)?;
            for item in db.enemies {
                enemy_db.insert(item.key, item.value);
            }
        }
    }

    let pack = RawIntelPack {
        schema_version: 1,
        source: source.to_owned(),
        generated_at: epoch.to_string(),
        ranges,
        characters,
        skills,
        stages,
        enemy_handbook,
        enemy_db,
        levels,
    };
    if pack.stages.is_empty() && pack.characters.is_empty() && pack.enemy_db.is_empty() {
        return Err(invalid_err("filtered intel pack is empty"));
    }

    let json = serde_json::to_vec(&pack)?;
    let bytes = if filename.ends_with(".gz") {
        gzip(&json)?
    } else {
        json
    };
    let manifest = pack.manifest(filename, bytes.len(), sha256_hex(&bytes));
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    if let Some(mpath) = manifest_out
        && let Some(parent) = mpath.parent().filter(|p| !p.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    write_pack(
        output,
        &bytes,
        manifest_out.map(|p| (p, manifest_json.as_slice())),
    )?;
    Ok(manifest)
}

pub fn install_intel_pack(
    pack_bytes: &[u8],
    expected_sha256: Option<&str>,
    manifest_bytes: Option<&[u8]>,
    target_dir: &Path,
) -> io::Result<IntelPackManifest> {
    let hash = sha256_hex(pack_bytes);
    if expected_sha256.is_some_and(|h| !h.eq_ignore_ascii_case(&hash)) {
        return Err(invalid_err("intel pack SHA-256 mismatch"));
    }
    let pack = RawIntelPack::decode(pack_bytes)?;
    let mut manifest = pack.manifest(INTEL_PACK_FILENAME, pack_bytes.len(), hash);
    if let Some(bytes) = manifest_bytes {
        let mut supplied: IntelPackManifest =
            serde_json::from_slice(bytes).map_err(|e| invalid_err(e.to_string()))?;
        supplied.validate()?;
        supplied.sha256.make_ascii_lowercase();
        manifest.pack_filename.clone_from(&supplied.pack_filename);
        if supplied != manifest {
            return Err(invalid_err(
                "manifest does not match the validated intel pack",
            ));
        }
    }

    let installed = if pack_bytes.starts_with(&[0x1f, 0x8b]) {
        Cow::Borrowed(pack_bytes)
    } else {
        Cow::Owned(gzip(pack_bytes)?)
    };
    if matches!(installed, Cow::Owned(_)) {
        manifest.source_sha256 = Some(manifest.sha256);
        manifest.source_size_bytes = Some(manifest.size_bytes);
        manifest.sha256 = sha256_hex(&installed);
        manifest.size_bytes = installed.len() as u64;
    }
    manifest.pack_filename = default_filename();
    fs::create_dir_all(target_dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(target_dir.join(".install.lock"))?;
    lock.lock()?;
    let pack_path = target_dir.join(INTEL_PACK_FILENAME);
    let manifest_path = target_dir.join("manifest.json");
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    if fs::read(&manifest_path).is_ok_and(|bytes| bytes == manifest_json)
        && fs::read(&pack_path).is_ok_and(|bytes| bytes == *installed)
    {
        return Ok(manifest);
    }
    write_pack(
        &pack_path,
        &installed,
        Some((&manifest_path, &manifest_json)),
    )?;
    Ok(manifest)
}
