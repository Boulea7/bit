use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use url::Url;
use walkdir::WalkDir;

use crate::bencode::{self, Value};
use crate::redact::{contains_secret_url, redact_magnet, redact_url};
use crate::{AuditIssue, AuditReport, BitError, MetaFile, Result, TorrentMeta};

#[derive(Debug, Clone, Default)]
pub struct CreateOptions {
    pub input_path: String,
    pub name: Option<String>,
    pub trackers: Vec<String>,
    pub webseeds: Vec<String>,
    pub private: bool,
    pub source: Option<String>,
    pub comment: Option<String>,
    pub created_by: Option<String>,
    pub piece_length: u64,
    pub include_junk: bool,
}

pub fn recommended_piece_length(total_bytes: u64, is_bdmv: bool) -> u64 {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    if is_bdmv {
        if total_bytes >= 64 * GIB {
            return 32 * MIB;
        }
        if total_bytes >= 16 * GIB {
            return 16 * MIB;
        }
    }
    match total_bytes {
        0..=67_108_864 => 64 * KIB,
        67_108_865..=268_435_456 => 256 * KIB,
        268_435_457..=536_870_912 => 512 * KIB,
        536_870_913..=1_073_741_824 => MIB,
        1_073_741_825..=2_147_483_648 => 2 * MIB,
        2_147_483_649..=8_589_934_592 => 4 * MIB,
        8_589_934_593..=17_179_869_184 => 8 * MIB,
        17_179_869_185..=68_719_476_736 => 16 * MIB,
        _ => 32 * MIB,
    }
}

pub fn inspect_file(path: impl AsRef<Path>) -> Result<TorrentMeta> {
    let bytes = fs::read(path)?;
    inspect_bytes(&bytes)
}

pub fn inspect_source(source: &str) -> Result<TorrentMeta> {
    let trimmed = source.trim();
    if trimmed.to_ascii_lowercase().starts_with("magnet:?") {
        return parse_magnet(trimmed);
    }
    if Path::new(trimmed).exists() {
        return inspect_file(trimmed);
    }
    Err(BitError::invalid_input(format!(
        "cannot inspect source \"{}\": expected magnet URI or existing .torrent file",
        redact_url(trimmed)
    )))
}

