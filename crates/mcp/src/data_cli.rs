use arknights_observe::{
    data::{
        ExternalMaaResourceProvider, PACK_FILENAME, StagePackManifest, install_stage_pack,
        pack_stage_directory, sha256_hex,
    },
    intel::{
        INTEL_PACK_FILENAME, IntelPackManifest, IntelPackOptions, default_intel_cache_dir,
        install_intel_pack, pack_intel_directory,
    },
};
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub const USAGE: &str = "arknights-mcp pack-data --input DIR --output FILE [--manifest FILE] [--source STR]
arknights-mcp sync-data [--manifest-url URL] [--mirror PREFIX] [--from-file PATH] [--sha256 HEX] [--output DIR] [--force]
arknights-mcp pack-intel --input DIR --output FILE [--manifest FILE] [--source STR] [--stage-prefixes LIST] [--include-unobtainable]
arknights-mcp sync-intel [--manifest-url URL] [--mirror PREFIX] [--from-file PATH] [--sha256 HEX] [--output DIR] [--force]
  --manifest-url    Defaults to ARKNIGHTS_DATA_MANIFEST_URL (sync-data) or ARKNIGHTS_INTEL_MANIFEST_URL (sync-intel).
                    Release URL format:
                    https://github.com/<OWNER>/<REPO>/releases/download/<stage-data|intel-data>/manifest.json
  --mirror          Prefix the manifest URL, or supply an asset directory when used alone
  --from-file       Install a local pack offline
  --output          Defaults to the per-user map or intel cache
  --force           Download again even if the installed pack matches
  --stage-prefixes  Comma-separated stage_id prefixes to retain in pack-intel (e.g. main_,act,camp_,wk_,pro_)
  --include-unobtainable  Keep non-obtainable characters in pack-intel";

fn usage(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}
fn value(args: &mut impl Iterator<Item = OsString>, flag: &str) -> io::Result<OsString> {
    args.next()
        .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
        .ok_or_else(|| usage(format!("{flag} requires a value")))
}
fn string(args: &mut impl Iterator<Item = OsString>, flag: &str) -> io::Result<String> {
    value(args, flag)?
        .into_string()
        .map_err(|_| usage(format!("{flag} requires UTF-8 text")))
}
fn summary(action: &str, manifest: &StagePackManifest) {
    eprintln!(
        "{action}: {} stages, {} levels, {} bytes, SHA-256 {}",
        manifest.stage_count, manifest.level_count, manifest.size_bytes, manifest.sha256
    );
}

pub fn pack(mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let (mut input, mut output, mut manifest) = (None, None, None);
    let mut source = "yuanyan3060/Arknights-Tile-Pos".to_owned();
    while let Some(option) = args.next() {
        let flag = option.to_string_lossy();
        match flag.as_ref() {
            "--input" => input = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--output" => output = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--manifest" => manifest = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--source" => source = string(&mut args, &flag)?,
            "-h" | "--help" => {
                eprintln!("{USAGE}");
                return Ok(());
            }
            _ => return Err(usage(format!("unknown pack-data option {flag}"))),
        }
    }
    let input = input.ok_or_else(|| usage("pack-data requires --input DIR"))?;
    let output = output.ok_or_else(|| usage("pack-data requires --output FILE"))?;
    summary(
        "Packed",
        &pack_stage_directory(&input, &output, manifest.as_deref(), &source)?,
    );
    Ok(())
}

fn download(url: &str) -> io::Result<Vec<u8>> {
    let response = Command::new("curl")
        .args([
            "-q",
            "-fsSL",
            "--globoff",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "--",
            url,
        ])
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot start system curl: {e}")))?;
    if !response.status.success() {
        return Err(io::Error::other(format!(
            "curl {}: {}",
            response.status,
            String::from_utf8_lossy(&response.stderr).trim()
        )));
    }
    Ok(response.stdout)
}

