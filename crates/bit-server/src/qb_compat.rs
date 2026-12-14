use axum::extract::{Form, Multipart, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bit_core::{AddOptions, Backend, FilePriority, ListFilter, QueueAction, Torrent};
use serde_json::{Value, json};
use std::collections::HashMap;

use crate::{AppState, err_resp};

/// Drop-in qBittorrent WebUI API v2 compatibility layer (`/api/v2/*`) so Sonarr, Radarr,
/// Prowlarr, Autobrr, and VueTorrent can connect directly to `bit serve`.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/v2/auth/login", post(|| async { "Ok." }))
        .route("/api/v2/auth/logout", post(|| async { "Ok." }))
        .route("/api/v2/app/version", get(|| async { "v5.0.3-bit" }))
        .route("/api/v2/app/webapiVersion", get(|| async { "2.11.2" }))
        .route(
            "/api/v2/app/buildInfo",
            get(|| async {
                Json(json!({
                    "qt": "0",
                    "libtorrent": "librqbit 9.1.0",
                    "boost": "0",
                    "openssl": "rust",
                    "bitness": 64
                }))
            }),
        )
        .route("/api/v2/app/preferences", get(qb_prefs))
        .route("/api/v2/transfer/info", get(qb_transfer_info))
        .route("/api/v2/transfer/speedLimitsMode", get(qb_alt_mode))
        .route(
            "/api/v2/transfer/toggleSpeedLimitsMode",
            post(qb_toggle_alt),
        )
        .route("/api/v2/torrents/info", get(qb_torrents_info))
        .route("/api/v2/torrents/properties", get(qb_properties))
        .route("/api/v2/torrents/files", get(qb_files))
        .route("/api/v2/torrents/trackers", get(qb_trackers))
        .route("/api/v2/torrents/pieceStates", get(qb_pieces))
        .route("/api/v2/torrents/add", post(qb_add))
        .route("/api/v2/torrents/start", post(qb_start))
        .route("/api/v2/torrents/resume", post(qb_start))
        .route("/api/v2/torrents/stop", post(qb_stop))
        .route("/api/v2/torrents/pause", post(qb_stop))
        .route("/api/v2/torrents/delete", post(qb_delete))
        .route("/api/v2/torrents/recheck", post(qb_recheck))
        .route("/api/v2/torrents/reannounce", post(qb_reannounce))
        .route("/api/v2/torrents/topPrio", post(qb_top_prio))
        .route("/api/v2/torrents/filePrio", post(qb_file_prio))
        .route("/api/v2/torrents/categories", get(qb_categories))
        .route("/api/v2/torrents/createCategory", post(qb_create_cat))
        .route("/api/v2/torrents/tags", get(qb_tags))
        .route("/api/v2/torrents/addTags", post(qb_add_tags))
        .route("/api/v2/log/main", get(qb_logs))
        .with_state(state)
}

fn default_backend(st: &AppState) -> bit_core::Result<std::sync::Arc<dyn Backend>> {
    st.mgr.backend(None)
}

