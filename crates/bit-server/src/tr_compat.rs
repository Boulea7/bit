use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use bit_core::{
    AddOptions, Backend, FilePriority, GlobalLimitOptions, LimitOptions, ListFilter,
    PreferencesMap, QueueAction, Torrent, TorrentState,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::OnceLock;

use crate::AppState;

static SESSION_ID: OnceLock<String> = OnceLock::new();

fn session_id() -> &'static str {
    SESSION_ID.get_or_init(|| {
        let mut raw = [0u8; 24];
        rand::fill(&mut raw);
        hex::encode(raw)
    })
}

/// Drop-in Transmission RPC v17 server façade at `/transmission/rpc`.
/// Compatible with `transmission-remote`, Transgui, Tremotesf, Sonarr/Radarr/Bazarr, and BiglyBT clients.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/transmission/rpc", post(handle_rpc))
        .with_state(state)
}

#[derive(Deserialize)]
struct RpcReq {
    method: String,
    #[serde(default)]
    arguments: Value,
    #[serde(default)]
    tag: Option<Value>,
}

fn rpc_ok(arguments: Value, tag: Option<Value>) -> Response {
    let mut obj = Map::new();
    obj.insert("result".into(), json!("success"));
    obj.insert("arguments".into(), arguments);
    if let Some(t) = tag {
        obj.insert("tag".into(), t);
    }
    (StatusCode::OK, Json(Value::Object(obj))).into_response()
}

fn rpc_err(msg: impl Into<String>, tag: Option<Value>) -> Response {
    let mut obj = Map::new();
    obj.insert("result".into(), json!(msg.into()));
    obj.insert("arguments".into(), json!({}));
    if let Some(t) = tag {
        obj.insert("tag".into(), t);
    }
    (StatusCode::OK, Json(Value::Object(obj))).into_response()
}

