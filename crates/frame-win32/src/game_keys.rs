use crate::prefs::{common_setting, invalid, keyboard_setting};
use crate::{Bindings, Region};
use serde_json::Value;
use std::io;

fn virtual_key(id: &str) -> Option<u16> {
    let lower = id.to_ascii_lowercase();
    let k = lower
        .strip_prefix("key")
        .filter(|_| !lower.starts_with("keypad"))
        .unwrap_or(&lower);
    for prefix in ["keypad", "numpad"] {
        if let Some(digit) = k
            .strip_prefix(prefix)
            .filter(|d| d.len() == 1 && d.as_bytes()[0].is_ascii_digit())
        {
            return Some(0x60 + u16::from(digit.as_bytes()[0] - b'0'));
        }
    }
    let ascii = k
        .strip_prefix("alpha")
        .or_else(|| k.strip_prefix("num"))
        .unwrap_or(k);
    if ascii.len() == 1 && ascii.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(ascii.as_bytes()[0].to_ascii_uppercase().into());
    }
    if let Some(n) = k
        .strip_prefix('f')
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Some(0x6f + n);
    }
    Some(match k {
        "backspace" => 8,
        "tab" => 9,
        "enter" | "return" | "keypadenter" | "numpadenter" => 13,
        "shift" => 16,
        "control" | "ctrl" => 17,
        "alt" => 18,
        "capslock" => 20,
        "escape" | "esc" => 27,
        "space" => 32,
        "pageup" => 33,
        "pagedown" => 34,
        "end" => 35,
        "home" => 36,
        "left" | "leftarrow" | "arrowleft" => 37,
        "up" | "uparrow" | "arrowup" => 38,
        "right" | "rightarrow" | "arrowright" => 39,
        "down" | "downarrow" | "arrowdown" => 40,
        "insert" => 45,
        "delete" => 46,
        "numlock" => 144,
        "lshift" | "leftshift" => 160,
        "rshift" | "rightshift" => 161,
        "lctrl" | "leftctrl" | "leftcontrol" => 162,
        "rctrl" | "rightctrl" | "rightcontrol" => 163,
        "lalt" | "leftalt" => 164,
        "ralt" | "rightalt" => 165,
        "keypadmultiply" | "numpadmultiply" => 106,
        "keypadplus" | "keypadadd" | "numpadplus" | "numpadadd" => 107,
        "keypadminus" | "keypadsubtract" | "numpadminus" | "numpadsubtract" => 109,
        "keypadperiod" | "keypaddecimal" | "numpadperiod" | "numpaddecimal" => 110,
        "keypaddivide" | "numpaddivide" => 111,
        "semicolon" | ";" | ":" => 186,
        "equals" | "equal" | "plus" | "=" | "+" => 187,
        "comma" | "," | "<" => 188,
        "minus" | "-" | "_" => 189,
        "period" | "." | ">" => 190,
        "slash" | "/" | "?" => 191,
        "backquote" | "grave" | "tilde" | "backtick" | "~" | "`" => 192,
        "leftbracket" | "[" | "{" => 219,
        "backslash" | "\\" | "|" => 220,
        "rightbracket" | "]" | "}" => 221,
        "quote" | "apostrophe" | "'" => 222,
        _ => return None,
    })
}

fn lookup<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|v| lookup(v, key))),
        Value::Array(list) => list.iter().find_map(|v| lookup(v, key)),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BindingSource {
    Defaults,
    Registry,
}

pub fn detect_key_bindings(region: Region) -> io::Result<Bindings> {
    detect_key_bindings_with_source(region).map(|(bindings, _)| bindings)
}
pub fn detect_key_bindings_with_source(region: Region) -> io::Result<(Bindings, BindingSource)> {
    parse_bindings(keyboard_setting(region)?.as_ref())
}
fn parse_bindings(settings: Option<&Value>) -> io::Result<(Bindings, BindingSource)> {
    let mut keys = Bindings::default();
    if let Some(settings) = settings {
        if !settings.is_object() && !settings.is_array() {
            return Err(invalid("expected keyboard settings object or array"));
        }
        let battle = settings.get("normalBattle").unwrap_or(settings);
        for (key, dest) in [
            ("pauseBattle", &mut keys.pause),
            ("changeSpeed", &mut keys.speed),
            ("releaseSkill", &mut keys.skill),
            ("retreatChar", &mut keys.retreat),
        ] {
            if let Some(entry) = lookup(battle, key) {
                let id = entry
                    .get("keyId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid(format!("missing or invalid {key}.keyId in {entry}")))?;
                *dest = virtual_key(id)
                    .ok_or_else(|| invalid(format!("unrecognized {key}.keyId {id:?}")))?;
            }
        }
        return Ok((keys, BindingSource::Registry));
    }
    Ok((keys, BindingSource::Defaults))
}

pub fn detect_ui_scaler(region: Region) -> io::Result<Option<f64>> {
    common_setting(region, |value| parse_ui_scaler(Some(value))).map(Option::flatten)
}
fn parse_ui_scaler(settings: Option<&Value>) -> io::Result<Option<f64>> {
    settings
        .and_then(|s| s.get("uiScaler"))
        .map(|v| {
            v.as_f64()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid uiScaler"))
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn key_ids_and_sources() {
        for (id, vk) in [
            ("keySpace", 32),
            ("SPACE", 32),
            ("keyEsc", 27),
            ("keyTAB", 9),
            ("keyReturn", 13),
            ("keyBackspace", 8),
            ("keyDelete", 46),
            ("keyInsert", 45),
            ("keyHome", 36),
            ("keyEnd", 35),
            ("keyPageUp", 33),
            ("keyPageDown", 34),
            ("keyCapsLock", 20),
            ("keyLShift", 160),
            ("keyRShift", 161),
            ("keyLCtrl", 162),
            ("keyRCtrl", 163),
            ("keyLAlt", 164),
            ("keyRAlt", 165),
            ("keyUpArrow", 38),
            ("F24", 135),
            ("AlPhAz", 90),
            ("NuM7", 55),
            ("Keypad3", 99),
            ("keypadPlus", 107),
            ("keySlash", 191),
            ("keyBackslash", 220),
        ] {
            assert_eq!(virtual_key(id), Some(vk), "{id}");
        }
        assert_eq!(parse_bindings(None).unwrap().1, BindingSource::Defaults);
        let value = json!({"normalBattle":[{"pauseBattle":{"keyId":"f24"}}]});
        let (bindings, source) = parse_bindings(Some(&value)).unwrap();
        assert_eq!((bindings.pause, source), (135, BindingSource::Registry));
        let err = parse_bindings(Some(&json!({"changeSpeed":{"keyId":"Unknown123"}}))).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("changeSpeed") && err.to_string().contains("Unknown123"));
    }
    #[test]
    fn scaler_binary_padding() {
        let raw = winreg::RegValue {
            vtype: winreg::enums::REG_BINARY,
            bytes: "\u{feff}{\"uiScaler\":0.25}\0\0\0".as_bytes().into(),
        };
        assert_eq!(
            parse_ui_scaler(Some(&crate::prefs::decode(&raw).unwrap())).unwrap(),
            Some(0.25)
        );
        assert_eq!(parse_ui_scaler(None).unwrap(), None);
        assert!(parse_ui_scaler(Some(&json!({"uiScaler":false}))).is_err());
    }
}
