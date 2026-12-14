use regex::Regex;
use std::sync::OnceLock;
use url::Url;

use crate::{Torrent, Tracker};

const SENSITIVE_QUERY_KEYS: &[&str] = &[
    "passkey",
    "authkey",
    "torrent_pass",
    "apikey",
    "api_key",
    "token",
    "secret",
    "key",
    "pid",
    "sign",
    "signature",
    "auth",
    "sid",
    "cookie",
];

fn path_passkey_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(/[a-f0-9]{24,64})(/|$)").expect("valid regex"))
}

fn inline_kv_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i)((?:passkey|authkey|torrent_pass|apikey|api_key|token|secret)=)([^&\s"']+)"#,
        )
        .expect("valid regex")
    })
}

fn url_in_text_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"https?://[^\s"'<>]+"#).expect("valid regex"))
}

pub fn contains_secret_url(raw: &str) -> bool {
    if raw.is_empty() {
        return false;
    }
    if let Ok(u) = Url::parse(raw) {
        if !u.username().is_empty() || u.password().is_some() {
            return true;
        }
        for (k, _) in u.query_pairs() {
            let lower = k.to_ascii_lowercase();
            if SENSITIVE_QUERY_KEYS.contains(&lower.as_str()) {
                return true;
            }
        }
        return path_passkey_re().is_match(u.path());
    }
    inline_kv_re().is_match(raw) || path_passkey_re().is_match(raw)
}

pub fn redact_url(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let Ok(mut u) = Url::parse(raw) else {
        return redact_string(raw);
    };

    if u.password().is_some() {
        let _ = u.set_password(Some("REDACTED"));
    }

    if u.query().is_some() {
        let pairs: Vec<(String, String)> = u
            .query_pairs()
            .map(|(k, v)| {
                if SENSITIVE_QUERY_KEYS.contains(&k.to_ascii_lowercase().as_str()) {
                    (k.into_owned(), "REDACTED".to_string())
                } else {
                    (k.into_owned(), v.into_owned())
                }
            })
            .collect();
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            ser.append_pair(&k, &v);
        }
        let encoded = ser.finish();
        u.set_query(if encoded.is_empty() {
            None
        } else {
            Some(&encoded)
        });
    }

    let path = u.path().to_string();
    if path_passkey_re().is_match(&path) {
        let replaced = path_passkey_re()
            .replace_all(&path, "/REDACTED$2")
            .into_owned();
        u.set_path(&replaced);
    }

    u.to_string()
}

pub fn redact_string(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let step1 = url_in_text_re().replace_all(input, |caps: &regex::Captures| {
        redact_url(caps.get(0).map(|m| m.as_str()).unwrap_or_default())
    });
    inline_kv_re()
        .replace_all(&step1, "${1}REDACTED")
        .into_owned()
}

pub fn redact_magnet(raw: &str) -> String {
    let Ok(mut u) = Url::parse(raw) else {
        return redact_string(raw);
    };
    if !u.scheme().eq_ignore_ascii_case("magnet") {
        return redact_string(raw);
    }
    let mut changed = false;
    let pairs: Vec<(String, String)> = u
        .query_pairs()
        .map(|(k, v)| {
            if k == "tr" {
                let red = redact_url(&v);
                if red != v {
                    changed = true;
                }
                (k.into_owned(), red)
            } else {
                (k.into_owned(), v.into_owned())
            }
        })
        .collect();
    if !changed {
        return raw.to_string();
    }
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        ser.append_pair(&k, &v);
    }
    u.set_query(Some(&ser.finish()));
    u.to_string()
}

pub fn redact_torrent(mut t: Torrent) -> Torrent {
    t.tracker = redact_url(&t.tracker);
    t.error = redact_string(&t.error);
    if !t.magnet_uri.is_empty() {
        t.magnet_uri = redact_magnet(&t.magnet_uri);
    }
    t
}

pub fn redact_trackers(trackers: Vec<Tracker>) -> Vec<Tracker> {
    trackers
        .into_iter()
        .map(|mut tr| {
            tr.url = redact_url(&tr.url);
            tr.message = redact_string(&tr.message);
            tr
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_query_path_basic_auth_and_magnet_passkeys() {
        let u1 =
            "https://pt.example.org/announce.php?passkey=0123456789abcdef0123456789abcdef&ipv6=1";
        assert!(contains_secret_url(u1));
        let r1 = redact_url(u1);
        assert!(!r1.contains("0123456789abcdef"));
        assert!(r1.contains("passkey=REDACTED"));

        let u2 = "https://pt.example.org/0123456789abcdef0123456789abcdef/announce";
        assert!(contains_secret_url(u2));
        let r2 = redact_url(u2);
        assert!(!r2.contains("0123456789abcdef"));
        assert!(r2.contains("/REDACTED/announce"));

        let mag = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=https%3A%2F%2Fpt.example.org%2Fannounce%3Fpasskey%3Ddeadbeef0123456789abcdef01234567";
        let rmag = redact_magnet(mag);
        assert!(!rmag.contains("deadbeef"));
        assert!(rmag.contains("REDACTED"));
    }
}