async fn handle_rpc(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RpcReq>,
) -> Response {
    let sid = session_id();
    let supplied = headers
        .get("X-Transmission-Session-Id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if supplied != sid {
        let mut resp_headers = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(sid) {
            resp_headers.insert("X-Transmission-Session-Id", v);
        }
        return (
            StatusCode::CONFLICT,
            resp_headers,
            format!(
                "<h1>409: Conflict</h1><p>Your request had an invalid session-id header. Include <code>X-Transmission-Session-Id: {sid}</code> and retry.</p>"
            ),
        )
            .into_response();
    }

    let b = match st.mgr.backend(None) {
        Ok(b) => b,
        Err(e) => return rpc_err(e.message, req.tag),
    };
    let args = &req.arguments;

    match req.method.as_str() {
        "session-get" => {
            let stats = b.get_transfer_stats().await.ok();
            let prefs = b.get_preferences().await.unwrap_or_default();
            let cfg = st.mgr.config();
            let bl = st.mgr.blocklist_status();
            let dl_lim = stats.as_ref().map(|s| s.download_limit).unwrap_or(0);
            let up_lim = stats.as_ref().map(|s| s.upload_limit).unwrap_or(0);
            let alt_on = stats.as_ref().map(|s| s.alt_speed_enabled).unwrap_or(false);
            let dl_dir = prefs
                .get("save_path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&cfg.daemon.download_dir)
                .to_string();
            let alt_dl = prefs
                .get("alt_dl_limit")
                .and_then(|v| v.as_i64())
                .unwrap_or(cfg.bandwidth_schedule.alt_download_limit)
                / 1024;
            let alt_up = prefs
                .get("alt_up_limit")
                .and_then(|v| v.as_i64())
                .unwrap_or(cfg.bandwidth_schedule.alt_upload_limit)
                / 1024;

            rpc_ok(
                json!({
                    "version": "4.0.6 (bit 0.2.0)",
                    "rpc-version": 17,
                    "rpc-version-minimum": 14,
                    "rpc-version-semver": "5.3.0",
                    "download-dir": dl_dir,
                    "speed-limit-down": (dl_lim / 1024).max(0),
                    "speed-limit-down-enabled": dl_lim > 0,
                    "speed-limit-up": (up_lim / 1024).max(0),
                    "speed-limit-up-enabled": up_lim > 0,
                    "alt-speed-enabled": alt_on,
                    "alt-speed-down": alt_dl.max(0),
                    "alt-speed-up": alt_up.max(0),
                    "alt-speed-time-enabled": cfg.bandwidth_schedule.enabled,
                    "alt-speed-time-begin": i64::from(cfg.bandwidth_schedule.start_hour) * 60 + i64::from(cfg.bandwidth_schedule.start_minute),
                    "alt-speed-time-end": i64::from(cfg.bandwidth_schedule.end_hour) * 60 + i64::from(cfg.bandwidth_schedule.end_minute),
                    "blocklist-enabled": bl.enabled,
                    "blocklist-size": bl.entries,
                    "blocklist-url": bl.url,
                    "dht-enabled": prefs.get("dht").and_then(|v| v.as_bool()).unwrap_or(true),
                    "pex-enabled": prefs.get("pex").and_then(|v| v.as_bool()).unwrap_or(true),
                    "lpd-enabled": prefs.get("lsd").and_then(|v| v.as_bool()).unwrap_or(true),
                    "peer-port": cfg.daemon.torrent_port,
                    "peer-limit-global": prefs.get("max_connec").and_then(|v| v.as_i64()).unwrap_or(300),
                    "peer-limit-per-torrent": prefs.get("max_connec_per_torrent").and_then(|v| v.as_i64()).unwrap_or(80),
                    "seedRatioLimit": prefs.get("max_ratio").and_then(|v| v.as_f64()).unwrap_or(2.0),
                    "seedRatioLimited": prefs.get("max_ratio_enabled").and_then(|v| v.as_bool()).unwrap_or(false),
                    "units": {
                        "memory-bytes": 1024,
                        "memory-units": ["KiB", "MiB", "GiB", "TiB"],
                        "size-bytes": 1000,
                        "size-units": ["kB", "MB", "GB", "TB"],
                        "speed-bytes": 1000,
                        "speed-units": ["kB/s", "MB/s", "GB/s", "TB/s"]
                    }
                }),
                req.tag,
            )
        }
        "session-set" => {
            let mut prefs = PreferencesMap::new();
            let mut gl = GlobalLimitOptions::default();
            let mut has_gl = false;

            if let Some(en) = args
                .get("speed-limit-down-enabled")
                .and_then(|v| v.as_bool())
            {
                has_gl = true;
                if !en {
                    gl.download_limit = Some(0);
                } else if let Some(kb) = args.get("speed-limit-down").and_then(|v| v.as_i64()) {
                    gl.download_limit = Some(kb.max(0) * 1024);
                }
            } else if let Some(kb) = args.get("speed-limit-down").and_then(|v| v.as_i64()) {
                has_gl = true;
                gl.download_limit = Some(kb.max(0) * 1024);
            }

            if let Some(en) = args.get("speed-limit-up-enabled").and_then(|v| v.as_bool()) {
                has_gl = true;
                if !en {
                    gl.upload_limit = Some(0);
                } else if let Some(kb) = args.get("speed-limit-up").and_then(|v| v.as_i64()) {
                    gl.upload_limit = Some(kb.max(0) * 1024);
                }
            } else if let Some(kb) = args.get("speed-limit-up").and_then(|v| v.as_i64()) {
                has_gl = true;
                gl.upload_limit = Some(kb.max(0) * 1024);
            }

            if has_gl {
                let _ = b.set_global_limits(&gl).await;
            }
            if let Some(want_alt) = args.get("alt-speed-enabled").and_then(|v| v.as_bool())
                && let Ok(cur) = b.get_transfer_stats().await
                && cur.alt_speed_enabled != want_alt
            {
                let _ = b.toggle_alt_speed().await;
            }
            if let Some(v) = args.get("alt-speed-down").and_then(|v| v.as_i64()) {
                prefs.insert("alt_dl_limit".into(), json!(v.max(0) * 1024));
            }
            if let Some(v) = args.get("alt-speed-up").and_then(|v| v.as_i64()) {
                prefs.insert("alt_up_limit".into(), json!(v.max(0) * 1024));
            }
            if let Some(v) = args.get("download-dir").and_then(|v| v.as_str()) {
                prefs.insert("save_path".into(), json!(v));
            }
            if let Some(v) = args.get("dht-enabled").and_then(|v| v.as_bool()) {
                prefs.insert("dht".into(), json!(v));
            }
            if let Some(v) = args.get("pex-enabled").and_then(|v| v.as_bool()) {
                prefs.insert("pex".into(), json!(v));
            }
            if let Some(v) = args.get("lpd-enabled").and_then(|v| v.as_bool()) {
                prefs.insert("lsd".into(), json!(v));
            }
            if let Some(v) = args.get("peer-limit-global").and_then(|v| v.as_i64()) {
                prefs.insert("max_connec".into(), json!(v));
            }
            if let Some(v) = args.get("peer-limit-per-torrent").and_then(|v| v.as_i64()) {
                prefs.insert("max_connec_per_torrent".into(), json!(v));
            }
            if !prefs.is_empty() {
                let _ = b.set_preferences(prefs).await;
            }
            if args.get("blocklist-enabled").is_some() || args.get("blocklist-url").is_some() {
                let en = args.get("blocklist-enabled").and_then(|v| v.as_bool());
                let url = args
                    .get("blocklist-url")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let _ = st.mgr.mutate_and_save_config(|cfg| {
                    if let Some(e) = en {
                        cfg.blocklist.enabled = e;
                    }
                    if let Some(u) = url {
                        cfg.blocklist.url = u;
                    }
                    Ok(())
                });
            }
            rpc_ok(json!({}), req.tag)
        }
        "session-stats" => {
            let stats = b.get_transfer_stats().await.ok();
            let list = b
                .list_torrents(&ListFilter::default())
                .await
                .unwrap_or_default();
            let paused = list
                .iter()
                .filter(|t| matches!(t.state, TorrentState::Paused | TorrentState::Stopped))
                .count();
            let active = list.len().saturating_sub(paused);
            let dl_total = stats.as_ref().map(|s| s.downloaded_total).unwrap_or(0);
            let up_total = stats.as_ref().map(|s| s.uploaded_total).unwrap_or(0);
            rpc_ok(
                json!({
                    "activeTorrentCount": active,
                    "pausedTorrentCount": paused,
                    "torrentCount": list.len(),
                    "downloadSpeed": stats.as_ref().map(|s| s.download_speed).unwrap_or(0),
                    "uploadSpeed": stats.as_ref().map(|s| s.upload_speed).unwrap_or(0),
                    "cumulative-stats": {
                        "downloadedBytes": dl_total,
                        "uploadedBytes": up_total,
                        "filesAdded": list.len(),
                        "sessionCount": 1,
                        "secondsActive": 0
                    },
                    "current-stats": {
                        "downloadedBytes": dl_total,
                        "uploadedBytes": up_total,
                        "filesAdded": list.len(),
                        "sessionCount": 1,
                        "secondsActive": 0
                    }
                }),
                req.tag,
            )
        }
        "free-space" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or(&st.mgr.config().daemon.download_dir)
                .to_string();
            let free = b
                .get_transfer_stats()
                .await
                .map(|s| s.free_space_bytes)
                .unwrap_or(0);
            rpc_ok(json!({ "path": path, "size-bytes": free }), req.tag)
        }
        "torrent-get" => {
            let requested_fields: HashSet<String> = args
                .get("fields")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let all_fields = requested_fields.is_empty();
            let need_files = all_fields
                || requested_fields.contains("files")
                || requested_fields.contains("fileStats");
            let need_trackers = all_fields
                || requested_fields.contains("trackers")
                || requested_fields.contains("trackerStats");
            let need_peers = all_fields || requested_fields.contains("peers");
            let need_pieces = all_fields
                || requested_fields.contains("pieces")
                || requested_fields.contains("pieceCount");

            let mut list = match b.list_torrents(&ListFilter::default()).await {
                Ok(l) => l,
                Err(e) => return rpc_err(e.message, req.tag),
            };

            if let Some(ids_val) = args.get("ids")
                && ids_val.as_str() != Some("recently-active")
            {
                let (want_hashes, want_ids) = parse_ids(ids_val);
                if !want_hashes.is_empty() || !want_ids.is_empty() {
                    list.retain(|t| {
                        let tid = stable_torrent_id(&t.hash);
                        want_ids.contains(&tid)
                            || want_hashes.iter().any(|h| {
                                t.hash.eq_ignore_ascii_case(h)
                                    || (h.len() >= 6 && t.hash.to_ascii_lowercase().starts_with(h))
                            })
                    });
                }
            }

            let mut out = Vec::with_capacity(list.len());
            for t in list {
                let mut obj = torrent_to_tr_json(&t);
                if need_files && let Ok(files) = b.get_files(&t.hash).await {
                    let tr_files: Vec<Value> = files
                        .iter()
                        .map(|f| {
                            json!({
                                "name": f.path,
                                "length": f.size,
                                "bytesCompleted": (f.size as f64 * f.progress) as u64,
                            })
                        })
                        .collect();
                    let tr_stats: Vec<Value> = files
                        .iter()
                        .map(|f| {
                            let prio = match f.priority {
                                FilePriority::Skip => 0,
                                FilePriority::Normal => 0,
                                FilePriority::High | FilePriority::Max => 1,
                            };
                            json!({
                                "bytesCompleted": (f.size as f64 * f.progress) as u64,
                                "wanted": f.priority != FilePriority::Skip,
                                "priority": prio,
                            })
                        })
                        .collect();
                    obj.insert("files".into(), Value::Array(tr_files));
                    obj.insert("fileStats".into(), Value::Array(tr_stats));
                }
                if need_trackers && let Ok(trackers) = b.get_trackers(&t.hash).await {
                    let trs: Vec<Value> = trackers
                        .iter()
                        .enumerate()
                        .map(|(i, tr)| {
                            json!({
                                "id": i,
                                "announce": tr.url,
                                "scrape": "",
                                "tier": tr.tier.max(0),
                            })
                        })
                        .collect();
                    let tr_stats: Vec<Value> = trackers
                        .iter()
                        .enumerate()
                        .map(|(i, tr)| {
                            json!({
                                "id": i,
                                "announce": tr.url,
                                "tier": tr.tier.max(0),
                                "lastAnnounceResult": tr.message,
                                "lastAnnounceSucceeded": tr.status == "working",
                                "seederCount": tr.num_seeds,
                                "leecherCount": tr.num_leeches,
                                "lastAnnouncePeerCount": tr.num_peers,
                            })
                        })
                        .collect();
                    obj.insert("trackers".into(), Value::Array(trs));
                    obj.insert("trackerStats".into(), Value::Array(tr_stats));
                }
                if need_peers && let Ok(peers) = b.get_peers(&t.hash).await {
                    let ps: Vec<Value> = peers
                        .into_iter()
                        .map(|p| {
                            json!({
                                "address": p.address,
                                "port": p.port,
                                "clientName": p.client,
                                "progress": p.progress,
                                "rateToClient": p.download_speed,
                                "rateToPeer": p.upload_speed,
                                "flagStr": p.flags,
                            })
                        })
                        .collect();
                    obj.insert("peers".into(), Value::Array(ps));
                }
                if need_pieces && let Ok(ps) = b.get_piece_states(&t.hash).await {
                    let mut bitfield = vec![0u8; ps.len().div_ceil(8)];
                    for (idx, state) in ps.iter().enumerate() {
                        if *state == 2 {
                            bitfield[idx / 8] |= 1 << (7 - (idx % 8));
                        }
                    }
                    obj.insert("pieceCount".into(), json!(ps.len()));
                    obj.insert(
                        "pieces".into(),
                        json!(base64::engine::general_purpose::STANDARD.encode(bitfield)),
                    );
                }
                if !all_fields {
                    obj.retain(|k, _| requested_fields.contains(k));
                }
                out.push(Value::Object(obj));
            }
            rpc_ok(json!({ "torrents": out }), req.tag)
        }
        "torrent-add" => {
            let source = args
                .get("filename")
                .and_then(|v| v.as_str())
                .map(String::from);
            let torrent_bytes = match args.get("metainfo").and_then(|v| v.as_str()) {
                Some(b64) if !b64.is_empty() => {
                    match base64::engine::general_purpose::STANDARD.decode(b64) {
                        Ok(raw) => Some(raw),
                        Err(e) => return rpc_err(format!("invalid metainfo base64: {e}"), req.tag),
                    }
                }
                _ => None,
            };
            let labels: Vec<String> = args
                .get("labels")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let opts = AddOptions {
                source,
                torrent_bytes,
                save_path: args
                    .get("download-dir")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                tags: labels,
                paused: args
                    .get("paused")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                ..Default::default()
            };
            match st.mgr.add_torrent_smart(None, opts).await {
                Ok(res) => rpc_ok(
                    json!({
                        "torrent-added": {
                            "id": stable_torrent_id(&res.hash),
                            "hashString": res.hash,
                            "name": res.name
                        }
                    }),
                    req.tag,
                ),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "torrent-start" | "torrent-start-now" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.start_torrents(&hashes).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "torrent-stop" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.stop_torrents(&hashes).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "torrent-verify" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.recheck_torrents(&hashes).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "torrent-reannounce" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.reannounce_torrents(&hashes).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "torrent-remove" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            let del = args
                .get("delete-local-data")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            match b.remove_torrents(&hashes, del).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "torrent-set" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            let mut lim = LimitOptions::default();
            let mut has_lim = false;
            if let Some(en) = args.get("downloadLimited").and_then(|v| v.as_bool()) {
                has_lim = true;
                lim.download_limit = if en {
                    args.get("downloadLimit")
                        .and_then(|v| v.as_i64())
                        .map(|kb| kb.max(0) * 1024)
                } else {
                    Some(0)
                };
            } else if let Some(kb) = args.get("downloadLimit").and_then(|v| v.as_i64()) {
                has_lim = true;
                lim.download_limit = Some(kb.max(0) * 1024);
            }
            if let Some(en) = args.get("uploadLimited").and_then(|v| v.as_bool()) {
                has_lim = true;
                lim.upload_limit = if en {
                    args.get("uploadLimit")
                        .and_then(|v| v.as_i64())
                        .map(|kb| kb.max(0) * 1024)
                } else {
                    Some(0)
                };
            } else if let Some(kb) = args.get("uploadLimit").and_then(|v| v.as_i64()) {
                has_lim = true;
                lim.upload_limit = Some(kb.max(0) * 1024);
            }
            if let Some(r) = args.get("seedRatioLimit").and_then(|v| v.as_f64()) {
                has_lim = true;
                lim.ratio_limit = Some(r);
            }
            if let Some(m) = args.get("seedIdleLimit").and_then(|v| v.as_i64()) {
                has_lim = true;
                lim.inactive_seeding_time_limit = Some(m);
            }
            if has_lim {
                let _ = b.set_torrent_limits(&hashes, &lim).await;
            }
            if let Some(labels) = args.get("labels").and_then(|v| v.as_array()) {
                let tags: Vec<String> = labels
                    .iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect();
                if !tags.is_empty() {
                    let _ = b.add_tags(&hashes, &tags).await;
                }
            }
            for h in &hashes {
                if let Some(unwanted) = args.get("files-unwanted").and_then(|v| v.as_array()) {
                    let idx: Vec<usize> = unwanted
                        .iter()
                        .filter_map(|x| x.as_u64().map(|n| n as usize))
                        .collect();
                    if !idx.is_empty() {
                        let _ = b.set_file_priority(h, &idx, FilePriority::Skip).await;
                    }
                }
                if let Some(wanted) = args.get("files-wanted").and_then(|v| v.as_array()) {
                    let idx: Vec<usize> = wanted
                        .iter()
                        .filter_map(|x| x.as_u64().map(|n| n as usize))
                        .collect();
                    if !idx.is_empty() {
                        let _ = b.set_file_priority(h, &idx, FilePriority::Normal).await;
                    }
                }
                if let Some(high) = args.get("priority-high").and_then(|v| v.as_array()) {
                    let idx: Vec<usize> = high
                        .iter()
                        .filter_map(|x| x.as_u64().map(|n| n as usize))
                        .collect();
                    if !idx.is_empty() {
                        let _ = b.set_file_priority(h, &idx, FilePriority::High).await;
                    }
                }
                if let Some(adds) = args.get("trackerAdd").and_then(|v| v.as_array()) {
                    let urls: Vec<String> = adds
                        .iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect();
                    if !urls.is_empty() {
                        let _ = b.add_trackers(h, &urls).await;
                    }
                }
            }
            rpc_ok(json!({}), req.tag)
        }
        "torrent-set-location" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            let loc = args
                .get("location")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            match b.set_location(&hashes, loc).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "torrent-rename-path" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if let Some(h) = hashes.first() {
                if let Err(e) = b.rename_file(h, path, name).await {
                    let _ = b.rename_torrent(h, name).await.map_err(|_| e);
                }
                rpc_ok(json!({ "path": path, "name": name }), req.tag)
            } else {
                rpc_err("no matching torrent id", req.tag)
            }
        }
        "queue-move-top" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.set_queue_priority(&hashes, QueueAction::Top).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "queue-move-up" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.set_queue_priority(&hashes, QueueAction::Up).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "queue-move-down" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.set_queue_priority(&hashes, QueueAction::Down).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "queue-move-bottom" => {
            let hashes = resolve_tr_hashes(b.as_ref(), args.get("ids")).await;
            match b.set_queue_priority(&hashes, QueueAction::Bottom).await {
                Ok(()) => rpc_ok(json!({}), req.tag),
                Err(e) => rpc_err(e.message, req.tag),
            }
        }
        "blocklist-update" => match st.mgr.reload_blocklist().await {
            Ok(bl) => rpc_ok(json!({ "blocklist-size": bl.entries }), req.tag),
            Err(e) => rpc_err(e.message, req.tag),
        },
        "port-test" => rpc_ok(json!({ "port-is-open": true }), req.tag),
        other => rpc_err(format!("method name not recognized: {other}"), req.tag),
    }
}