pub fn inspect_bytes(data: &[u8]) -> Result<TorrentMeta> {
    let root = bencode::decode(data)?;
    let info = root
        .dict_get("info")
        .ok_or_else(|| BitError::invalid_input("torrent missing info dictionary"))?;
    let raw_info = bencode::extract_raw_info_bytes(data)?;

    let name = info
        .dict_get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let private = info
        .dict_get("private")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        == 1;
    let source = info
        .dict_get("source")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let announce = root
        .dict_get("announce")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let piece_length = info
        .dict_get("piece length")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as u64;
    let comment = root
        .dict_get("comment")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let created_by = root
        .dict_get("created by")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let creation_date = root
        .dict_get("creation date")
        .and_then(Value::as_i64)
        .unwrap_or(0);

    let has_v1 = info.dict_get("pieces").is_some();
    let has_v2 = info
        .dict_get("meta version")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        == 2
        || info.dict_get("file tree").is_some();

    let format = match (has_v1, has_v2) {
        (true, true) => "hybrid",
        (false, true) => "v2",
        _ => "v1",
    }
    .to_string();

    let info_hash_v1 = if has_v1 || !has_v2 {
        hex::encode(Sha1::digest(raw_info))
    } else {
        String::new()
    };
    let info_hash_v2 = if has_v2 {
        hex::encode(Sha256::digest(raw_info))
    } else {
        String::new()
    };

    let mut piece_count = info
        .dict_get("pieces")
        .and_then(Value::as_bytes)
        .map(|b| b.len() / 20)
        .unwrap_or(0);

    let announce_list = parse_announce_list(root.dict_get("announce-list"));
    let url_list = parse_url_list(root.dict_get("url-list"));

    let mut files = Vec::new();
    let mut total_size = 0u64;

    if let Some(file_list) = info.dict_get("files").and_then(Value::as_list) {
        for item in file_list {
            let length = item
                .dict_get("length")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0) as u64;
            let parts: Vec<String> = item
                .dict_get("path")
                .and_then(Value::as_list)
                .map(|l| l.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if parts.is_empty() {
                continue;
            }
            if parts
                .last()
                .map(|s| s.starts_with("_____padding_file_"))
                .unwrap_or(false)
            {
                continue;
            }
            files.push(MetaFile {
                path: parts.join("/"),
                length,
            });
            total_size += length;
        }
    } else if let Some(len) = info.dict_get("length").and_then(Value::as_i64) {
        let l = len.max(0) as u64;
        files.push(MetaFile {
            path: name.clone(),
            length: l,
        });
        total_size = l;
    } else if let Some(tree) = info.dict_get("file tree").and_then(Value::as_dict) {
        walk_v2_file_tree(tree, &[], &mut files, &mut total_size);
    }

    if piece_count == 0 && piece_length > 0 && total_size > 0 {
        piece_count = total_size.div_ceil(piece_length) as usize;
    }

    let (is_bdmv, is_bdiso) = detect_bluray(&name, &files);
    let mut meta = TorrentMeta {
        format,
        info_hash_v1,
        info_hash_v2,
        name,
        private,
        source,
        announce,
        announce_list,
        url_list,
        piece_length,
        piece_count,
        total_size,
        file_count: files.len(),
        files,
        comment,
        created_by,
        creation_date,
        is_bdmv,
        is_bdiso,
        magnet_uri: String::new(),
        contains_passkey: false,
    };
    meta.contains_passkey = has_passkey(&meta);
    meta.magnet_uri = build_magnet(&meta);
    Ok(meta)
}

pub fn parse_magnet(raw: &str) -> Result<TorrentMeta> {
    let u = Url::parse(raw.trim())
        .map_err(|e| BitError::invalid_input(format!("invalid magnet URI: {e}")))?;
    if !u.scheme().eq_ignore_ascii_case("magnet") {
        return Err(BitError::invalid_input("URI is not a magnet link"));
    }

    let mut meta = TorrentMeta {
        format: "magnet".to_string(),
        magnet_uri: raw.trim().to_string(),
        ..Default::default()
    };

    for (k, v) in u.query_pairs() {
        match k.as_ref() {
            "dn" => meta.name = v.into_owned(),
            "xt" => {
                let lower = v.to_ascii_lowercase();
                if let Some(hash) = lower.strip_prefix("urn:btih:") {
                    if hash.len() == 32
                        && let Some(decoded) = decode_base32_20(hash)
                    {
                        meta.info_hash_v1 = hex::encode(decoded);
                        continue;
                    }
                    meta.info_hash_v1 = hash.to_string();
                } else if let Some(hash) = lower.strip_prefix("urn:btmh:1220") {
                    meta.info_hash_v2 = hash.to_string();
                }
            }
            "tr" => {
                let tr = v.into_owned();
                if meta.announce.is_empty() {
                    meta.announce = tr.clone();
                }
                meta.announce_list.push(vec![tr]);
            }
            "ws" => meta.url_list.push(v.into_owned()),
            _ => {}
        }
    }

    if meta.info_hash_v1.is_empty() && meta.info_hash_v2.is_empty() {
        return Err(BitError::invalid_input(
            "magnet URI missing valid btih or btmh infohash",
        ));
    }
    meta.contains_passkey = has_passkey(&meta);
    Ok(meta)
}

