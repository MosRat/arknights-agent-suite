use crate::Region;
use serde_json::Value;
use std::io;
use winreg::{
    RegKey, RegValue,
    enums::{HKEY_CURRENT_USER, REG_BINARY},
};

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) fn decode(raw: &RegValue) -> io::Result<Value> {
    if raw.vtype != REG_BINARY {
        return Err(invalid("expected a REG_BINARY Unity PlayerPrefs value"));
    }
    let json = std::str::from_utf8(&raw.bytes).map_err(|e| invalid(e.to_string()))?;
    serde_json::from_str(json.trim_start_matches('\u{feff}').trim_end_matches('\0'))
        .map_err(|e| invalid(e.to_string()))
}

fn prefs_key(region: Region) -> io::Result<Option<RegKey>> {
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(region.prefs()) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

/// Prefer the current Unity setting, then try other copies (including older hashes).
pub(crate) fn common_setting<T>(
    region: Region,
    parse: impl Fn(&Value) -> io::Result<T>,
) -> io::Result<Option<T>> {
    let Some(key) = prefs_key(region)? else {
        return Ok(None);
    };
    const PREFERRED: &str = "common_setting_h2012961537";
    let read = |raw: RegValue| parse(&decode(&raw)?);
    let mut error = match key.get_raw_value(PREFERRED).and_then(&read) {
        Ok(value) => return Ok(Some(value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => Some(e),
    };
    for entry in key.enum_values() {
        let (name, raw) = entry?;
        if name.starts_with("common_setting_") && name != PREFERRED {
            match read(raw) {
                Ok(value) => return Ok(Some(value)),
                Err(e) => error = Some(e),
            }
        }
    }
    match error {
        Some(e) => Err(e),
        None => Ok(None),
    }
}

pub(crate) fn keyboard_setting(region: Region) -> io::Result<Option<Value>> {
    let Some(key) = prefs_key(region)? else {
        return Ok(None);
    };
    let mut latest = None;
    for item in key.enum_values() {
        let (name, raw) = item?;
        let Some(suffix) = name.strip_prefix("KEYBOARD_SETTING_V") else {
            continue;
        };
        let version = suffix
            .split('_')
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        if latest.as_ref().is_none_or(|(v, _)| version > *v) {
            latest = Some((version, raw));
        }
    }
    latest.map(|(_, raw)| decode(&raw)).transpose()
}