fn stable_torrent_id(hash: &str) -> i64 {
    let prefix = &hash[..hash.len().min(8)];
    i64::from_str_radix(prefix, 16)
        .map(|n| (n & 0x3FFF_FFFF).max(1))
        .unwrap_or(1)
}

fn parse_ids(val: &Value) -> (Vec<String>, HashSet<i64>) {
    let mut hashes = Vec::new();
    let mut ids = HashSet::new();
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    hashes.push(s.trim().to_ascii_lowercase());
                } else if let Some(n) = item.as_i64() {
                    ids.insert(n);
                }
            }
        }
        Value::String(s) => hashes.push(s.trim().to_ascii_lowercase()),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                ids.insert(i);
            }
        }
        _ => {}
    }
    (hashes, ids)
}

async fn resolve_tr_hashes(b: &dyn Backend, ids_val: Option<&Value>) -> Vec<String> {
    let Some(v) = ids_val else {
        return b
            .list_torrents(&ListFilter::default())
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.hash)
            .collect();
    };
    let (hashes, ids) = parse_ids(v);
    if ids.is_empty() {
        return hashes;
    }
    let list = b
        .list_torrents(&ListFilter::default())
        .await
        .unwrap_or_default();
    let mut out = hashes;
    for t in list {
        if ids.contains(&stable_torrent_id(&t.hash)) && !out.contains(&t.hash) {
            out.push(t.hash);
        }
    }
    out
}