pub fn build_magnet(meta: &TorrentMeta) -> String {
    if meta.info_hash_v1.is_empty() && meta.info_hash_v2.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    if !meta.info_hash_v1.is_empty() {
        parts.push(format!("xt=urn:btih:{}", meta.info_hash_v1));
    }
    if !meta.info_hash_v2.is_empty() {
        parts.push(format!("xt=urn:btmh:1220{}", meta.info_hash_v2));
    }
    if !meta.name.is_empty() {
        parts.push(format!("dn={}", urlencoding::encode(&meta.name)));
    }
    // Never embed private or secret-bearing tracker URLs in generated magnets.
    if !meta.private {
        let mut seen = HashSet::new();
        let mut push_tr = |tr: &str| {
            if tr.is_empty() || !seen.insert(tr.to_string()) || contains_secret_url(tr) {
                return;
            }
            parts.push(format!("tr={}", urlencoding::encode(tr)));
        };
        push_tr(&meta.announce);
        for tier in &meta.announce_list {
            for tr in tier {
                push_tr(tr);
            }
        }
    }
    format!("magnet:?{}", parts.join("&"))
}

pub fn redact_meta(mut meta: TorrentMeta) -> TorrentMeta {
    meta.announce = redact_url(&meta.announce);
    meta.announce_list = meta
        .announce_list
        .into_iter()
        .map(|tier| tier.into_iter().map(|tr| redact_url(&tr)).collect())
        .collect();
    meta.magnet_uri = redact_magnet(&meta.magnet_uri);
    meta
}

pub fn create_torrent(opts: &CreateOptions) -> Result<(Vec<u8>, TorrentMeta)> {
    let input = Path::new(&opts.input_path);
    let md = fs::metadata(input)?;
    let name = opts.name.clone().unwrap_or_else(|| {
        input
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "release".to_string())
    });

    let mut entries: Vec<(std::path::PathBuf, Vec<String>, u64)> = Vec::new();
    let mut total_size = 0u64;

    if md.is_file() {
        entries.push((input.to_path_buf(), vec![], md.len()));
        total_size = md.len();
    } else if md.is_dir() {
        for entry in WalkDir::new(input).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.is_dir() {
                continue;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy();
            if !opts.include_junk
                && (is_junk_filename(&fname)
                    || p.components()
                        .any(|c| c.as_os_str().to_string_lossy().starts_with(".AppleDouble")))
            {
                continue;
            }
            let rel = p
                .strip_prefix(input)
                .map_err(|e| BitError::invalid_input(e.to_string()))?;
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            entries.push((p.to_path_buf(), parts, len));
            total_size += len;
        }
        if entries.is_empty() {
            return Err(BitError::invalid_input(
                "input directory contains no regular files",
            ));
        }
        entries.sort_by(|a, b| a.1.cmp(&b.1));
    } else {
        return Err(BitError::invalid_input(
            "input path must be a regular file or directory",
        ));
    }

    let meta_files: Vec<MetaFile> = entries
        .iter()
        .map(|(_, parts, len)| MetaFile {
            path: if parts.is_empty() {
                name.clone()
            } else {
                parts.join("/")
            },
            length: *len,
        })
        .collect();
    let (is_bdmv, _) = detect_bluray(&name, &meta_files);

    let piece_len = if opts.piece_length > 0 {
        opts.piece_length
    } else {
        recommended_piece_length(total_size, is_bdmv)
    };
    if piece_len < 16384 || !piece_len.is_power_of_two() {
        return Err(BitError::invalid_input(format!(
            "piece length {piece_len} must be a power of two >= 16384"
        )));
    }

    let pieces = hash_concatenated_files(&entries, piece_len as usize)?;

    let mut info = BTreeMap::new();
    info.insert(b"name".to_vec(), Value::str_val(&name));
    info.insert(b"piece length".to_vec(), Value::Int(piece_len as i64));
    info.insert(b"pieces".to_vec(), Value::Bytes(pieces));
    if opts.private {
        info.insert(b"private".to_vec(), Value::Int(1));
    }
    if let Some(src) = &opts.source
        && !src.is_empty()
    {
        info.insert(b"source".to_vec(), Value::str_val(src));
    }
    if md.is_file() {
        info.insert(b"length".to_vec(), Value::Int(total_size as i64));
    } else {
        let mut fl = Vec::with_capacity(entries.len());
        for (_, parts, len) in &entries {
            let mut d = BTreeMap::new();
            d.insert(b"length".to_vec(), Value::Int(*len as i64));
            d.insert(
                b"path".to_vec(),
                Value::List(parts.iter().map(Value::str_val).collect()),
            );
            fl.push(Value::Dict(d));
        }
        info.insert(b"files".to_vec(), Value::List(fl));
    }

    let mut root = BTreeMap::new();
    root.insert(b"info".to_vec(), Value::Dict(info));
    root.insert(
        b"created by".to_vec(),
        Value::str_val(opts.created_by.as_deref().unwrap_or("bit/0.2")),
    );
    root.insert(
        b"creation date".to_vec(),
        Value::Int(chrono::Utc::now().timestamp()),
    );
    if let Some(comment) = &opts.comment
        && !comment.is_empty()
    {
        root.insert(b"comment".to_vec(), Value::str_val(comment));
    }
    if !opts.trackers.is_empty() {
        root.insert(b"announce".to_vec(), Value::str_val(&opts.trackers[0]));
        if opts.trackers.len() > 1 {
            let tiers = opts
                .trackers
                .iter()
                .map(|tr| Value::List(vec![Value::str_val(tr)]))
                .collect();
            root.insert(b"announce-list".to_vec(), Value::List(tiers));
        }
    }
    if opts.webseeds.len() == 1 {
        root.insert(b"url-list".to_vec(), Value::str_val(&opts.webseeds[0]));
    } else if opts.webseeds.len() > 1 {
        root.insert(
            b"url-list".to_vec(),
            Value::List(opts.webseeds.iter().map(Value::str_val).collect()),
        );
    }

    let encoded = bencode::encode(&Value::Dict(root));
    let meta = inspect_bytes(&encoded)?;
    Ok((encoded, meta))
}

