//! Lightweight player operator investment and squad preset profile (`profile.json`).
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SquadProfile {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub operators: BTreeMap<String, OperatorInvestment>,
    #[serde(default)]
    pub squads: BTreeMap<String, Vec<SquadSlotBinding>>,
}

fn default_schema_version() -> u32 {
    1
}

impl Default for SquadProfile {
    fn default() -> Self {
        Self {
            schema_version: 1,
            operators: BTreeMap::new(),
            squads: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperatorInvestment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elite: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_level: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SquadSlotBinding {
    pub slot_index: usize,
    pub operator_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProfileUpdate {
    #[serde(default)]
    pub operators: BTreeMap<String, OperatorInvestment>,
    #[serde(default)]
    pub squads: BTreeMap<String, Vec<SquadSlotBinding>>,
    #[serde(default)]
    pub delete_operators: Vec<String>,
    #[serde(default)]
    pub delete_squads: Vec<String>,
}

pub struct ProfileStore {
    path: Option<PathBuf>,
}

impl ProfileStore {
    pub fn resolve(explicit: Option<&Path>) -> Self {
        let path = explicit
            .map(Path::to_path_buf)
            .or_else(|| {
                std::env::var_os("ARKNIGHTS_PROFILE")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(default_profile_path);
        Self { path }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Load the profile. A missing file returns an empty default profile without creating it.
    pub fn load(&self) -> io::Result<(SquadProfile, bool)> {
        let Some(path) = &self.path else {
            return Ok((SquadProfile::default(), false));
        };
        match fs::read(path) {
            Ok(bytes) => {
                let profile: SquadProfile = serde_json::from_slice(&bytes).map_err(|e| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("{}: {e}", path.display()),
                    )
                })?;
                if profile.schema_version != 1 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "unsupported profile schema_version {}",
                            profile.schema_version
                        ),
                    ));
                }
                Ok((profile, true))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((SquadProfile::default(), false)),
            Err(e) => Err(e),
        }
    }

    pub fn update(&self, patch: ProfileUpdate, dry_run: bool) -> io::Result<SquadProfile> {
        validate_patch(&patch)?;
        let path = self.path.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no profile path available; specify --profile or ARKNIGHTS_PROFILE",
            )
        })?;
        if dry_run {
            let (mut profile, _) = self.load()?;
            apply_patch(&mut profile, patch);
            return Ok(profile);
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let lock_path = path.with_file_name(".profile.lock");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)?;
        lock.lock()?;
        let (mut profile, _) = self.load()?;
        apply_patch(&mut profile, patch);
        let bytes = serde_json::to_vec_pretty(&profile)?;
        atomic_write(path, &bytes)?;
        Ok(profile)
    }
}

pub fn default_profile_path() -> Option<PathBuf> {
    fn env_path(key: &str) -> Option<PathBuf> {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
    #[cfg(windows)]
    let base = env_path("LOCALAPPDATA");
    #[cfg(not(windows))]
    let base = env_path("XDG_CONFIG_HOME").or_else(|| env_path("HOME").map(|p| p.join(".config")));
    base.map(|p| p.join("arknights-agent-suite/profile.json"))
}

fn validate_patch(patch: &ProfileUpdate) -> io::Result<()> {
    for (name, inv) in &patch.operators {
        if name.trim().is_empty() {
            return Err(invalid("operator name must not be empty"));
        }
        if let Some(e) = inv.elite
            && e > 2
        {
            return Err(invalid(format!("{name}: elite must be 0..=2")));
        }
        if let Some(l) = inv.level
            && !(1..=90).contains(&l)
        {
            return Err(invalid(format!("{name}: level must be 1..=90")));
        }
        if let Some(si) = inv.skill_index
            && !(1..=3).contains(&si)
        {
            return Err(invalid(format!("{name}: skill_index must be 1..=3")));
        }
        if let Some(sl) = inv.skill_level
            && !(1..=10).contains(&sl)
        {
            return Err(invalid(format!("{name}: skill_level must be 1..=10")));
        }
    }
    for (squad_name, slots) in &patch.squads {
        if squad_name.trim().is_empty() {
            return Err(invalid("squad name must not be empty"));
        }
        if slots.is_empty() {
            return Err(invalid(format!("squad {squad_name} must not be empty")));
        }
        let mut seen_slots = BTreeSet::new();
        let mut seen_names = BTreeSet::new();
        for b in slots {
            let trimmed = b.operator_name.trim();
            if trimmed.is_empty() {
                return Err(invalid(format!(
                    "squad {squad_name} has empty operator_name"
                )));
            }
            if !seen_slots.insert(b.slot_index) {
                return Err(invalid(format!(
                    "squad {squad_name} has duplicate slot_index {}",
                    b.slot_index
                )));
            }
            if !seen_names.insert(trimmed.to_owned()) {
                return Err(invalid(format!(
                    "squad {squad_name} has duplicate operator_name {trimmed}"
                )));
            }
        }
    }
    Ok(())
}

fn apply_patch(profile: &mut SquadProfile, patch: ProfileUpdate) {
    for name in patch.delete_operators {
        profile.operators.remove(name.trim());
    }
    for name in patch.delete_squads {
        profile.squads.remove(name.trim());
    }
    for (name, inv) in patch.operators {
        profile.operators.insert(name.trim().to_owned(), inv);
    }
    for (squad_name, mut slots) in patch.squads {
        for b in &mut slots {
            b.operator_name = b.operator_name.trim().to_owned();
        }
        slots.sort_by_key(|b| b.slot_index);
        profile.squads.insert(squad_name.trim().to_owned(), slots);
    }
}

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.into())
}

fn atomic_write(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let temp = dest.with_file_name(format!(
            ".profile-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = match File::create_new(&temp) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            other => other?,
        };
        if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        drop(file);
        if let Err(e) = fs::rename(&temp, dest) {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        return Ok(());
    }
}