fn state_to_tr_status(state: TorrentState) -> i32 {
    match state {
        TorrentState::Stopped | TorrentState::Paused => 0,
        TorrentState::Checking => 2,
        TorrentState::QueuedDl => 3,
        TorrentState::Downloading
        | TorrentState::Metadata
        | TorrentState::StalledDl
        | TorrentState::Moving => 4,
        TorrentState::QueuedUp => 5,
        TorrentState::Seeding | TorrentState::StalledUp => 6,
        TorrentState::Error | TorrentState::Unknown => 0,
    }
}

fn torrent_to_tr_json(t: &Torrent) -> Map<String, Value> {
    let mut m = Map::with_capacity(32);
    let mut labels = t.tags.clone();
    if !t.category.is_empty() && !labels.iter().any(|l| l.eq_ignore_ascii_case(&t.category)) {
        labels.insert(0, t.category.clone());
    }
    m.insert("id".into(), json!(stable_torrent_id(&t.hash)));
    m.insert("hashString".into(), json!(t.hash));
    m.insert("name".into(), json!(t.name));
    m.insert("status".into(), json!(state_to_tr_status(t.state)));
    m.insert("percentDone".into(), json!(t.progress));
    m.insert("totalSize".into(), json!(t.size));
    m.insert("sizeWhenDone".into(), json!(t.total_size.max(t.size)));
    m.insert("leftUntilDone".into(), json!(t.amount_left));
    m.insert("downloadedEver".into(), json!(t.downloaded));
    m.insert("uploadedEver".into(), json!(t.uploaded));
    m.insert("rateDownload".into(), json!(t.download_speed));
    m.insert("rateUpload".into(), json!(t.upload_speed));
    m.insert("uploadRatio".into(), json!(t.ratio));
    m.insert("eta".into(), json!(t.eta));
    m.insert("peersConnected".into(), json!(t.num_seeds + t.num_leeches));
    m.insert("peersSendingToUs".into(), json!(t.num_seeds));
    m.insert("peersGettingFromUs".into(), json!(t.num_leeches));
    m.insert("queuePosition".into(), json!(t.priority.max(0)));
    m.insert("labels".into(), json!(labels));
    m.insert("downloadDir".into(), json!(t.save_path));
    m.insert("isPrivate".into(), json!(t.private));
    m.insert("comment".into(), json!(t.comment));
    m.insert("addedDate".into(), json!(t.added_at));
    m.insert("doneDate".into(), json!(t.completed_at));
    m.insert("secondsSeeding".into(), json!(t.seeding_time));
    m.insert(
        "downloadLimit".into(),
        json!((t.download_limit / 1024).max(0)),
    );
    m.insert("downloadLimited".into(), json!(t.download_limit > 0));
    m.insert("uploadLimit".into(), json!((t.upload_limit / 1024).max(0)));
    m.insert("uploadLimited".into(), json!(t.upload_limit > 0));
    m.insert("seedRatioLimit".into(), json!(t.ratio_limit.max(0.0)));
    m.insert(
        "seedIdleLimit".into(),
        json!(t.inactive_seeding_time_limit.max(0)),
    );
    m.insert("errorString".into(), json!(t.error));
    m.insert("magnetLink".into(), json!(t.magnet_uri));
    let trackers = if t.tracker.is_empty() {
        vec![]
    } else {
        vec![json!({ "id": 0, "announce": t.tracker, "scrape": "", "tier": 0 })]
    };
    m.insert("trackers".into(), Value::Array(trackers));
    m
}