pub fn audit_torrent_file(path: impl AsRef<Path>) -> Result<AuditReport> {
    let target = path.as_ref().display().to_string();
    let bytes = fs::read(path)?;
    audit_torrent_bytes(&target, &bytes)
}

pub fn audit_torrent_bytes(target: &str, data: &[u8]) -> Result<AuditReport> {
    let meta = inspect_bytes(data)?;
    let rec_piece = recommended_piece_length(meta.total_size, meta.is_bdmv);
    let mut passed = true;
    let mut pt_ready = meta.private;
    let mut bd_compliant = true;
    let mut issues = Vec::new();

    let mut add = |sev: &str, code: &str, msg: String, hint: &str| {
        if sev == "error" {
            passed = false;
        }
        issues.push(AuditIssue {
            severity: sev.to_string(),
            code: code.to_string(),
            message: msg,
            hint: hint.to_string(),
        });
    };

    if !meta.private {
        add(
            "warning",
            "NOT_PRIVATE",
            "BEP 27 private flag is not set (private != 1)".to_string(),
            "Private trackers require private=1 to disable DHT/PEX/LSD; recreate with `bit meta create --private`",
        );
    }
    if meta.format == "v2" {
        add(
            "warning",
            "BT_V2_ONLY",
            "Torrent uses BitTorrent v2-only format (BEP 52)".to_string(),
            "Many NexusPHP/Gazelle PT sites still reject v2-only torrents; prefer v1 for broad compatibility",
        );
    }
    if meta.contains_passkey {
        add(
            "warning",
            "EMBEDDED_PASSKEY",
            "Announce URL embeds a passkey or secret token".to_string(),
            "Never redistribute this .torrent file publicly; `bit` automatically redacts passkeys in outputs",
        );
    }
    if meta.announce.to_ascii_lowercase().starts_with("http://") {
        add(
            "info",
            "PLAINTEXT_HTTP_TRACKER",
            "Primary tracker uses unencrypted HTTP instead of HTTPS".to_string(),
            "Prefer HTTPS announce URLs when available to protect passkeys in transit",
        );
    }
    if meta.piece_count > 3000 {
        add(
            "warning",
            "HIGH_PIECE_COUNT",
            format!("Piece count ({}) exceeds 3000", meta.piece_count),
            "Use larger pieces (16 MiB for BD25/BD50, 32 MiB for UHD BD66/BD100)",
        );
    }
    if meta.total_size >= (16 << 30) && meta.piece_length > 0 && meta.piece_length < (8 << 20) {
        add(
            "warning",
            "SMALL_PIECE_FOR_LARGE_RELEASE",
            "Large release (>16 GiB) uses pieces smaller than 8 MiB".to_string(),
            "PT/BD upload guidelines generally expect 16 MiB or 32 MiB pieces for full discs/remuxes",
        );
    }
    for f in &meta.files {
        let base = Path::new(&f.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if is_junk_filename(&base) {
            add(
                "error",
                "JUNK_FILE_INCLUDED",
                format!("Release includes disallowed OS/temp junk file: {}", f.path),
                "Remove junk files before packing the torrent",
            );
        }
    }
    if meta.is_bdmv {
        audit_bdmv_paths(&meta.files, &mut bd_compliant, &mut add);
    }
    if pt_ready && !passed {
        pt_ready = false;
    }

    Ok(AuditReport {
        target: target.to_string(),
        passed,
        pt_ready,
        bd_compliant,
        recommended_piece_bytes: rec_piece,
        meta: Some(redact_meta(meta)),
        issues,
    })
}

pub fn audit_directory(dir: impl AsRef<Path>) -> Result<AuditReport> {
    let root = dir.as_ref();
    let mut files = Vec::new();
    let mut total_size = 0u64;
    for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(root)
            .unwrap_or(entry.path())
            .to_string_lossy()
            .replace('\\', "/");
        let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
        files.push(MetaFile {
            path: rel,
            length: len,
        });
        total_size += len;
    }

    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "directory".to_string());
    let (is_bdmv, is_bdiso) = detect_bluray(&name, &files);
    let rec_piece = recommended_piece_length(total_size, is_bdmv);

    let mut passed = true;
    let mut pt_ready = true;
    let mut bd_compliant = true;
    let mut issues = Vec::new();
    let mut add = |sev: &str, code: &str, msg: String, hint: &str| {
        if sev == "error" {
            passed = false;
            pt_ready = false;
        }
        issues.push(AuditIssue {
            severity: sev.to_string(),
            code: code.to_string(),
            message: msg,
            hint: hint.to_string(),
        });
    };

    for f in &files {
        let base = Path::new(&f.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if is_junk_filename(&base) {
            add(
                "error",
                "JUNK_FILE_INCLUDED",
                format!(
                    "Directory contains disallowed OS/temp junk file: {}",
                    f.path
                ),
                "Delete junk files or pack with `bit meta create` which strips them automatically",
            );
        }
    }
    if is_bdmv {
        audit_bdmv_paths(&files, &mut bd_compliant, &mut add);
    }

    Ok(AuditReport {
        target: root.display().to_string(),
        passed,
        pt_ready,
        bd_compliant,
        recommended_piece_bytes: rec_piece,
        meta: Some(TorrentMeta {
            format: "directory".to_string(),
            name,
            total_size,
            file_count: files.len(),
            files,
            is_bdmv,
            is_bdiso,
            ..Default::default()
        }),
        issues,
    })
}

