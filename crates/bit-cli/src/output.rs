use bit_core::BitError;
use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, Default)]
pub struct OutputOpts {
    pub json: bool,
    pub jsonl: bool,
    pub fields: Option<String>,
    pub compact: bool,
    pub quiet: bool,
}

impl OutputOpts {
    pub fn structured(&self) -> bool {
        self.json || self.jsonl || self.fields.is_some()
    }
}

/// Projects selected dotted or top-level keys from a JSON object or array of objects.
pub fn project_fields(val: Value, fields_csv: &str) -> Value {
    let keys: Vec<String> = fields_csv
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if keys.is_empty() {
        return val;
    }
    match val {
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| pick_keys(v, &keys)).collect())
        }
        Value::Object(map) => {
            // If wrapper has a primary list array like `torrents` or `results`, project inside it.
            if let Some(Value::Array(items)) = map.get("torrents") {
                let mut m = map.clone();
                m.insert(
                    "torrents".into(),
                    Value::Array(items.iter().cloned().map(|v| pick_keys(v, &keys)).collect()),
                );
                return Value::Object(m);
            }
            if let Some(Value::Array(items)) = map.get("results") {
                let mut m = map.clone();
                m.insert(
                    "results".into(),
                    Value::Array(items.iter().cloned().map(|v| pick_keys(v, &keys)).collect()),
                );
                return Value::Object(m);
            }
            pick_keys(Value::Object(map), &keys)
        }
        other => other,
    }
}

fn pick_keys(val: Value, keys: &[String]) -> Value {
    let Value::Object(map) = val else {
        return val;
    };
    let mut out = Map::new();
    for k in keys {
        if let Some(v) = lookup_dotted(&map, k) {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

fn lookup_dotted<'a>(map: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    let mut parts = path.split('.');
    let first = parts.next()?;
    let mut cur = map.get(first)?;
    for p in parts {
        cur = cur.as_object()?.get(p)?;
    }
    Some(cur)
}

pub fn emit_value<T: Serialize>(opts: &OutputOpts, data: &T) -> bit_core::Result<()> {
    let mut val = serde_json::to_value(data)?;
    if let Some(fields) = &opts.fields {
        val = project_fields(val, fields);
    }
    if opts.jsonl {
        match val {
            Value::Array(arr) => {
                for item in arr {
                    println!("{}", serde_json::to_string(&item)?);
                }
            }
            other => println!("{}", serde_json::to_string(&other)?),
        }
        return Ok(());
    }
    println!("{}", serde_json::to_string_pretty(&val)?);
    Ok(())
}

pub fn emit_error(opts: &OutputOpts, err: &BitError) {
    if opts.structured() {
        eprintln!(
            "{}",
            serde_json::to_string_pretty(&err.to_json()).unwrap_or_else(|_| err.to_string())
        );
    } else {
        eprintln!("error [{:?}]: {}", err.code, err.message);
        if let Some(h) = &err.hint {
            eprintln!("hint: {h}");
        }
    }
}

pub fn fmt_bytes(b: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut v = b as f64;
    let mut i = 0usize;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn fmt_speed(bps: u64) -> String {
    if bps == 0 {
        "-".into()
    } else {
        format!("{}/s", fmt_bytes(bps))
    }
}

pub fn fmt_eta(eta: i64) -> String {
    if !(0..8_640_000).contains(&eta) {
        "∞".into()
    } else if eta == 0 {
        "done".into()
    } else if eta < 60 {
        format!("{eta}s")
    } else if eta < 3600 {
        format!("{}m{}s", eta / 60, eta % 60)
    } else if eta < 86400 {
        format!("{}h{}m", eta / 3600, (eta % 3600) / 60)
    } else {
        format!("{}d{}h", eta / 86400, (eta % 86400) / 3600)
    }
}

pub fn truncate(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else if max_chars > 1 {
        let mut out: String = chars[..max_chars - 1].iter().collect();
        out.push('…');
        out
    } else {
        chars[..max_chars].iter().collect()
    }
}

pub fn short_hash(h: &str) -> &str {
    &h[..h.len().min(10)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn projects_selected_fields_on_arrays() {
        let data = json!([
            { "hash": "abc", "name": "Debian", "size": 100, "extra": true },
            { "hash": "def", "name": "Ubuntu", "size": 200, "extra": false }
        ]);
        let out = project_fields(data, "hash,name");
        assert_eq!(
            out,
            json!([
                { "hash": "abc", "name": "Debian" },
                { "hash": "def", "name": "Ubuntu" }
            ])
        );
    }
}