fn is_current(output: &Path, remote: &StagePackManifest) -> bool {
    let local = fs::read(output.join("manifest.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<StagePackManifest>(&b).ok());
    let Some(mut local) = local else { return false };
    local.pack_filename.clone_from(&remote.pack_filename);
    local == *remote
        && fs::read(output.join(PACK_FILENAME))
            .is_ok_and(|b| b.len() as u64 == remote.size_bytes && sha256_hex(&b) == remote.sha256)
}

pub fn sync(mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let (mut file, mut output, mut hash, mut url, mut mirror) = (None, None, None, None, None);
    let mut force = false;
    while let Some(option) = args.next() {
        let flag = option.to_string_lossy();
        match flag.as_ref() {
            "--from-file" => file = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--output" => output = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--sha256" => hash = Some(string(&mut args, &flag)?),
            "--manifest-url" => url = Some(string(&mut args, &flag)?),
            "--mirror" => mirror = Some(string(&mut args, &flag)?),
            "--force" => force = true,
            "-h" | "--help" => {
                eprintln!("{USAGE}");
                return Ok(());
            }
            _ => return Err(usage(format!("unknown sync-data option {flag}"))),
        }
    }
    let output = output
        .or_else(ExternalMaaResourceProvider::default_cache_dir)
        .ok_or_else(|| usage("no user cache directory; specify --output DIR"))?;
    if let Some(file) = file {
        if mirror.is_some() || url.is_some() {
            return Err(usage(
                "--from-file conflicts with --mirror and --manifest-url",
            ));
        }
        let manifest = install_stage_pack(&fs::read(file)?, hash.as_deref(), None, &output)?;
        summary("Installed", &manifest);
        return Ok(());
    }
    let url = url.or_else(|| {
        env::var("ARKNIGHTS_DATA_MANIFEST_URL")
            .ok()
            .filter(|s| !s.is_empty())
    });
    let url = match (mirror, url) {
        (Some(prefix), url) => format!(
            "{}/{}",
            prefix.trim_end_matches('/'),
            url.as_deref().unwrap_or("manifest.json")
        ),
        (None, Some(url)) => url,
        (None, None) => {
            return Err(usage(
                "set ARKNIGHTS_DATA_MANIFEST_URL or pass --manifest-url, --mirror or --from-file (see sync-data --help)",
            ));
        }
    };
    let clean = url.split(['?', '#']).next().unwrap_or(&url);
    let (base, _) = clean
        .rsplit_once('/')
        .filter(|(base, _)| base.contains("://"))
        .ok_or_else(|| usage("expected a manifest URL with a directory and filename"))?;
    let bytes = download(&url)?;
    let mut remote: StagePackManifest = serde_json::from_slice(&bytes)?;
    remote.validate()?;
    remote.sha256.make_ascii_lowercase();
    if hash.is_some_and(|h| !h.eq_ignore_ascii_case(&remote.sha256)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest SHA-256 differs from --sha256",
        ));
    }
    if !force && is_current(&output, &remote) {
        summary("Up to date", &remote);
        return Ok(());
    }
    // Encode one path component, including spaces, Unicode, and literal percent signs.
    let mut asset_url = format!("{base}/");
    for byte in remote.pack_filename.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            asset_url.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(asset_url, "%{byte:02X}").unwrap();
        }
    }
    let pack = download(&asset_url)?;
    let manifest = install_stage_pack(&pack, Some(&remote.sha256), Some(&bytes), &output)?;
    summary("Installed", &manifest);
    Ok(())
}

fn intel_summary(action: &str, manifest: &IntelPackManifest) {
    eprintln!(
        "{action}: {} stages, {} levels, {} operators, {} enemies, {} bytes, SHA-256 {}",
        manifest.stage_count,
        manifest.level_count,
        manifest.operator_count,
        manifest.enemy_count,
        manifest.size_bytes,
        manifest.sha256
    );
}