fn audit_bdmv_paths<F>(files: &[MetaFile], bd_compliant: &mut bool, add: &mut F)
where
    F: FnMut(&str, &str, String, &str),
{
    let (mut has_index, mut has_mobj, mut has_stream, mut has_cert, mut has_archive) =
        (false, false, false, false, false);
    for f in files {
        let lower = f.path.replace('\\', "/").to_ascii_lowercase();
        if lower == "bdmv/index.bdmv" || lower.ends_with("/bdmv/index.bdmv") {
            has_index = true;
        }
        if lower == "bdmv/movieobject.bdmv" || lower.ends_with("/bdmv/movieobject.bdmv") {
            has_mobj = true;
        }
        if (lower.starts_with("bdmv/stream/") || lower.contains("/bdmv/stream/"))
            && lower.ends_with(".m2ts")
        {
            has_stream = true;
        }
        if lower.starts_with("certificate/") || lower.contains("/certificate/") {
            has_cert = true;
        }
        if lower.ends_with(".rar") || lower.ends_with(".zip") || lower.ends_with(".7z") {
            has_archive = true;
        }
    }

    if !has_index || !has_mobj || !has_stream {
        *bd_compliant = false;
        add(
            "error",
            "BDMV_STRUCTURE_INCOMPLETE",
            "BDMV release is missing required index.bdmv, MovieObject.bdmv, or STREAM/*.m2ts files"
                .to_string(),
            "Preserve the complete untouched BDMV folder structure",
        );
    }
    if !has_cert {
        add(
            "warning",
            "BDMV_MISSING_CERTIFICATE",
            "BDMV release has no CERTIFICATE directory".to_string(),
            "Many PT/BD trackers require preserving the CERTIFICATE folder alongside BDMV",
        );
    }
    if has_archive {
        *bd_compliant = false;
        add(
            "error",
            "BDMV_ARCHIVED",
            "BDMV release contains RAR/ZIP/7z archives".to_string(),
            "Private Blu-ray trackers forbid packing BDMV folders into compressed archives",
        );
    }
}

