use super::{Level, StageEntry, check_filename, invalid, read_json, sha256_hex, tile_directory};
use flate2::{Compression, GzBuilder, read::MultiGzDecoder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::{
    borrow::Cow,
    collections::{BTreeMap, btree_map::Entry},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub const PACK_FILENAME: &str = "stage-pack.json.gz";
fn default_filename() -> String {
    PACK_FILENAME.to_owned()
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StagePack<L> {
    pub schema_version: u32,
    pub source: String,
    pub source_license: String,
    pub generated_at: String,
    pub overview: BTreeMap<String, StageEntry>,
    pub levels: BTreeMap<String, L>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagePackManifest {
    pub schema_version: u32,
    pub source: String,
    pub source_license: String,
    pub generated_at: String,
    pub stage_count: usize,
    pub level_count: usize,
    pub size_bytes: u64,
    pub sha256: String,
    #[serde(default = "default_filename")]
    pub pack_filename: String,
}

impl StagePackManifest {
    /// Check the metadata before using a release asset name or trusting a cached copy.
    pub fn validate(&self) -> io::Result<()> {
        check_filename(&self.pack_filename)?;
        if self.schema_version != 1
            || self.source_license != "MIT"
            || self.stage_count == 0
            || self.level_count == 0
            || self.size_bytes == 0
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid("invalid MIT stage-data manifest"));
        }
        Ok(())
    }
}

fn validate_level(name: &str, value: &RawValue) -> io::Result<()> {
    Level::from_packed(value)
        .map_err(io::Error::from)
        .and_then(Level::convert)
        .map_err(|e| invalid(format!("{name}: {e}")))?;
    Ok(())
}

pub(super) type RawStagePack = StagePack<Box<RawValue>>;

impl RawStagePack {
    pub(super) fn decode(bytes: &[u8]) -> io::Result<Self> {
        let pack: Self = if bytes.starts_with(&[0x1f, 0x8b]) {
            serde_json::from_reader(io::BufReader::new(MultiGzDecoder::new(bytes)))
        } else {
            serde_json::from_slice(bytes)
        }
        .map_err(|e| invalid(format!("invalid stage pack: {e}")))?;
        if pack.schema_version != 1 || pack.source_license != "MIT" || pack.overview.is_empty() {
            return Err(invalid(
                "expected a nonempty MIT stage pack with schema_version 1",
            ));
        }
        for entry in pack.overview.values() {
            check_filename(&entry.filename)?;
            if !pack.levels.contains_key(&entry.filename) {
                return Err(invalid(format!(
                    "missing packed level {:?}",
                    entry.filename
                )));
            }
        }
        Ok(pack)
    }

    fn manifest(&self, filename: &str, size: usize, hash: String) -> StagePackManifest {
        StagePackManifest {
            schema_version: self.schema_version,
            source: self.source.clone(),
            source_license: self.source_license.clone(),
            generated_at: self.generated_at.clone(),
            stage_count: self.overview.len(),
            level_count: self.levels.len(),
            size_bytes: size as u64,
            sha256: hash,
            pack_filename: filename.to_owned(),
        }
    }

    fn collect_split(&mut self, directory: &Path) -> io::Result<()> {
        self.overview = read_json(&directory.join("overview.json"))?;
        let directory = directory.canonicalize()?;
        for stage in self.overview.values() {
            check_filename(&stage.filename)?;
            if let Entry::Vacant(entry) = self.levels.entry(stage.filename.clone()) {
                let path = directory.join(entry.key()).canonicalize()?;
                if path.parent() != Some(directory.as_path()) {
                    return Err(invalid("stage file is outside the map directory"));
                }
                // Preserve the v1 packer's compact, sorted JSON and its gzip digest.
                let level: Value = read_json(&path)?;
                entry.insert(serde_json::value::to_raw_value(&level)?);
            }
        }
        Ok(())
    }

    // The MIT upstream publishes an array. Its levelId is a logical game
    // path, so use a digest of the overview key for the pack's flat filename.
    fn collect_upstream(&mut self, path: &Path) -> io::Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Metadata {
            stage_id: String,
            level_id: String,
            code: String,
            name: Option<String>,
        }
        for raw in read_json::<Vec<Box<RawValue>>>(path)? {
            let level: Value = serde_json::from_str(raw.get())?;
            let meta = Metadata::deserialize(&level)?;
            let key = format!("{}-{}", meta.stage_id, meta.level_id);
            let filename = format!("{}.json", sha256_hex(key.as_bytes()));
            let stage = StageEntry {
                filename: filename.clone(),
                stage_id: meta.stage_id,
                level_id: meta.level_id,
                code: meta.code,
                name: meta.name.unwrap_or_default(),
            };
            if self.overview.insert(key.clone(), stage).is_some() {
                return Err(invalid(format!("duplicate upstream level {key}")));
            }
            self.levels
                .insert(filename, serde_json::value::to_raw_value(&level)?);
        }
        Ok(())
    }

    fn validate_levels(&self) -> io::Result<()> {
        if self.overview.is_empty() {
            return Err(invalid("empty stage overview"));
        }
        for (name, value) in &self.levels {
            check_filename(name)?;
            validate_level(name, value)?;
        }
        Ok(())
    }
}

fn gzip(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    encoder.finish()
}

// A sibling temporary file keeps rename on the same filesystem. Closing it
// before rename also permits replacement on Windows.
struct PendingFile(PathBuf);
impl PendingFile {
    fn stage(dest: &Path, bytes: &[u8], other_output: Option<&Path>) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let temp = dest.with_file_name(format!(
                ".stage-pack-{}-{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            // Either public output may itself have a staging-style filename.
            // Skip both names even when their parent paths use different aliases.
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
            .ok_or_else(|| invalid("missing output filename"))?;
        Ok(p.parent().unwrap().canonicalize()?.join(filename))
    };
    let a = full_path(output)?;
    let b = full_path(path)?;
    if a == b || (cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str())) {
        return Err(invalid("manifest and pack require distinct output paths"));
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

pub fn pack_stage_directory(
    input: &Path,
    output: &Path,
    manifest_out: Option<&Path>,
    source: &str,
) -> io::Result<StagePackManifest> {
    let filename = output
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| invalid("expected a UTF-8 output filename"))?;
    check_filename(filename)?;
    let epoch: u64 = std::env::var("SOURCE_DATE_EPOCH")
        .unwrap_or_else(|_| "0".into())
        .parse()
        .map_err(|_| invalid("SOURCE_DATE_EPOCH must be Unix seconds"))?;
    let mut pack = RawStagePack {
        schema_version: 1,
        source: source.to_owned(),
        source_license: "MIT".into(),
        generated_at: epoch.to_string(),
        overview: BTreeMap::new(),
        levels: BTreeMap::new(),
    };
    let dir = tile_directory(input);
    if !dir.join("overview.json").is_file() && input.join("levels.json").is_file() {
        pack.collect_upstream(&input.join("levels.json"))?;
    } else {
        pack.collect_split(&dir)?;
    }
    pack.validate_levels()?;
    let json = serde_json::to_vec(&pack)?;
    let bytes = if filename.ends_with(".gz") {
        gzip(&json)?
    } else {
        json
    };
    let manifest = pack.manifest(filename, bytes.len(), sha256_hex(&bytes));
    let json = serde_json::to_vec_pretty(&manifest)?;
    write_pack(output, &bytes, manifest_out.map(|p| (p, json.as_slice())))?;
    Ok(manifest)
}

pub fn install_stage_pack(
    pack_bytes: &[u8],
    expected_sha256: Option<&str>,
    manifest_bytes: Option<&[u8]>,
    target_dir: &Path,
) -> io::Result<StagePackManifest> {
    let hash = sha256_hex(pack_bytes);
    if expected_sha256.is_some_and(|h| !h.eq_ignore_ascii_case(&hash)) {
        return Err(invalid("stage pack SHA-256 mismatch"));
    }
    let pack = RawStagePack::decode(pack_bytes)?;
    pack.validate_levels()?;
    let mut manifest = pack.manifest(PACK_FILENAME, pack_bytes.len(), hash);
    if let Some(bytes) = manifest_bytes {
        let mut supplied: StagePackManifest =
            serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
        supplied.validate()?;
        supplied.sha256.make_ascii_lowercase();
        manifest.pack_filename.clone_from(&supplied.pack_filename);
        if supplied != manifest {
            return Err(invalid("manifest does not match the validated stage pack"));
        }
    }

    let installed = if pack_bytes.starts_with(&[0x1f, 0x8b]) {
        Cow::Borrowed(pack_bytes)
    } else {
        Cow::Owned(gzip(pack_bytes)?)
    };
    if matches!(installed, Cow::Owned(_)) {
        manifest.sha256 = sha256_hex(&installed);
        manifest.size_bytes = installed.len() as u64;
    }
    manifest.pack_filename = default_filename();
    fs::create_dir_all(target_dir)?;
    // Keep publishers serialized across processes, including on Windows.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(target_dir.join(".install.lock"))?;
    lock.lock()?;
    let pack_path = target_dir.join(PACK_FILENAME);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_names_can_be_requested_as_outputs() {
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("arknights-stage-names-{pid}"));
        fs::create_dir(&dir).unwrap();
        let path = |n| dir.join(format!(".stage-pack-{pid}-{n}.tmp"));
        let (pack, sidecar) = (path(0), path(1));
        write_pack(&pack, b"pack", Some((&sidecar, b"manifest"))).unwrap();
        assert_eq!(fs::read(&pack).unwrap(), b"pack");
        assert_eq!(fs::read(&sidecar).unwrap(), b"manifest");
        fs::remove_file(pack).unwrap();
        fs::remove_file(sidecar).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