fn is_intel_current(output: &Path, remote: &IntelPackManifest) -> bool {
    let local = fs::read(output.join("manifest.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<IntelPackManifest>(&b).ok());
    let Some(local) = local else { return false };
    let file_ok = fs::read(output.join(INTEL_PACK_FILENAME))
        .is_ok_and(|b| b.len() as u64 == local.size_bytes && sha256_hex(&b) == local.sha256);
    if !file_ok {
        return false;
    }
    let meta_matches = local.schema_version == remote.schema_version
        && local.source == remote.source
        && local.generated_at == remote.generated_at
        && local.stage_count == remote.stage_count
        && local.level_count == remote.level_count
        && local.operator_count == remote.operator_count
        && local.enemy_count == remote.enemy_count;
    let digest_matches = (local.sha256 == remote.sha256 && local.size_bytes == remote.size_bytes)
        || (local.source_sha256.as_deref() == Some(remote.sha256.as_str())
            && local.source_size_bytes == Some(remote.size_bytes));
    meta_matches && digest_matches
}

pub fn pack_intel(mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let (mut input, mut output, mut manifest) = (None, None, None);
    let mut source = "Kengxxiao/ArknightsGameData".to_owned();
    let mut options = IntelPackOptions::default();
    while let Some(option) = args.next() {
        let flag = option.to_string_lossy();
        match flag.as_ref() {
            "--input" => input = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--output" => output = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--manifest" => manifest = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--source" => source = string(&mut args, &flag)?,
            "--stage-prefixes" => {
                options.stage_prefixes = string(&mut args, &flag)?
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "--include-unobtainable" => options.include_unobtainable = true,
            "-h" | "--help" => {
                eprintln!("{USAGE}");
                return Ok(());
            }
            _ => return Err(usage(format!("unknown pack-intel option {flag}"))),
        }
    }
    let input = input.ok_or_else(|| usage("pack-intel requires --input DIR"))?;
    let output = output.ok_or_else(|| usage("pack-intel requires --output FILE"))?;
    intel_summary(
        "Packed",
        &pack_intel_directory(&input, &output, manifest.as_deref(), &source, &options)?,
    );
    Ok(())
}

pub fn sync_intel(mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let (mut file, mut output, mut hash, mut url, mut mirror) = (None, None, None, None, None);
    let mut force = false;
    while let Some(option) = args.next() {
        let flag = option.to_string_lossy();
        match flag.as_ref() {
            "--from-file" => file = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--output" => output = Some(PathBuf::from(value(&mut args, &flag)?)),
            "--sha256" => hash = Some(string(&mut args, &flag)?),
            "--manifest-url" => url = Some(string(&mut args, &flag)?),
            "--mirror" => mirror = Some(string(&mut args, &flag)?),
            "--force" => force = true,
            "-h" | "--help" => {
                eprintln!("{USAGE}");
                return Ok(());
            }
            _ => return Err(usage(format!("unknown sync-intel option {flag}"))),
        }
    }
    let output = output
        .or_else(default_intel_cache_dir)
        .ok_or_else(|| usage("no user cache directory; specify --output DIR"))?;
    if let Some(file) = file {
        if mirror.is_some() || url.is_some() {
            return Err(usage(
                "--from-file conflicts with --mirror and --manifest-url",
            ));
        }
        let manifest = install_intel_pack(&fs::read(file)?, hash.as_deref(), None, &output)?;
        intel_summary("Installed", &manifest);
        return Ok(());
    }
    let url = url.or_else(|| {
        env::var("ARKNIGHTS_INTEL_MANIFEST_URL")
            .ok()
            .filter(|s| !s.is_empty())
    });
    let url = match (mirror, url) {
        (Some(prefix), url) => format!(
            "{}/{}",
            prefix.trim_end_matches('/'),
            url.as_deref().unwrap_or("manifest.json")
        ),
        (None, Some(url)) => url,
        (None, None) => {
            return Err(usage(
                "set ARKNIGHTS_INTEL_MANIFEST_URL or pass --manifest-url, --mirror or --from-file (see sync-intel --help)",
            ));
        }
    };
    let clean = url.split(['?', '#']).next().unwrap_or(&url);
    let (base, _) = clean
        .rsplit_once('/')
        .filter(|(base, _)| base.contains("://"))
        .ok_or_else(|| usage("expected a manifest URL with a directory and filename"))?;
    let bytes = download(&url)?;
    let mut remote: IntelPackManifest = serde_json::from_slice(&bytes)?;
    remote.validate()?;
    remote.sha256.make_ascii_lowercase();
    if hash.is_some_and(|h| !h.eq_ignore_ascii_case(&remote.sha256)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest SHA-256 differs from --sha256",
        ));
    }
    if !force && is_intel_current(&output, &remote) {
        intel_summary("Up to date", &remote);
        return Ok(());
    }
    let mut asset_url = format!("{base}/");
    for byte in remote.pack_filename.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            asset_url.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(asset_url, "%{byte:02X}").unwrap();
        }
    }
    let pack = download(&asset_url)?;
    let manifest = install_intel_pack(&pack, Some(&remote.sha256), Some(&bytes), &output)?;
    intel_summary("Installed", &manifest);
    Ok(())
}