fn hash_concatenated_files(
    entries: &[(std::path::PathBuf, Vec<String>, u64)],
    piece_len: usize,
) -> Result<Vec<u8>> {
    let mut pieces = Vec::new();
    let mut hasher = Sha1::new();
    let mut current = 0usize;
    let mut buf = vec![0u8; 256 * 1024];

    for (path, _, _) in entries {
        let mut f = File::open(path)?;
        loop {
            let to_read = buf.len().min(piece_len - current);
            let n = f.read(&mut buf[..to_read])?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            current += n;
            if current == piece_len {
                pieces.extend_from_slice(&hasher.finalize_reset());
                current = 0;
            }
        }
    }
    if current > 0 {
        pieces.extend_from_slice(&hasher.finalize());
    }
    Ok(pieces)
}

fn walk_v2_file_tree(
    node: &BTreeMap<Vec<u8>, Value>,
    prefix: &[String],
    files: &mut Vec<MetaFile>,
    total: &mut u64,
) {
    for (k, v) in node {
        let Some(sub) = v.as_dict() else { continue };
        let key_str = String::from_utf8_lossy(k).into_owned();
        if key_str.is_empty() {
            let len = sub
                .get(b"length".as_slice())
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0) as u64;
            files.push(MetaFile {
                path: prefix.join("/"),
                length: len,
            });
            *total += len;
        } else {
            let mut next = prefix.to_vec();
            next.push(key_str);
            walk_v2_file_tree(sub, &next, files, total);
        }
    }
}

fn detect_bluray(name: &str, files: &[MetaFile]) -> (bool, bool) {
    let mut is_bdmv = name.to_ascii_lowercase().contains("bdmv");
    let mut is_bdiso = false;
    for f in files {
        let clean = f.path.replace('\\', "/").to_ascii_lowercase();
        if clean.starts_with("bdmv/") || clean.contains("/bdmv/") || clean.ends_with("index.bdmv") {
            is_bdmv = true;
        }
        if clean.ends_with(".iso")
            && (f.length >= (10 << 30)
                || clean.contains("bd")
                || clean.contains("bluray")
                || clean.contains("uhd"))
        {
            is_bdiso = true;
        }
    }
    (is_bdmv, is_bdiso)
}

