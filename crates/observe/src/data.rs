//! Map resources from a stage pack or an external MAA resource directory.
mod pack;
mod sha256;

use arknights_plan::{GridPos, StageMap, TileKind};
pub use pack::{PACK_FILENAME, StagePackManifest, install_stage_pack, pack_stage_directory};
/// Editable v1 pack for library callers. The resource provider keeps raw level JSON.
pub type StagePack = pack::StagePack<serde_json::Value>;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
pub use sha256::sha256_hex;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct StageData {
    pub map: StageMap,
    /// Camera positions in map-centered world coordinates (normal, deployment).
    pub view: [[f64; 3]; 2],
    /// Surface elevation, including non-buildable elevated terrain.
    pub heights: BTreeMap<GridPos, u8>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageEntry {
    pub filename: String,
    pub stage_id: String,
    #[serde(default)]
    pub level_id: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct Operator {
    pub name: String,
    #[serde(default)]
    pub profession: String,
}

pub trait ResourceProvider {
    fn stage_index(&mut self) -> io::Result<&BTreeMap<String, StageEntry>>;
    fn stage(&mut self, id: &str) -> io::Result<&StageData>;
    fn operators(&mut self) -> io::Result<&BTreeMap<String, Operator>>;
}

pub struct ExternalMaaResourceProvider {
    root: PathBuf,
    index: Option<StageIndex>,
    stages: BTreeMap<String, StageData>,
    operators: Option<BTreeMap<String, Operator>>,
}

struct StageIndex {
    entries: BTreeMap<String, StageEntry>,
    source: LevelSource,
}

enum LevelSource {
    Directory(PathBuf),
    Packed(BTreeMap<String, Box<serde_json::value::RawValue>>),
}

impl LevelSource {
    fn load(&self, name: &str) -> io::Result<StageData> {
        let level: Level = match self {
            Self::Directory(path) => read_json(&path.join(name))?,
            Self::Packed(levels) => Level::from_packed(
                levels
                    .get(name)
                    .ok_or_else(|| invalid("missing packed level"))?
                    .as_ref(),
            )?,
        };
        level.convert().map_err(|e| invalid(format!("{name}: {e}")))
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let bytes = fs::read(path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "{}: {e}. Set ARKNIGHTS_DATA_DIR or pass the MAA resource directory",
                path.display()
            ),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", path.display()),
        )
    })
}
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl ExternalMaaResourceProvider {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            index: None,
            stages: BTreeMap::new(),
            operators: None,
        }
    }
    pub fn from_env() -> io::Result<Self> {
        let path=std::env::var_os("ARKNIGHTS_DATA_DIR").filter(|p| !p.is_empty()).ok_or_else(||{
            io::Error::new(io::ErrorKind::NotFound, "set ARKNIGHTS_DATA_DIR to the MAA resource directory or supply an explicit path")
        })?;
        Ok(Self::new(path))
    }
    pub fn default_cache_dir() -> Option<PathBuf> {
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
        base.map(|p| p.join("arknights-agent-suite/data"))
    }

    pub fn from_default_locations() -> io::Result<Self> {
        let mut last_error = None;
        for path in std::env::var_os("ARKNIGHTS_DATA_DIR")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .into_iter()
            .chain(Self::default_cache_dir())
        {
            let mut provider = Self::new(path);
            match provider.stage_index() {
                Ok(_) => return Ok(provider),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) if e.kind() == io::ErrorKind::InvalidData => last_error = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "no usable map data found{}; run arknights-mcp sync-data or set --data-dir / ARKNIGHTS_DATA_DIR",
                last_error.map(|e| format!(" ({e})")).unwrap_or_default()
            ),
        ))
    }

    fn pack_path(&self) -> Option<PathBuf> {
        if self.root.is_file() {
            return Some(self.root.clone());
        }
        [pack::PACK_FILENAME, "stage-pack.json"]
            .iter()
            .map(|name| self.root.join(name))
            .find(|path| path.is_file())
    }
}
fn tile_directory(root: &Path) -> PathBuf {
    let nested = root.join("Arknights-Tile-Pos");
    if nested.join("overview.json").is_file() || !root.join("overview.json").is_file() {
        nested
    } else {
        root.to_owned()
    }
}

