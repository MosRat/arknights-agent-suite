//! Rich-text stripping and Arknights blackboard template interpolation.
use std::collections::BTreeMap;

/// Strip Arknights markup tags such as `<@ba.vup>`, `<$ba.stun>`, `</>` and `<color=...>`.
pub fn strip_rich_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.next_if_eq(&'n').is_some() {
            out.push('\n');
            continue;
        }
        if ch == '<' {
            let mut look = chars.clone();
            let is_tag = matches!(look.peek(), Some('@' | '$' | '/'))
                || look
                    .clone()
                    .take(12)
                    .collect::<String>()
                    .starts_with("color=");
            if is_tag {
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '>' {
                        closed = true;
                        break;
                    }
                }
                if closed {
                    continue;
                }
            }
        }
        out.push(ch);
    }
    out
}

/// Interpolate `{key}` / `{key:0%}` / `{-key:0.0}` placeholders using a blackboard map
/// and strip Arknights rich-text tags.
pub fn render_template(template: &str, blackboard: &BTreeMap<String, f64>) -> String {
    let stripped = strip_rich_text(template);
    if blackboard.is_empty() || !stripped.contains('{') {
        return stripped;
    }
    let lower: BTreeMap<String, f64> = blackboard
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), *v))
        .collect();
    let mut out = String::with_capacity(stripped.len());
    let bytes = stripped.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(end_rel) = stripped[i + 1..].find('}')
        {
            let token = &stripped[i + 1..i + 1 + end_rel];
            if let Some(rendered) = format_token(token, &lower) {
                out.push_str(&rendered);
                i += end_rel + 2;
                continue;
            }
        }
        let ch = stripped[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn format_token(token: &str, blackboard: &BTreeMap<String, f64>) -> Option<String> {
    let (raw_key, fmt) = match token.split_once(':') {
        Some((k, f)) => (k, Some(f)),
        None => (token, None),
    };
    let (negate, key) = match raw_key.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw_key),
    };
    let mut val = *blackboard.get(&key.to_ascii_lowercase())?;
    if negate {
        val = -val;
    }
    Some(match fmt {
        Some(f) if f.ends_with('%') => {
            let pct = val * 100.0;
            let decimals = f
                .trim_end_matches('%')
                .split_once('.')
                .map(|(_, frac)| frac.len())
                .unwrap_or(0);
            format!("{:.prec$}%", pct, prec = decimals)
        }
        Some(f) => {
            if let Some((_, frac)) = f.split_once('.') {
                format!("{:.prec$}", val, prec = frac.len())
            } else {
                format!("{}", val.round() as i64)
            }
        }
        None => format_clean_number(val),
    })
}

fn format_clean_number(val: f64) -> String {
    if (val - val.round()).abs() < 1e-6 {
        format!("{}", val.round() as i64)
    } else {
        let s = format!("{val:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tags_and_interpolates_blackboard() {
        let mut bb = BTreeMap::new();
        bb.insert("atk".into(), 0.85);
        bb.insert("cost".into(), 14.0);
        bb.insert("attack_speed".into(), -20.0);
        let text = "停止攻击，持续时间内逐渐回复<@ba.vup>{cost}</>点费用，攻击力+{atk:0%}，攻速{-attack_speed:0}";
        assert_eq!(
            render_template(text, &bb),
            "停止攻击，持续时间内逐渐回复14点费用，攻击力+85%，攻速20"
        );
    }

    #[test]
    fn preserves_unknown_placeholders() {
        let bb = BTreeMap::new();
        assert_eq!(
            render_template("value {missing:0%}", &bb),
            "value {missing:0%}"
        );
    }

    #[test]
    fn renders_literal_line_breaks_in_multiline_descriptions() {
        assert_eq!(
            strip_rich_text(r"first\n<@ba.kw>second</>"),
            "first\nsecond"
        );
    }
}
