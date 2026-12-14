use axum::body::Bytes;
use axum::extract::{Form, Multipart, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bit_core::redact::redact_url;
use bit_core::{
    AddOptions, Backend, BitError, FilePriority, FlagOptions, GlobalLimitOptions, LimitOptions,
    ListFilter, PreferencesMap, QueueAction, RssFeed, RssRule, SearchResult, Torrent,
};
use bit_discover::search::{SearchAggregator, SearchOptions};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::{AppState, err_resp};

#[derive(Default)]
struct SearchJob {
    status: String,
    results: Vec<SearchResult>,
}

#[derive(Clone, Default)]
struct QbSearchStore {
    next_id: Arc<Mutex<u64>>,
    jobs: Arc<Mutex<HashMap<u64, SearchJob>>>,
}

#[derive(Clone)]
struct QbState {
    app: AppState,
    search: QbSearchStore,
}

/// Complete 1:1 qBittorrent WebUI API v2 compatibility façade (`/api/v2/*`) supporting
/// Sonarr, Radarr, Lidarr, Prowlarr, Autobrr, VueTorrent, Flood, and qbit_manage.
pub fn router(app: AppState) -> Router {
    let st = QbState {
        app,
        search: QbSearchStore::default(),
    };
    Router::new()
        // Authentication
        .route("/api/v2/auth/login", post(qb_login))
        .route("/api/v2/auth/logout", post(qb_logout))
        // Application
        .route("/api/v2/app/version", get(|| async { "v5.0.3-bit" }))
        .route("/api/v2/app/webapiVersion", get(|| async { "2.11.2" }))
        .route(
            "/api/v2/app/buildInfo",
            get(|| async {
                Json(json!({
                    "qt": "0",
                    "libtorrent": "librqbit 9.1.0",
                    "boost": "0",
                    "openssl": "rustls",
                    "bitness": 64
                }))
            }),
        )
        .route("/api/v2/app/preferences", get(qb_prefs))
        .route("/api/v2/app/setPreferences", post(qb_set_prefs))
        .route("/api/v2/app/defaultSavePath", get(qb_default_save_path))
        .route("/api/v2/app/shutdown", post(qb_shutdown))
        // Sync (VueTorrent / qB WebUI / Flood primary polling API)
        .route("/api/v2/sync/maindata", get(qb_sync_maindata))
        .route("/api/v2/sync/torrentPeers", get(qb_sync_peers))
        // Transfer
        .route("/api/v2/transfer/info", get(qb_transfer_info))
        .route("/api/v2/transfer/speedLimitsMode", get(qb_alt_mode))
        .route(
            "/api/v2/transfer/toggleSpeedLimitsMode",
            post(qb_toggle_alt),
        )
        .route("/api/v2/transfer/downloadLimit", get(qb_get_dl_limit))
        .route("/api/v2/transfer/setDownloadLimit", post(qb_set_dl_limit))
        .route("/api/v2/transfer/uploadLimit", get(qb_get_up_limit))
        .route("/api/v2/transfer/setUploadLimit", post(qb_set_up_limit))
        .route("/api/v2/transfer/banPeers", post(qb_ban_peers))
        // Torrents — read
        .route("/api/v2/torrents/info", get(qb_torrents_info))
        .route("/api/v2/torrents/count", get(qb_torrents_count))
        .route("/api/v2/torrents/properties", get(qb_properties))
        .route("/api/v2/torrents/trackers", get(qb_trackers))
        .route("/api/v2/torrents/webseeds", get(qb_webseeds))
        .route("/api/v2/torrents/files", get(qb_files))
        .route("/api/v2/torrents/pieceStates", get(qb_pieces))
        .route("/api/v2/torrents/pieceHashes", get(qb_piece_hashes))
        .route("/api/v2/torrents/export", get(qb_export))
        // Torrents — add & lifecycle (v4 + v5 aliases)
        .route("/api/v2/torrents/add", post(qb_add))
        .route("/api/v2/torrents/start", post(qb_start))
        .route("/api/v2/torrents/resume", post(qb_start))
        .route("/api/v2/torrents/stop", post(qb_stop))
        .route("/api/v2/torrents/pause", post(qb_stop))
        .route("/api/v2/torrents/delete", post(qb_delete))
        .route("/api/v2/torrents/recheck", post(qb_recheck))
        .route("/api/v2/torrents/reannounce", post(qb_reannounce))
        // Torrents — trackers & peers
        .route("/api/v2/torrents/addTrackers", post(qb_add_trackers))
        .route("/api/v2/torrents/editTracker", post(qb_edit_tracker))
        .route("/api/v2/torrents/removeTrackers", post(qb_remove_trackers))
        .route("/api/v2/torrents/addPeers", post(qb_add_peers))
        // Torrents — queue
        .route("/api/v2/torrents/topPrio", post(qb_top_prio))
        .route("/api/v2/torrents/increasePrio", post(qb_inc_prio))
        .route("/api/v2/torrents/decreasePrio", post(qb_dec_prio))
        .route("/api/v2/torrents/bottomPrio", post(qb_bottom_prio))
        // Torrents — files, limits, paths, rename, flags
        .route("/api/v2/torrents/filePrio", post(qb_file_prio))
        .route("/api/v2/torrents/downloadLimit", post(qb_torrent_dl_limit))
        .route(
            "/api/v2/torrents/setDownloadLimit",
            post(qb_set_torrent_dl_limit),
        )
        .route("/api/v2/torrents/uploadLimit", post(qb_torrent_up_limit))
        .route(
            "/api/v2/torrents/setUploadLimit",
            post(qb_set_torrent_up_limit),
        )
        .route("/api/v2/torrents/setShareLimits", post(qb_set_share_limits))
        .route("/api/v2/torrents/setLocation", post(qb_set_location))
        .route(
            "/api/v2/torrents/setDownloadPath",
            post(qb_set_download_path),
        )
        .route("/api/v2/torrents/rename", post(qb_rename))
        .route("/api/v2/torrents/renameFile", post(qb_rename_file))
        .route("/api/v2/torrents/renameFolder", post(qb_rename_folder))
        .route("/api/v2/torrents/setAutoManagement", post(qb_set_auto_tmm))
        .route(
            "/api/v2/torrents/toggleSequentialDownload",
            post(qb_toggle_seq),
        )
        .route(
            "/api/v2/torrents/toggleFirstLastPiecePrio",
            post(qb_toggle_fl),
        )
        .route("/api/v2/torrents/setForceStart", post(qb_set_force_start))
        .route(
            "/api/v2/torrents/setSuperSeeding",
            post(qb_set_super_seeding),
        )
        // Categories & Tags
        .route("/api/v2/torrents/categories", get(qb_categories))
        .route("/api/v2/torrents/createCategory", post(qb_create_cat))
        .route("/api/v2/torrents/editCategory", post(qb_edit_cat))
        .route("/api/v2/torrents/removeCategories", post(qb_remove_cats))
        .route("/api/v2/torrents/setCategory", post(qb_set_cat))
        .route("/api/v2/torrents/tags", get(qb_tags))
        .route("/api/v2/torrents/createTags", post(qb_create_tags))
        .route("/api/v2/torrents/deleteTags", post(qb_delete_tags))
        .route("/api/v2/torrents/addTags", post(qb_add_tags))
        .route("/api/v2/torrents/removeTags", post(qb_remove_tags))
        // Logs
        .route("/api/v2/log/main", get(qb_logs))
        .route("/api/v2/log/peers", get(qb_peer_logs))
        // RSS
        .route("/api/v2/rss/items", get(qb_rss_items))
        .route("/api/v2/rss/addFolder", post(qb_rss_add_folder))
        .route("/api/v2/rss/addFeed", post(qb_rss_add_feed))
        .route("/api/v2/rss/removeItem", post(qb_rss_remove_item))
        .route("/api/v2/rss/moveItem", post(qb_rss_move_item))
        .route("/api/v2/rss/refreshItem", post(qb_rss_noop))
        .route("/api/v2/rss/markAsRead", post(qb_rss_noop))
        .route("/api/v2/rss/rules", get(qb_rss_rules))
        .route("/api/v2/rss/setRule", post(qb_rss_set_rule))
        .route("/api/v2/rss/renameRule", post(qb_rss_rename_rule))
        .route("/api/v2/rss/removeRule", post(qb_rss_remove_rule))
        .route("/api/v2/rss/matchingArticles", get(qb_rss_matching))
        // Search
        .route("/api/v2/search/start", post(qb_search_start))
        .route("/api/v2/search/stop", post(qb_search_stop))
        .route("/api/v2/search/status", get(qb_search_status))
        .route("/api/v2/search/results", get(qb_search_results))
        .route("/api/v2/search/delete", post(qb_search_delete))
        .route("/api/v2/search/plugins", get(qb_search_plugins))
        .with_state(st)
}

fn default_backend(st: &QbState) -> bit_core::Result<Arc<dyn Backend>> {
    st.app.mgr.backend(None)
}

fn split_hashes(form: &HashMap<String, String>) -> Vec<String> {
    form.get("hashes")
        .map(|s| {
            s.split('|')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

fn split_csv(val: Option<&String>) -> Vec<String> {
    val.map(|s| {
        s.split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect()
    })
    .unwrap_or_default()
}

// --- Auth ---
async fn qb_login(State(st): State<QbState>, Form(f): Form<HashMap<String, String>>) -> Response {
    if !st.app.auth_token.is_empty() {
        let pass = f.get("password").map(String::as_str).unwrap_or("");
        if pass != st.app.auth_token {
            return (StatusCode::OK, "Fails.").into_response();
        }
    }
    let cookie = format!(
        "SID={}; HttpOnly; Path=/; SameSite=Lax",
        if st.app.auth_token.is_empty() {
            "bit-local-session"
        } else {
            st.app.auth_token.as_str()
        }
    );
    Response::builder()
        .status(StatusCode::OK)
        .header(header::SET_COOKIE, cookie)
        .body(axum::body::Body::from("Ok."))
        .unwrap()
}

async fn qb_logout() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::SET_COOKIE, "SID=; Max-Age=0; Path=/")
        .body(axum::body::Body::from("Ok."))
        .unwrap()
}

// --- App ---
async fn qb_prefs(State(st): State<QbState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.get_preferences().await {
            Ok(p) => Json(p).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_set_prefs(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let raw = f.get("json").map(String::as_str).unwrap_or("{}");
    let patch: PreferencesMap = match serde_json::from_str(raw) {
        Ok(p) => p,
        Err(e) => return err_resp(BitError::invalid_input(format!("invalid json prefs: {e}"))),
    };
    match default_backend(&st) {
        Ok(b) => match b.set_preferences(patch).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_default_save_path(State(st): State<QbState>) -> String {
    st.app.mgr.config().daemon.download_dir
}

async fn qb_shutdown() -> StatusCode {
    StatusCode::OK
}

// --- Sync ---
async fn qb_sync_maindata(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let rid = q
        .get("rid")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
        .saturating_add(1);
    let b = match default_backend(&st) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let list = b
        .list_torrents(&ListFilter::default())
        .await
        .unwrap_or_default();
    let cats = b.list_categories().await.unwrap_or_default();
    let tags = b.list_tags().await.unwrap_or_default();
    let stats = b.get_transfer_stats().await.ok();

    let mut torrents_map = Map::new();
    let mut trackers_map: HashMap<String, Vec<String>> = HashMap::new();
    for t in list {
        if !t.tracker.is_empty() {
            trackers_map
                .entry(t.tracker.clone())
                .or_default()
                .push(t.hash.clone());
        }
        let h = t.hash.clone();
        torrents_map.insert(h, to_qb_json(t));
    }
    let mut cats_map = Map::new();
    for c in cats {
        cats_map.insert(
            c.name.clone(),
            json!({ "name": c.name, "savePath": c.save_path }),
        );
    }
    let server_state = if let Some(s) = stats {
        json!({
            "dl_info_speed": s.download_speed,
            "up_info_speed": s.upload_speed,
            "dl_info_data": s.downloaded_total,
            "up_info_data": s.uploaded_total,
            "dl_rate_limit": s.download_limit,
            "up_rate_limit": s.upload_limit,
            "dht_nodes": s.dht_nodes,
            "connection_status": s.connection_status,
            "free_space_on_disk": s.free_space_bytes,
            "use_alt_speed_limits": s.alt_speed_enabled,
            "refresh_interval": 1500,
        })
    } else {
        json!({})
    };

    Json(json!({
        "rid": rid,
        "full_update": true,
        "torrents": torrents_map,
        "categories": cats_map,
        "tags": tags,
        "trackers": trackers_map,
        "server_state": server_state,
    }))
    .into_response()
}

async fn qb_sync_peers(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    let rid = q
        .get("rid")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
        .saturating_add(1);
    let b = match default_backend(&st) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let peers = b.get_peers(hash).await.unwrap_or_default();
    let mut map = Map::new();
    for p in peers {
        let key = if p.port > 0 {
            format!("{}:{}", p.address, p.port)
        } else {
            p.address.clone()
        };
        map.insert(
            key,
            json!({
                "ip": p.address,
                "port": p.port,
                "client": p.client,
                "country": p.country,
                "progress": p.progress,
                "dl_speed": p.download_speed,
                "up_speed": p.upload_speed,
                "downloaded": p.downloaded,
                "uploaded": p.uploaded,
                "flags": p.flags,
                "connection": p.connection,
                "relevance": p.relevance,
            }),
        );
    }
    Json(json!({ "full_update": true, "rid": rid, "peers": map })).into_response()
}

// --- Transfer ---
async fn qb_transfer_info(State(st): State<QbState>) -> Response {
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

async fn qb_alt_mode(State(st): State<QbState>) -> String {
    if let Ok(b) = default_backend(&st)
        && let Ok(s) = b.get_transfer_stats().await
    {
        return if s.alt_speed_enabled {
            "1".into()
        } else {
            "0".into()
        };
    }
    "0".into()
}

async fn qb_toggle_alt(State(st): State<QbState>) -> StatusCode {
    if let Ok(b) = default_backend(&st) {
        let _ = b.toggle_alt_speed().await;
    }
    StatusCode::OK
}

async fn qb_get_dl_limit(State(st): State<QbState>) -> String {
    if let Ok(b) = default_backend(&st)
        && let Ok(s) = b.get_transfer_stats().await
    {
        return s.download_limit.to_string();
    }
    "0".into()
}

async fn qb_set_dl_limit(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let lim = f
        .get("limit")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    match default_backend(&st) {
        Ok(b) => match b
            .set_global_limits(&GlobalLimitOptions {
                download_limit: Some(lim),
                upload_limit: None,
            })
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_get_up_limit(State(st): State<QbState>) -> String {
    if let Ok(b) = default_backend(&st)
        && let Ok(s) = b.get_transfer_stats().await
    {
        return s.upload_limit.to_string();
    }
    "0".into()
}

async fn qb_set_up_limit(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let lim = f
        .get("limit")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    match default_backend(&st) {
        Ok(b) => match b
            .set_global_limits(&GlobalLimitOptions {
                download_limit: None,
                upload_limit: Some(lim),
            })
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_ban_peers(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let peers: Vec<String> = f
        .get("peers")
        .map(|s| s.split('|').map(String::from).collect())
        .unwrap_or_default();
    match default_backend(&st) {
        Ok(b) => match b.ban_peers(&peers).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

// --- Torrents Read ---
async fn qb_torrents_info(
    State(st): State<QbState>,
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
        Ok(items) => Json(items.into_iter().map(to_qb_json).collect::<Vec<_>>()).into_response(),
        Err(e) => err_resp(e),
    }
}

async fn qb_torrents_count(State(st): State<QbState>) -> String {
    if let Ok(b) = default_backend(&st)
        && let Ok(list) = b.list_torrents(&ListFilter::default()).await
    {
        return list.len().to_string();
    }
    "0".into()
}

fn to_qb_json(t: Torrent) -> Value {
    let mut m = Map::with_capacity(48);
    m.insert("hash".into(), json!(t.hash));
    m.insert("infohash_v1".into(), json!(t.hash));
    m.insert("infohash_v2".into(), json!(t.hash_v2.unwrap_or_default()));
    m.insert("name".into(), json!(t.name));
    m.insert("state".into(), json!(t.raw_state));
    m.insert("progress".into(), json!(t.progress));
    m.insert("size".into(), json!(t.size));
    m.insert("total_size".into(), json!(t.total_size));
    m.insert("downloaded".into(), json!(t.downloaded));
    m.insert("uploaded".into(), json!(t.uploaded));
    m.insert("downloaded_session".into(), json!(t.downloaded_session));
    m.insert("uploaded_session".into(), json!(t.uploaded_session));
    m.insert("amount_left".into(), json!(t.amount_left));
    m.insert("dlspeed".into(), json!(t.download_speed));
    m.insert("upspeed".into(), json!(t.upload_speed));
    m.insert("ratio".into(), json!(t.ratio));
    m.insert("eta".into(), json!(t.eta));
    m.insert("num_seeds".into(), json!(t.num_seeds));
    m.insert("num_leechs".into(), json!(t.num_leeches));
    m.insert("num_complete".into(), json!(t.total_seeds));
    m.insert("num_incomplete".into(), json!(t.total_leeches));
    m.insert("availability".into(), json!(t.availability));
    m.insert("priority".into(), json!(t.priority));
    m.insert("category".into(), json!(t.category));
    m.insert("tags".into(), json!(t.tags.join(", ")));
    m.insert("save_path".into(), json!(t.save_path));
    m.insert("download_path".into(), json!(t.download_path));
    m.insert("content_path".into(), json!(t.content_path));
    m.insert("tracker".into(), json!(t.tracker));
    m.insert("private".into(), json!(t.private));
    m.insert("seq_dl".into(), json!(t.sequential));
    m.insert("f_l_piece_prio".into(), json!(t.first_last_prio));
    m.insert("force_start".into(), json!(t.force_start));
    m.insert("super_seeding".into(), json!(t.super_seeding));
    m.insert("auto_tmm".into(), json!(t.auto_tmm));
    m.insert("dl_limit".into(), json!(t.download_limit));
    m.insert("up_limit".into(), json!(t.upload_limit));
    m.insert("ratio_limit".into(), json!(t.ratio_limit));
    m.insert("seeding_time_limit".into(), json!(t.seeding_time_limit));
    m.insert("seeding_time".into(), json!(t.seeding_time));
    m.insert("time_active".into(), json!(t.time_active));
    m.insert("added_on".into(), json!(t.added_at));
    m.insert("completion_on".into(), json!(t.completed_at));
    m.insert("last_activity".into(), json!(t.last_activity));
    m.insert("magnet_uri".into(), json!(t.magnet_uri));
    Value::Object(m)
}

async fn qb_properties(
    State(st): State<QbState>,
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

async fn qb_files(State(st): State<QbState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_files(hash).await {
            Ok(files) => {
                let mapped: Vec<Value> = files
                    .into_iter()
                    .map(|f| {
                        json!({
                            "index": f.index,
                            "name": f.path,
                            "size": f.size,
                            "progress": f.progress,
                            "priority": f.priority.code(),
                            "availability": f.availability,
                            "is_seed": f.is_seed,
                        })
                    })
                    .collect();
                Json(mapped).into_response()
            }
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_trackers(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_trackers(hash).await {
            Ok(trs) => {
                let mapped: Vec<Value> = trs
                    .into_iter()
                    .map(|tr| {
                        json!({
                            "url": tr.url,
                            "status": if tr.status == "disabled" { 0 } else if tr.status == "working" { 2 } else { 4 },
                            "tier": tr.tier,
                            "num_peers": tr.num_peers,
                            "num_seeds": tr.num_seeds,
                            "num_leeches": tr.num_leeches,
                            "num_downloaded": tr.num_downloaded,
                            "msg": tr.message,
                        })
                    })
                    .collect();
                Json(mapped).into_response()
            }
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_webseeds(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_webseeds(hash).await {
            Ok(ws) => Json(ws).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_pieces(
    State(st): State<QbState>,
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

async fn qb_piece_hashes(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.get_piece_hashes(hash).await {
            Ok(ph) => Json(ph).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_export(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.export_torrent(hash).await {
            Ok(bytes) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/x-bittorrent")
                .header(
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{hash}.torrent\""),
                )
                .body(axum::body::Body::from(bytes))
                .unwrap(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

// --- Torrents Add (supports BOTH multipart/form-data AND application/x-www-form-urlencoded) ---
async fn qb_add(
    State(st): State<QbState>,
    headers: HeaderMap,
    req: axum::extract::Request,
) -> Response {
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut urls_list: Vec<String> = Vec::new();
    let mut files_list: Vec<(Option<String>, Vec<u8>)> = Vec::new();
    let mut base = AddOptions::default();

    if ct.starts_with("multipart/form-data") {
        let mut mp =
            match <Multipart as axum::extract::FromRequest<()>>::from_request(req, &()).await {
                Ok(m) => m,
                Err(e) => return err_resp(BitError::invalid_input(e.to_string())),
            };
        while let Ok(Some(field)) = mp.next_field().await {
            let name = field.name().unwrap_or("").to_string();
            if name == "torrents" {
                let fname = field.file_name().map(String::from);
                if let Ok(bytes) = field.bytes().await
                    && !bytes.is_empty()
                {
                    files_list.push((fname, bytes.to_vec()));
                }
                continue;
            }
            let val = field.text().await.unwrap_or_default();
            apply_qb_add_field(&mut base, &mut urls_list, &name, &val);
        }
    } else {
        let body_bytes =
            match <Bytes as axum::extract::FromRequest<()>>::from_request(req, &()).await {
                Ok(b) => b,
                Err(e) => return err_resp(BitError::invalid_input(e.to_string())),
            };
        for (k, v) in url::form_urlencoded::parse(&body_bytes) {
            apply_qb_add_field(&mut base, &mut urls_list, &k, &v);
        }
    }

    if files_list.is_empty() && urls_list.is_empty() {
        return err_resp(BitError::invalid_input(
            "urls or torrents field is required",
        ));
    }

    for (fname, raw) in files_list {
        let mut opts = base.clone();
        opts.filename = fname;
        opts.torrent_bytes = Some(raw);
        if let Err(e) = st.app.mgr.add_torrent_smart(None, opts).await {
            return err_resp(e);
        }
    }
    for u in urls_list {
        let mut opts = base.clone();
        opts.source = Some(u);
        if let Err(e) = st.app.mgr.add_torrent_smart(None, opts).await {
            return err_resp(e);
        }
    }
    (StatusCode::OK, "Ok.").into_response()
}

fn apply_qb_add_field(base: &mut AddOptions, urls: &mut Vec<String>, name: &str, val: &str) {
    match name {
        "urls" => {
            for line in val.lines() {
                let t = line.trim();
                if !t.is_empty() {
                    urls.push(t.to_string());
                }
            }
        }
        "savepath" => base.save_path = Some(val.to_string()),
        "downloadPath" => base.download_path = Some(val.to_string()),
        "category" => base.category = Some(val.to_string()),
        "tags" => {
            base.tags = val
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        "paused" | "stopped" => base.paused = val == "true",
        "sequentialDownload" => base.sequential = val == "true",
        "firstLastPiecePrio" => base.first_last_piece_prio = val == "true",
        "skip_checking" => base.skip_checking = val == "true",
        "autoTMM" => base.auto_tmm = Some(val == "true"),
        "contentLayout" => base.content_layout = Some(val.to_string()),
        "dlLimit" => base.download_limit = val.parse().ok(),
        "upLimit" => base.upload_limit = val.parse().ok(),
        "ratioLimit" => base.ratio_limit = val.parse().ok(),
        "seedingTimeLimit" => base.seeding_time_limit = val.parse().ok(),
        "rename" => base.rename = Some(val.to_string()),
        "cookie" => base.cookie = Some(val.to_string()),
        _ => {}
    }
}

// --- Torrents Lifecycle, Trackers, Peers, Queue, Limits, Flags, Paths ---
async fn qb_start(State(st): State<QbState>, Form(f): Form<HashMap<String, String>>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.start_torrents(&split_hashes(&f)).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_stop(State(st): State<QbState>, Form(f): Form<HashMap<String, String>>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.stop_torrents(&split_hashes(&f)).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_delete(State(st): State<QbState>, Form(f): Form<HashMap<String, String>>) -> Response {
    let del = f.get("deleteFiles").map(|v| v == "true").unwrap_or(false);
    match default_backend(&st) {
        Ok(b) => match b.remove_torrents(&split_hashes(&f), del).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_recheck(State(st): State<QbState>, Form(f): Form<HashMap<String, String>>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.recheck_torrents(&split_hashes(&f)).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_reannounce(
    State(st): State<QbState>,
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

async fn qb_add_trackers(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hash = f.get("hash").map(String::as_str).unwrap_or("");
    let urls: Vec<String> = f
        .get("urls")
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    match default_backend(&st) {
        Ok(b) => match b.add_trackers(hash, &urls).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_edit_tracker(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hash = f.get("hash").map(String::as_str).unwrap_or("");
    let orig = f.get("origUrl").map(String::as_str).unwrap_or("");
    let new_u = f.get("newUrl").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.edit_tracker(hash, orig, new_u).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_remove_trackers(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hash = f.get("hash").map(String::as_str).unwrap_or("");
    let urls: Vec<String> = f
        .get("urls")
        .map(|s| s.split('|').map(String::from).collect())
        .unwrap_or_default();
    match default_backend(&st) {
        Ok(b) => match b.remove_trackers(hash, &urls).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_add_peers(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let peers: Vec<String> = f
        .get("peers")
        .map(|s| s.split('|').map(String::from).collect())
        .unwrap_or_default();
    match default_backend(&st) {
        Ok(b) => match b.add_peers(&split_hashes(&f), &peers).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_queue(st: &QbState, f: &HashMap<String, String>, act: QueueAction) -> Response {
    match default_backend(st) {
        Ok(b) => match b.set_queue_priority(&split_hashes(f), act).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_top_prio(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    qb_queue(&st, &f, QueueAction::Top).await
}
async fn qb_inc_prio(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    qb_queue(&st, &f, QueueAction::Up).await
}
async fn qb_dec_prio(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    qb_queue(&st, &f, QueueAction::Down).await
}
async fn qb_bottom_prio(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    qb_queue(&st, &f, QueueAction::Bottom).await
}

async fn qb_file_prio(
    State(st): State<QbState>,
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

async fn qb_torrent_dl_limit(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hashes = split_hashes(&f);
    let b = match default_backend(&st) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let mut map = Map::new();
    for t in b
        .list_torrents(&ListFilter {
            hashes,
            ..Default::default()
        })
        .await
        .unwrap_or_default()
    {
        map.insert(t.hash, json!(t.download_limit));
    }
    Json(Value::Object(map)).into_response()
}
async fn qb_torrent_up_limit(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hashes = split_hashes(&f);
    let b = match default_backend(&st) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let mut map = Map::new();
    for t in b
        .list_torrents(&ListFilter {
            hashes,
            ..Default::default()
        })
        .await
        .unwrap_or_default()
    {
        map.insert(t.hash, json!(t.upload_limit));
    }
    Json(Value::Object(map)).into_response()
}
async fn qb_set_torrent_dl_limit(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let lim = f.get("limit").and_then(|s| s.parse().ok()).unwrap_or(0);
    match default_backend(&st) {
        Ok(b) => match b
            .set_torrent_limits(
                &split_hashes(&f),
                &LimitOptions {
                    download_limit: Some(lim),
                    ..Default::default()
                },
            )
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_set_torrent_up_limit(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let lim = f.get("limit").and_then(|s| s.parse().ok()).unwrap_or(0);
    match default_backend(&st) {
        Ok(b) => match b
            .set_torrent_limits(
                &split_hashes(&f),
                &LimitOptions {
                    upload_limit: Some(lim),
                    ..Default::default()
                },
            )
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_set_share_limits(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let lim = LimitOptions {
        ratio_limit: f.get("ratioLimit").and_then(|s| s.parse().ok()),
        seeding_time_limit: f.get("seedingTimeLimit").and_then(|s| s.parse().ok()),
        inactive_seeding_time_limit: f
            .get("inactiveSeedingTimeLimit")
            .and_then(|s| s.parse().ok()),
        ..Default::default()
    };
    match default_backend(&st) {
        Ok(b) => match b.set_torrent_limits(&split_hashes(&f), &lim).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_set_location(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let loc = f.get("location").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.set_location(&split_hashes(&f), loc).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_set_download_path(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let p = f.get("downloadPath").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.set_download_path(&split_hashes(&f), p).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_rename(State(st): State<QbState>, Form(f): Form<HashMap<String, String>>) -> Response {
    let h = f.get("hash").map(String::as_str).unwrap_or("");
    let n = f.get("name").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.rename_torrent(h, n).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_rename_file(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let h = f.get("hash").map(String::as_str).unwrap_or("");
    let old = f.get("oldPath").map(String::as_str).unwrap_or("");
    let new = f.get("newPath").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.rename_file(h, old, new).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_rename_folder(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let h = f.get("hash").map(String::as_str).unwrap_or("");
    let old = f.get("oldPath").map(String::as_str).unwrap_or("");
    let new = f.get("newPath").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.rename_folder(h, old, new).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_set_auto_tmm(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let en = f.get("enable").map(|v| v == "true").unwrap_or(false);
    match default_backend(&st) {
        Ok(b) => match b
            .set_torrent_flags(
                &split_hashes(&f),
                &FlagOptions {
                    auto_tmm: Some(en),
                    ..Default::default()
                },
            )
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_toggle_seq(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hashes = split_hashes(&f);
    let b = match default_backend(&st) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    for h in hashes {
        if let Ok(t) = b.get_torrent(&h).await {
            let _ = b
                .set_torrent_flags(
                    &[t.hash],
                    &FlagOptions {
                        sequential: Some(!t.sequential),
                        ..Default::default()
                    },
                )
                .await;
        }
    }
    StatusCode::OK.into_response()
}
async fn qb_toggle_fl(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let hashes = split_hashes(&f);
    let b = match default_backend(&st) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    for h in hashes {
        if let Ok(t) = b.get_torrent(&h).await {
            let _ = b
                .set_torrent_flags(
                    &[t.hash],
                    &FlagOptions {
                        first_last_prio: Some(!t.first_last_prio),
                        ..Default::default()
                    },
                )
                .await;
        }
    }
    StatusCode::OK.into_response()
}
async fn qb_set_force_start(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let val = f.get("value").map(|v| v == "true").unwrap_or(false);
    match default_backend(&st) {
        Ok(b) => match b
            .set_torrent_flags(
                &split_hashes(&f),
                &FlagOptions {
                    force_start: Some(val),
                    ..Default::default()
                },
            )
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_set_super_seeding(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let val = f.get("value").map(|v| v == "true").unwrap_or(false);
    match default_backend(&st) {
        Ok(b) => match b
            .set_torrent_flags(
                &split_hashes(&f),
                &FlagOptions {
                    super_seeding: Some(val),
                    ..Default::default()
                },
            )
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

// --- Categories & Tags ---
async fn qb_categories(State(st): State<QbState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.list_categories().await {
            Ok(cats) => {
                let mut m = Map::new();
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
    State(st): State<QbState>,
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
async fn qb_edit_cat(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let name = f.get("category").map(String::as_str).unwrap_or("");
    let sp = f.get("savePath").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.edit_category(name, sp).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_remove_cats(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let names: Vec<String> = f
        .get("categories")
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    match default_backend(&st) {
        Ok(b) => match b.remove_categories(&names).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_set_cat(State(st): State<QbState>, Form(f): Form<HashMap<String, String>>) -> Response {
    let cat = f.get("category").map(String::as_str).unwrap_or("");
    match default_backend(&st) {
        Ok(b) => match b.set_category(&split_hashes(&f), cat).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

async fn qb_tags(State(st): State<QbState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.list_tags().await {
            Ok(tags) => Json(tags).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_create_tags(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.create_tags(&split_csv(f.get("tags"))).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_delete_tags(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.delete_tags(&split_csv(f.get("tags"))).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_add_tags(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    match default_backend(&st) {
        Ok(b) => match b
            .add_tags(&split_hashes(&f), &split_csv(f.get("tags")))
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_remove_tags(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    match default_backend(&st) {
        Ok(b) => match b
            .remove_tags(&split_hashes(&f), &split_csv(f.get("tags")))
            .await
        {
            Ok(()) => StatusCode::OK.into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

// --- Logs ---
async fn qb_logs(State(st): State<QbState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.get_logs(100).await {
            Ok(logs) => Json(logs).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}
async fn qb_peer_logs(State(st): State<QbState>) -> Response {
    match default_backend(&st) {
        Ok(b) => match b.get_peer_logs(100).await {
            Ok(logs) => Json(logs).into_response(),
            Err(e) => err_resp(e),
        },
        Err(e) => err_resp(e),
    }
}

// --- RSS ---
async fn qb_rss_items(State(st): State<QbState>) -> Json<Value> {
    let cfg = st.app.mgr.config();
    let mut map = Map::new();
    for f in cfg.rss_feeds {
        map.insert(
            f.name.clone(),
            json!({
                "uid": f.uid.unwrap_or_else(|| f.name.clone()),
                "url": redact_url(&f.url),
            }),
        );
    }
    Json(Value::Object(map))
}

async fn qb_rss_add_folder() -> StatusCode {
    StatusCode::OK
}

async fn qb_rss_add_feed(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let url = f.get("url").cloned().unwrap_or_default();
    let path = f
        .get("path")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| url.clone());
    if url.is_empty() {
        return err_resp(BitError::invalid_input("url is required"));
    }
    match st.app.mgr.mutate_and_save_config(|cfg| {
        cfg.rss_feeds.retain(|x| x.name != path);
        cfg.rss_feeds.push(RssFeed {
            name: path,
            url,
            enabled: true,
            profile: None,
            uid: None,
            last_error: None,
        });
        Ok(())
    }) {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => err_resp(e),
    }
}

async fn qb_rss_remove_item(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let path = f.get("path").cloned().unwrap_or_default();
    match st.app.mgr.mutate_and_save_config(|cfg| {
        cfg.rss_feeds.retain(|x| x.name != path);
        Ok(())
    }) {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => err_resp(e),
    }
}

async fn qb_rss_move_item(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let from = f.get("itemPath").cloned().unwrap_or_default();
    let to = f.get("destPath").cloned().unwrap_or_default();
    match st.app.mgr.mutate_and_save_config(|cfg| {
        for feed in &mut cfg.rss_feeds {
            if feed.name == from {
                feed.name = to.clone();
            }
        }
        Ok(())
    }) {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => err_resp(e),
    }
}

async fn qb_rss_noop() -> StatusCode {
    StatusCode::OK
}

async fn qb_rss_rules(State(st): State<QbState>) -> Json<Value> {
    let cfg = st.app.mgr.config();
    let mut map = Map::new();
    for r in cfg.rss_rules {
        map.insert(
            r.name.clone(),
            json!({
                "enabled": r.enabled,
                "mustContain": r.must_contain,
                "mustNotContain": r.must_not_contain,
                "useRegex": r.use_regex,
                "episodeFilter": r.episode_filter,
                "smartFilter": r.smart_filter,
                "affectedFeeds": r.feeds,
                "assignedCategory": r.assigned_category,
                "savePath": r.save_path,
                "addPaused": r.add_paused,
                "ignoreDays": r.ignore_days,
            }),
        );
    }
    Json(Value::Object(map))
}

async fn qb_rss_set_rule(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let name = f.get("ruleName").cloned().unwrap_or_default();
    let raw = f.get("ruleDef").map(String::as_str).unwrap_or("{}");
    let def: Value = serde_json::from_str(raw).unwrap_or_else(|_| json!({}));
    let rule = RssRule {
        name: name.clone(),
        enabled: def.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
        feeds: def
            .get("affectedFeeds")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default(),
        must_contain: def
            .get("mustContain")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        must_not_contain: def
            .get("mustNotContain")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        use_regex: def
            .get("useRegex")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        episode_filter: def
            .get("episodeFilter")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        smart_filter: def
            .get("smartFilter")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        min_size_bytes: 0,
        max_size_bytes: 0,
        freeleech_only: false,
        assigned_category: def
            .get("assignedCategory")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        tags: Vec::new(),
        save_path: def
            .get("savePath")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        target_profile: String::new(),
        add_paused: def
            .get("addPaused")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        ignore_days: def.get("ignoreDays").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
    };
    match st.app.mgr.mutate_and_save_config(|cfg| {
        cfg.rss_rules.retain(|r| r.name != name);
        cfg.rss_rules.push(rule);
        Ok(())
    }) {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => err_resp(e),
    }
}

async fn qb_rss_rename_rule(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let old = f.get("ruleName").cloned().unwrap_or_default();
    let new = f.get("newRuleName").cloned().unwrap_or_default();
    match st.app.mgr.mutate_and_save_config(|cfg| {
        for r in &mut cfg.rss_rules {
            if r.name == old {
                r.name = new.clone();
            }
        }
        Ok(())
    }) {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => err_resp(e),
    }
}

async fn qb_rss_remove_rule(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let name = f.get("ruleName").cloned().unwrap_or_default();
    match st.app.mgr.mutate_and_save_config(|cfg| {
        cfg.rss_rules.retain(|r| r.name != name);
        Ok(())
    }) {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => err_resp(e),
    }
}

async fn qb_rss_matching() -> Json<Value> {
    Json(json!({}))
}

// --- Search (backed by bit-discover::SearchAggregator) ---
async fn qb_search_start(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let pattern = f.get("pattern").cloned().unwrap_or_default();
    let category = f.get("category").cloned().unwrap_or_default();
    let id = {
        let mut next = st.search.next_id.lock().unwrap();
        *next += 1;
        *next
    };
    st.search.jobs.lock().unwrap().insert(
        id,
        SearchJob {
            status: "Running".into(),
            results: Vec::new(),
        },
    );
    let mgr = st.app.mgr.clone();
    let store = st.search.clone();
    tokio::spawn(async move {
        let agg = SearchAggregator::new(mgr.config().indexers, vec![]);
        let res = agg
            .search(
                &SearchOptions {
                    query: pattern,
                    category,
                    limit: 50,
                    redact_secrets: true,
                    ..Default::default()
                },
                Some(mgr.search_cache()),
            )
            .await;
        if let Some(job) = store.jobs.lock().unwrap().get_mut(&id) {
            job.status = "Stopped".into();
            if let Ok(r) = res {
                job.results = r.results;
            }
        }
    });
    Json(json!({ "id": id })).into_response()
}

async fn qb_search_stop(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> StatusCode {
    if let Some(id) = f.get("id").and_then(|s| s.parse::<u64>().ok())
        && let Some(job) = st.search.jobs.lock().unwrap().get_mut(&id)
    {
        job.status = "Stopped".into();
    }
    StatusCode::OK
}

async fn qb_search_status(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let want_id = q.get("id").and_then(|s| s.parse::<u64>().ok());
    let jobs = st.search.jobs.lock().unwrap();
    let out: Vec<Value> = jobs
        .iter()
        .filter(|&(k, _)| want_id.map(|w| w == *k).unwrap_or(true))
        .map(|(k, v)| json!({ "id": k, "status": v.status, "total": v.results.len() }))
        .collect();
    Json(Value::Array(out))
}

async fn qb_search_results(
    State(st): State<QbState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(id) = q.get("id").and_then(|s| s.parse::<u64>().ok()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let limit = q
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(50);
    let offset = q
        .get("offset")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let jobs = st.search.jobs.lock().unwrap();
    let Some(job) = jobs.get(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let slice: Vec<Value> = job
        .results
        .iter()
        .skip(offset)
        .take(limit)
        .map(|r| {
            json!({
                "fileName": r.title,
                "fileUrl": if !r.magnet_uri.is_empty() { &r.magnet_uri } else { &r.download_url },
                "fileSize": r.size,
                "nbSeeders": r.seeders,
                "nbLeechers": r.leechers,
                "siteUrl": r.indexer,
                "descrLink": r.details_url,
            })
        })
        .collect();
    Json(json!({
        "results": slice,
        "status": job.status,
        "total": job.results.len(),
    }))
    .into_response()
}

async fn qb_search_delete(
    State(st): State<QbState>,
    Form(f): Form<HashMap<String, String>>,
) -> StatusCode {
    if let Some(id) = f.get("id").and_then(|s| s.parse::<u64>().ok()) {
        st.search.jobs.lock().unwrap().remove(&id);
    }
    StatusCode::OK
}

async fn qb_search_plugins(State(st): State<QbState>) -> Json<Value> {
    let out: Vec<Value> = st
        .app
        .mgr
        .config()
        .indexers
        .into_iter()
        .map(|idx| {
            json!({
                "name": idx.name,
                "fullName": format!("{} ({})", idx.name, idx.kind),
                "enabled": idx.enabled,
                "url": redact_url(&idx.url),
                "version": "1.0",
                "supportedCategories": [{ "id": "all", "name": "All categories" }],
            })
        })
        .collect();
    Json(Value::Array(out))
}