fn check_filename(name: &str) -> io::Result<()> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || name.ends_with(['.', ' '])
    {
        return Err(invalid(format!("invalid stage filename {name:?}")));
    }
    Ok(())
}
impl ResourceProvider for ExternalMaaResourceProvider {
    fn stage_index(&mut self) -> io::Result<&BTreeMap<String, StageEntry>> {
        if self.index.is_none() {
            self.index = Some(if let Some(path) = self.pack_path() {
                let pack = pack::RawStagePack::decode(&fs::read(path)?)?;
                StageIndex {
                    entries: pack.overview,
                    source: LevelSource::Packed(pack.levels),
                }
            } else {
                let dir = tile_directory(&self.root);
                StageIndex {
                    entries: read_json(&dir.join("overview.json"))?,
                    source: LevelSource::Directory(dir),
                }
            });
        }
        Ok(&self.index.as_ref().unwrap().entries)
    }
    fn stage(&mut self, id: &str) -> io::Result<&StageData> {
        let index = self.stage_index()?;
        let entry = if let Some(exact) = index.get(id) {
            exact
        } else {
            let exact = index.values().any(|e| e.stage_id == id);
            let matches: Vec<_> = index
                .iter()
                .filter(|(_, e)| {
                    !id.is_empty()
                        && if exact {
                            e.stage_id == id
                        } else {
                            [e.level_id.as_str(), &e.name, &e.code].contains(&id)
                        }
                })
                .collect();
            let (_,first) = matches.first().copied().ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, format!("stage {id:?} missing from the overview; check the stage ID or update ARKNIGHTS_DATA_DIR"))
            })?;
            if matches.iter().all(|(_, e)| e.filename == first.filename) {
                first
            } else {
                let mut regular = matches
                    .into_iter()
                    .filter(|(key, e)| !key.ends_with("#f#") && !e.stage_id.ends_with("#f#"));
                let (_, entry) = regular
                    .next()
                    .filter(|(_, entry)| regular.all(|(_, e)| e.filename == entry.filename))
                    .ok_or_else(|| {
                        invalid(format!("ambiguous stage {id:?}; use its full overview key"))
                    })?;
                entry
            }
        };
        let filename = entry.filename.clone();
        check_filename(&filename)?;
        Ok(match self.stages.entry(filename) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let stage = self.index.as_ref().unwrap().source.load(e.key())?;
                e.insert(stage)
            }
        })
    }
    fn operators(&mut self) -> io::Result<&BTreeMap<String, Operator>> {
        #[derive(Deserialize)]
        struct Catalog {
            chars: BTreeMap<String, Operator>,
        }
        if self.operators.is_none() {
            self.operators = Some(read_json::<Catalog>(&self.root.join("battle_data.json"))?.chars);
        }
        Ok(self.operators.as_ref().unwrap())
    }
}

#[derive(Deserialize)]
struct Level {
    width: i32,
    height: i32,
    view: Vec<[f64; 3]>,
    tiles: Vec<Vec<Tile>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tile {
    tile_key: String,
    height_type: u8,
    buildable_type: u8,
}
impl Level {
    fn from_packed(raw: &serde_json::value::RawValue) -> serde_json::Result<Self> {
        Self::deserialize(raw).or_else(|error| {
            // The v1 Value decoder kept the last occurrence of duplicate keys.
            // Retry just this level for hand-authored packs using that behavior.
            let value = serde_json::Value::deserialize(raw)?;
            Self::deserialize(value).map_err(|_| error)
        })
    }

    fn convert(self) -> io::Result<StageData> {
        if self.width <= 0
            || self.height <= 0
            || self.tiles.len() != self.height as usize
            || self.tiles.iter().any(|r| r.len() != self.width as usize)
        {
            return Err(invalid("tile rows do not match map dimensions"));
        }
        let [normal, side, ..] = self.view.as_slice() else {
            return Err(invalid(
                "expected normal and deploy-side camera positions in view",
            ));
        };
        let mut map = StageMap {
            width: self.width,
            height: self.height,
            tiles: BTreeMap::new(),
        };
        let mut heights = BTreeMap::new();
        for (y, row) in self.tiles.into_iter().enumerate() {
            for (x, tile) in row.into_iter().enumerate() {
                let pos = GridPos {
                    x: x as i32,
                    y: y as i32,
                };
                let kind = match tile.tile_key.as_str() {
                    "tile_start" | "tile_flystart" => TileKind::DoorRed,
                    "tile_end" => TileKind::DoorBlue,
                    "tile_forbidden" | "tile_floor" => TileKind::Forbidden,
                    "tile_device" => TileKind::Device,
                    _ => match tile.buildable_type {
                        1 => TileKind::Ground,
                        2 => TileKind::High,
                        3 if tile.height_type > 0 => TileKind::High,
                        3 => TileKind::Ground,
                        _ => TileKind::Forbidden,
                    },
                };
                heights.insert(pos, tile.height_type);
                map.tiles.insert(pos, kind);
            }
        }
        Ok(StageData {
            map,
            heights,
            view: [*normal, *side],
        })
    }
}