fn has_passkey(meta: &TorrentMeta) -> bool {
    if contains_secret_url(&meta.announce) {
        return true;
    }
    meta.announce_list
        .iter()
        .flatten()
        .any(|tr| contains_secret_url(tr))
}

fn parse_announce_list(v: Option<&Value>) -> Vec<Vec<String>> {
    let Some(tiers) = v.and_then(Value::as_list) else {
        return Vec::new();
    };
    tiers
        .iter()
        .filter_map(|t| {
            let urls: Vec<String> = t.as_list()?.iter().filter_map(Value::as_str).collect();
            if urls.is_empty() { None } else { Some(urls) }
        })
        .collect()
}

fn parse_url_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Bytes(b)) if !b.is_empty() => vec![String::from_utf8_lossy(b).into_owned()],
        Some(Value::List(items)) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn is_junk_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        ".ds_store" | "thumbs.db" | "desktop.ini" | ".spotlight-v100" | ".trashes"
    ) || lower.starts_with("._")
        || lower.ends_with(".!qb")
        || lower.ends_with(".part")
        || lower.ends_with(".tmp")
        || lower.ends_with(".crdownload")
}

fn decode_base32_20(s: &str) -> Option<[u8; 20]> {
    let mut out = [0u8; 20];
    let mut bit_buf: u32 = 0;
    let mut bit_cnt: u8 = 0;
    let mut idx = 0usize;
    for ch in s.bytes() {
        let val = match ch.to_ascii_uppercase() {
            b'A'..=b'Z' => ch.to_ascii_uppercase() - b'A',
            b'2'..=b'7' => ch - b'2' + 26,
            _ => return None,
        };
        bit_buf = (bit_buf << 5) | u32::from(val);
        bit_cnt += 5;
        if bit_cnt >= 8 {
            bit_cnt -= 8;
            if idx < 20 {
                out[idx] = ((bit_buf >> bit_cnt) & 0xff) as u8;
                idx += 1;
            }
        }
    }
    if idx == 20 { Some(out) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn create_inspect_and_audit_bdmv_release() {
        let tmp = tempdir().unwrap();
        let bdmv = tmp.path().join("Movie.2025.2160p.UHD.Blu-ray.HEVC-GRP");
        fs::create_dir_all(bdmv.join("BDMV/STREAM")).unwrap();
        fs::create_dir_all(bdmv.join("CERTIFICATE")).unwrap();
        fs::write(bdmv.join("BDMV/index.bdmv"), b"INDX0200").unwrap();
        fs::write(bdmv.join("BDMV/MovieObject.bdmv"), b"MOBJ0200").unwrap();
        fs::write(bdmv.join("BDMV/STREAM/00001.m2ts"), vec![1u8; 40_000]).unwrap();
        fs::write(bdmv.join("CERTIFICATE/id.bdmv"), b"BDID").unwrap();
        fs::write(bdmv.join(".DS_Store"), b"junk").unwrap();

        let dir_rep = audit_directory(&bdmv).unwrap();
        assert!(!dir_rep.passed);

        let (raw, meta) = create_torrent(&CreateOptions {
            input_path: bdmv.display().to_string(),
            trackers: vec![
                "https://pt.example.org/announce.php?passkey=0123456789abcdef0123456789abcdef"
                    .to_string(),
            ],
            private: true,
            source: Some("EXAMPLE-PT".to_string()),
            ..Default::default()
        })
        .unwrap();

        assert!(meta.private && meta.is_bdmv && meta.contains_passkey);
        assert_eq!(meta.info_hash_v1.len(), 40);
        assert!(!meta.magnet_uri.contains("0123456789abcdef"));

        let rep = audit_torrent_bytes("release.torrent", &raw).unwrap();
        assert!(rep.passed && rep.pt_ready && rep.bd_compliant);
        assert!(!rep.meta.unwrap().announce.contains("0123456789abcdef"));
    }
}