async fn qb_prefs(State(st): State<AppState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.get_preferences().await {
            Ok(p) => Json(p).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_transfer_info(State(st): State<AppState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.get_transfer_stats().await {
            Ok(s) => Json(json!({
                "dl_info_speed": s.download_speed,
                "up_info_speed": s.upload_speed,
                "dl_info_data": s.downloaded_total,
                "up_info_data": s.uploaded_total,
                "dl_rate_limit": s.download_limit,
                "up_rate_limit": s.upload_limit,
                "dht_nodes": s.dht_nodes,
                "connection_status": s.connection_status,
            }))
            .into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_alt_mode(State(st): State<AppState>) -> String {
    let enabled = default_backend(&st).ok().map(|_| false).unwrap_or(false);
    if let Ok(b) = default_backend(&st)
        && let Ok(s) = b.get_transfer_stats().await
    {
        return if s.alt_speed_enabled {
            "1".into()
        } else {
            "0".into()
        };
    }
    if enabled { "1".into() } else { "0".into() }
}

async fn qb_toggle_alt(State(st): State<AppState>) -> StatusCode {
    if let Ok(b) = default_backend(&st) {
        let _ = b.toggle_alt_speed().await;
    }
    StatusCode::OK
}

async fn qb_torrents_info(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let b = match default_backend(&st) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let hashes = q
        .get("hashes")
        .map(|s| s.split('|').map(String::from).collect())
        .unwrap_or_default();
    let f = ListFilter {
        state: q.get("filter").cloned(),
        category: q.get("category").cloned(),
        tag: q.get("tag").cloned(),
        hashes,
        sort: q.get("sort").cloned(),
        reverse: q.get("reverse").map(|v| v == "true").unwrap_or(false),
        limit: q.get("limit").and_then(|s| s.parse().ok()),
        offset: q.get("offset").and_then(|s| s.parse().ok()),
        ..Default::default()
    };
    match b.list_torrents(&f).await {
        Ok(items) => {
            let mapped: Vec<Value> = items.into_iter().map(to_qb_json).collect();
            Json(mapped).into_response()
        }
        Err(e) => err_resp(e),
    }
}

fn to_qb_json(t: Torrent) -> Value {
    json!({
        "hash": t.hash,
        "name": t.name,
        "state": t.raw_state,
        "progress": t.progress,
        "size": t.size,
        "total_size": t.total_size,
        "downloaded": t.downloaded,
        "uploaded": t.uploaded,
        "dlspeed": t.download_speed,
        "upspeed": t.upload_speed,
        "ratio": t.ratio,
        "eta": t.eta,
        "num_seeds": t.num_seeds,
        "num_leechs": t.num_leeches,
        "priority": t.priority,
        "category": t.category,
        "tags": t.tags.join(", "),
        "save_path": t.save_path,
        "content_path": t.content_path,
        "tracker": t.tracker,
        "private": t.private,
        "seq_dl": t.sequential,
        "f_l_piece_prio": t.first_last_prio,
        "force_start": t.force_start,
        "super_seeding": t.super_seeding,
        "auto_tmm": t.auto_tmm,
        "dl_limit": t.download_limit,
        "up_limit": t.upload_limit,
        "added_on": t.added_at,
        "completion_on": t.completed_at,
    })
}

async fn qb_properties(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_properties(hash).await {
            Ok(p) => Json(p).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_files(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_files(hash).await {
            Ok(files) => {
                let mapped: Vec<Value> = files
                    .into_iter()
                    .map(|f| json!({"index": f.index, "name": f.path, "size": f.size, "progress": f.progress, "priority": f.priority.code(), "availability": f.availability}))
                    .collect();
                Json(mapped).into_response()
            }
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_trackers(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_trackers(hash).await {
            Ok(trs) => Json(trs).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_pieces(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_piece_states(hash).await {
            Ok(ps) => Json(ps).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_add(State(st): State<AppState>, mut mp: Multipart) -> Response {
    let mut opts = AddOptions::default();
    while let Ok(Some(field)) = mp.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "torrents" {
            if let Ok(bytes) = field.bytes().await {
                opts.torrent_bytes = Some(bytes.to_vec());
            }
            continue;
        }
        let val = field.text().await.unwrap_or_default();
        match name.as_str() {
            "urls" => opts.source = Some(val.lines().next().unwrap_or("").to_string()),
            "savepath" => opts.save_path = Some(val),
            "category" => opts.category = Some(val),
            "tags" => {
                opts.tags = val
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            }
            "paused" | "stopped" => opts.paused = val == "true",
            "sequentialDownload" => opts.sequential = val == "true",
            "firstLastPiecePrio" => opts.first_last_piece_prio = val == "true",
            "rename" => opts.rename = Some(val),
            _ => {}
        }
    }
    match st.mgr.add_torrent_smart(None, opts).await {
        Ok(_) => (StatusCode::OK, "Ok.").into_response(),
        Err(e) => err_resp(e),
    }
}

fn split_hashes(form: &HashMap<String, String>) -> Vec<String> {
    form.get("hashes")
        .map(|s| s.split('|').map(String::from).collect())
        .unwrap_or_default()
}

async fn qb_start(State(st): State<AppState>, Form(f): Form<HashMap<String, String>>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.start_torrents(&split_hashes(&f)).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_stop(State(st): State<AppState>, Form(f): Form<HashMap<String, String>>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.stop_torrents(&split_hashes(&f)).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_delete(State(st): State<AppState>, Form(f): Form<HashMap<String, String>>) -> Response {
    let del = f.get("deleteFiles").map(|v| v == "true").unwrap_or(false);
    match default_backend(&st) {
        Ok(b) => match b.remove_torrents(&split_hashes(&f), del).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_recheck(
    State(st): State<AppState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.recheck_torrents(&split_hashes(&f)).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_reannounce(
    State(st): State<AppState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.reannounce_torrents(&split_hashes(&f)).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_top_prio(
    State(st): State<AppState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    match default_backend(&st) {
        Ok(b) => match b
            .set_queue_priority(&split_hashes(&f), QueueAction::Top)
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_file_prio(
    State(st): State<AppState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hash = f.get("hash").map(String::as_str).unwrap_or("");
    let ids: Vec<usize> = f
        .get("id")
        .map(|s| s.split('|').filter_map(|p| p.parse().ok()).collect())
        .unwrap_or_default();
    let prio = FilePriority::from_code(f.get("priority").and_then(|s| s.parse().ok()).unwrap_or(1));
    match default_backend(&st) {
        Ok(b) => match b.set_file_priority(hash, &ids, prio).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_categories(State(st): State<AppState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.list_categories().await {
            Ok(cats) => {
                let mut m = serde_json::Map::new();
                for c in cats {
                    m.insert(
                        c.name.clone(),
                        json!({"name": c.name, "savePath": c.save_path}),
                    );
                }
                Json(Value::Object(m)).into_response()
            }
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_create_cat(
    State(st): State<AppState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let name = f.get("category").map(String::as_str).unwrap_or("");
    let sp = f.get("savePath").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.create_category(name, sp).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_tags(State(st): State<AppState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.list_tags().await {
            Ok(tags) => Json(tags).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_add_tags(
    State(st): State<AppState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let tags: Vec<String> = f
        .get("tags")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
        .unwrap_or_default();
    match default_backend(&st) {
        Ok(b) => match b.add_tags(&split_hashes(&f), &tags).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_logs(State(st): State<AppState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.get_logs(100).await {
            Ok(logs) => Json(logs).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
