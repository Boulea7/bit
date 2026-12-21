mod qb_compat;
mod tr_compat;

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use bit_core::config::{
    BandwidthSchedule, BlocklistConfig, EventHook, IndexerConfig, ProfileConfig, RatioGroup,
    RoutingRule, WatchFolderConfig,
};
use bit_core::ptguard;
use bit_core::redact::redact_url;
use bit_core::torrentmeta;
use bit_core::{
    AddOptions, Backend, BitError, FilePriority, FlagOptions, GlobalLimitOptions, LimitOptions,
    ListFilter, PreferencesMap, QueueAction, RssFeed, RssRule,
};
use bit_discover::rss::RssManager;
use bit_discover::search::{SearchAggregator, SearchOptions};
use bit_engine::NativeEngine;
use bit_router::RouterManager;
use futures::stream::Stream;
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;
use tower_http::cors::{Any, CorsLayer};

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
struct WebAssets;

#[derive(Clone)]
pub struct AppState {
    pub mgr: Arc<RouterManager>,
    pub native: Option<Arc<NativeEngine>>,
    pub auth_token: String,
}

/// Builds the full-stack Axum server:
/// - `/api/v1/*`: complete control-plane API, SSE telemetry, HTTP 206 streaming, and native daemon bridge
/// - `/api/v2/*`: drop-in qBittorrent WebUI API v2 compatibility façade (*arr / VueTorrent / Autobrr)
/// - `/mcp`: Streamable HTTP Model Context Protocol server
/// - `/*`: embedded React + TypeScript + Tailwind Web UI
pub fn build_router(state: AppState) -> Router {
    let mcp_router = bit_mcp::http_router(state.mgr.clone());
    let qb_router = qb_compat::router(state.clone());
    let tr_router = tr_compat::router(state.clone());

    let api_v1 = Router::new()
        .route("/health", get(handle_health))
        .route("/status", get(handle_status))
        .route(
            "/torrents",
            get(handle_list_torrents).post(handle_add_torrent),
        )
        .route("/torrents/delete-preview", post(handle_delete_preview))
        .route("/torrents/delete", post(handle_delete_torrents))
        .route("/torrents/{profile}/{hash}", get(handle_torrent_detail))
        .route("/action/{profile}", post(handle_profile_action))
        .route("/categories/{profile}", get(handle_list_categories))
        .route("/tags/{profile}", get(handle_list_tags))
        .route("/alt-speed/{profile}", post(handle_toggle_alt_speed))
        .route(
            "/preferences/{profile}",
            get(handle_get_prefs).post(handle_set_prefs),
        )
        .route("/logs/{profile}", get(handle_get_logs))
        .route("/export/{profile}/{hash}", get(handle_export_torrent))
        .route(
            "/stream/{profile}/{hash}/{file_idx}",
            get(handle_stream_file),
        )
        .route("/search", post(handle_search))
        .route("/search/plugins/{profile}", get(handle_search_plugins))
        .route(
            "/search/plugins/{profile}/action",
            post(handle_search_plugin_action),
        )
        .route("/rss", get(handle_rss_list))
        .route("/rss/run", post(handle_rss_run))
        .route("/rss/feeds", post(handle_upsert_rss_feed))
        .route("/rss/feeds/{name}", delete(handle_delete_rss_feed))
        .route("/rss/rules", post(handle_upsert_rss_rule))
        .route("/rss/rules/{name}", delete(handle_delete_rss_rule))
        .route("/rss/remote/{profile}", get(handle_remote_rss_list))
        .route(
            "/rss/remote/{profile}/action",
            post(handle_remote_rss_action),
        )
        .route("/config", get(handle_get_config))
        .route("/profiles", post(handle_upsert_profile))
        .route("/profiles/default", post(handle_set_default_profile))
        .route("/profiles/{name}", delete(handle_delete_profile))
        .route("/routing-rules", post(handle_upsert_routing_rule))
        .route("/routing-rules/{name}", delete(handle_delete_routing_rule))
        .route("/indexers", post(handle_upsert_indexer))
        .route("/indexers/{name}", delete(handle_delete_indexer))
        .route("/watch-folders", post(handle_upsert_watch_folder))
        .route("/watch-folders/{name}", delete(handle_delete_watch_folder))
        .route("/watch-folders/scan", post(handle_scan_watch_folders))
        .route("/schedule", post(handle_set_schedule))
        .route("/schedule/sync", post(handle_sync_schedule))
        .route("/ratio-groups", post(handle_upsert_ratio_group))
        .route("/ratio-groups/{name}", delete(handle_delete_ratio_group))
        .route("/ratio-groups/run", post(handle_run_ratio_groups))
        .route("/hooks", post(handle_upsert_hook))
        .route("/hooks/{name}", delete(handle_delete_hook))
        .route(
            "/blocklist",
            get(handle_get_blocklist).post(handle_set_blocklist),
        )
        .route("/blocklist/reload", post(handle_reload_blocklist))
        .route("/blocklist/check", post(handle_check_blocklist))
        .route("/presets/{profile}", post(handle_apply_preset))
        .route("/meta/inspect", post(handle_meta_inspect))
        .route("/meta/audit", post(handle_meta_audit))
        .route("/meta/create", post(handle_meta_create))
        .route("/cross-seed/plan", get(handle_cross_seed_plan))
        .route("/whitelist", get(handle_whitelist))
        .route("/events", get(handle_sse_events))
        // Direct native daemon endpoints consumed by BitRemoteClient
        .route("/native/stats", get(handle_native_stats))
        .route("/native/build-info", get(handle_native_build_info))
        .route("/native/torrents/query", post(handle_native_list))
        .route("/native/torrents", post(handle_native_add))
        .route("/native/torrents/{hash}", get(handle_native_get))
        .route(
            "/native/torrents/{hash}/properties",
            get(handle_native_props),
        )
        .route("/native/torrents/{hash}/files", get(handle_native_files))
        .route(
            "/native/torrents/{hash}/trackers",
            get(handle_native_trackers),
        )
        .route("/native/torrents/{hash}/peers", get(handle_native_peers))
        .route("/native/torrents/{hash}/pieces", get(handle_native_pieces))
        .route(
            "/native/torrents/{hash}/piece-hashes",
            get(handle_native_piece_hashes),
        )
        .route(
            "/native/torrents/{hash}/webseeds",
            get(handle_native_webseeds),
        )
        .route("/native/torrents/{hash}/export", get(handle_native_export))
        .route("/native/action", post(handle_native_action))
        .route("/native/categories", get(handle_native_categories))
        .route("/native/tags", get(handle_native_tags))
        .route("/native/alt-speed", post(handle_native_alt_speed))
        .route(
            "/native/preferences",
            get(handle_native_get_prefs).post(handle_native_set_prefs),
        )
        .route("/native/logs", get(handle_native_logs))
        .route("/native/peer-logs", get(handle_native_peer_logs))
        .with_state(state.clone());

    Router::new()
        .nest("/api/v1", api_v1)
        .merge(qb_router)
        .merge(tr_router)
        .merge(mcp_router)
        .layer(middleware::from_fn_with_state(state, auth_middleware))
        .fallback(serve_embedded_web)
        .layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods(Any)
                .allow_headers(Any),
        )
}

async fn auth_middleware(State(st): State<AppState>, req: Request, next: Next) -> Response {
    if st.auth_token.is_empty() {
        return next.run(req).await;
    }
    let path = req.uri().path();
    let protected = path.starts_with("/api/") || path == "/mcp" || path == "/transmission/rpc";
    let exempt =
        path == "/api/v1/health" || path == "/api/v2/auth/login" || path == "/api/v2/auth/logout";
    if !protected || exempt {
        return next.run(req).await;
    }
    let headers = req.headers();
    let bearer_ok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|t| t.trim() == st.auth_token)
        .unwrap_or(false);
    let basic_ok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Basic "))
        .and_then(|b64| {
            base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .ok()
        })
        .and_then(|raw| String::from_utf8(raw).ok())
        .and_then(|pair| pair.split_once(':').map(|(_, p)| p == st.auth_token))
        .unwrap_or(false);
    let hdr_ok = headers
        .get("x-bit-token")
        .and_then(|v| v.to_str().ok())
        .map(|t| t.trim() == st.auth_token)
        .unwrap_or(false);
    let cookie_ok = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(|c| {
            c.split(';')
                .any(|pair| pair.trim() == format!("SID={}", st.auth_token))
        })
        .unwrap_or(false);
    if bearer_ok || basic_ok || hdr_ok || cookie_ok {
        next.run(req).await
    } else {
        err_resp(BitError::auth_failed(
            "authentication required (supply Bearer token, X-Bit-Token header, or /api/v2/auth/login cookie)",
        ))
    }
}

fn err_resp(err: BitError) -> Response {
    let status = match err.code {
        bit_core::ErrorCode::NotFound => StatusCode::NOT_FOUND,
        bit_core::ErrorCode::PtWhitelistBlocked => StatusCode::FORBIDDEN,
        bit_core::ErrorCode::AuthFailed => StatusCode::UNAUTHORIZED,
        bit_core::ErrorCode::ConfirmationRequired => StatusCode::PRECONDITION_REQUIRED,
        bit_core::ErrorCode::InvalidInput => StatusCode::BAD_REQUEST,
        bit_core::ErrorCode::UnsupportedOperation => StatusCode::NOT_IMPLEMENTED,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(err.to_json())).into_response()
}

fn ok_or_err<T: serde::Serialize>(res: bit_core::Result<T>) -> Response {
    match res {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => err_resp(e),
    }
}

async fn handle_health() -> Json<Value> {
    Json(json!({ "status": "ok", "version": "0.2.0", "engine": "rust/librqbit" }))
}

async fn handle_status(State(st): State<AppState>) -> Json<Value> {
    let profiles = st.mgr.doctor().await;
    let (mut dl, mut up, mut active, mut total) = (0u64, 0u64, 0usize, 0usize);
    for p in &profiles {
        if let Some(s) = &p.stats {
            dl += s.download_speed;
            up += s.upload_speed;
            active += s.active_torrents;
            total += s.total_torrents;
        }
    }
    Json(json!({
        "total_download_speed": dl,
        "total_upload_speed": up,
        "active_torrents": active,
        "total_torrents": total,
        "profiles": profiles,
        "routing_rules": st.mgr.config().routing_rules,
    }))
}

#[derive(Deserialize, Default)]
struct ListQuery {
    profile: Option<String>,
    state: Option<String>,
    category: Option<String>,
    tag: Option<String>,
    tracker: Option<String>,
    query: Option<String>,
    sort: Option<String>,
    reverse: Option<bool>,
    limit: Option<usize>,
    offset: Option<usize>,
}

async fn handle_list_torrents(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let filter = ListFilter {
        state: q.state,
        category: q.category,
        tag: q.tag,
        tracker: q.tracker,
        query: q.query,
        sort: q.sort,
        reverse: q.reverse.unwrap_or(false),
        limit: q.limit,
        offset: q.offset,
        ..Default::default()
    };
    match st
        .mgr
        .list_torrents(q.profile.as_deref().or(Some("all")), &filter)
        .await
    {
        Ok((torrents, errors)) => {
            Json(json!({ "torrents": torrents, "errors": errors })).into_response()
        }
        Err(e) => err_resp(e),
    }
}

async fn handle_torrent_detail(
    State(st): State<AppState>,
    AxumPath((profile, hash)): AxumPath<(String, String)>,
) -> Response {
    let b = match st.mgr.backend(Some(&profile)) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let torrent = match b.get_torrent(&hash).await {
        Ok(t) => t,
        Err(e) => return err_resp(e),
    };
    let properties = b.get_properties(&torrent.hash).await.ok();
    let files = b.get_files(&torrent.hash).await.unwrap_or_default();
    let trackers = b.get_trackers(&torrent.hash).await.unwrap_or_default();
    let peers = b.get_peers(&torrent.hash).await.unwrap_or_default();
    let piece_states = b.get_piece_states(&torrent.hash).await.unwrap_or_default();
    let piece_hashes = b.get_piece_hashes(&torrent.hash).await.unwrap_or_default();
    let webseeds = b.get_webseeds(&torrent.hash).await.unwrap_or_default();
    let stream_url = b.stream_url(&torrent.hash, 0).await.ok();
    Json(json!({
        "torrent": torrent,
        "properties": properties,
        "files": files,
        "trackers": trackers,
        "peers": peers,
        "piece_states": piece_states,
        "piece_hashes": piece_hashes,
        "webseeds": webseeds,
        "stream_url": stream_url,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct BatchTorrentItem {
    #[serde(default)]
    filename: Option<String>,
    data: String,
}

#[derive(Deserialize)]
struct AddReq {
    profile: Option<String>,
    source: Option<String>,
    #[serde(default)]
    sources: Vec<String>,
    search_result_id: Option<String>,
    torrent_base64: Option<String>,
    #[serde(default)]
    torrents_base64: Vec<BatchTorrentItem>,
    filename: Option<String>,
    save_path: Option<String>,
    download_path: Option<String>,
    category: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    sequential: bool,
    #[serde(default)]
    first_last_piece_prio: bool,
    #[serde(default)]
    skip_checking: bool,
    auto_tmm: Option<bool>,
    content_layout: Option<String>,
    download_limit: Option<i64>,
    upload_limit: Option<i64>,
    ratio_limit: Option<f64>,
    seeding_time_limit: Option<i64>,
    rename: Option<String>,
    #[serde(default)]
    allow_private_native: bool,
}

async fn handle_add_torrent(State(st): State<AppState>, Json(req): Json<AddReq>) -> Response {
    let batch_mode = !req.sources.is_empty() || !req.torrents_base64.is_empty();
    if batch_mode {
        let mut results = Vec::new();
        let mut errors = Vec::new();
        let base_opts = AddOptions {
            save_path: req.save_path.clone(),
            download_path: req.download_path.clone(),
            category: req.category.clone(),
            tags: req.tags.clone(),
            paused: req.paused,
            sequential: req.sequential,
            first_last_piece_prio: req.first_last_piece_prio,
            skip_checking: req.skip_checking,
            auto_tmm: req.auto_tmm,
            content_layout: req.content_layout.clone(),
            download_limit: req.download_limit,
            upload_limit: req.upload_limit,
            ratio_limit: req.ratio_limit,
            seeding_time_limit: req.seeding_time_limit,
            allow_private_native: req.allow_private_native,
            ..Default::default()
        };
        for src in req.sources.into_iter().filter(|s| !s.trim().is_empty()) {
            let mut o = base_opts.clone();
            o.source = Some(src.trim().to_string());
            match st.mgr.add_torrent_smart(req.profile.as_deref(), o).await {
                Ok(r) => results.push(r),
                Err(e) => errors.push(json!({ "source": src, "error": e.message })),
            }
        }
        for item in req.torrents_base64 {
            match base64::engine::general_purpose::STANDARD.decode(&item.data) {
                Ok(raw) => {
                    let mut o = base_opts.clone();
                    o.torrent_bytes = Some(raw);
                    o.filename = item.filename.clone();
                    match st.mgr.add_torrent_smart(req.profile.as_deref(), o).await {
                        Ok(r) => results.push(r),
                        Err(e) => errors.push(json!({
                            "source": item.filename.unwrap_or_else(|| "torrent".into()),
                            "error": e.message
                        })),
                    }
                }
                Err(e) => errors.push(json!({
                    "source": item.filename.unwrap_or_else(|| "torrent".into()),
                    "error": format!("invalid base64: {e}")
                })),
            }
        }
        if results.is_empty() && !errors.is_empty() {
            return err_resp(BitError::backend(
                errors[0]["error"].as_str().unwrap_or("batch add failed"),
            ));
        }
        return Json(
            json!({ "batch": true, "added": results.len(), "results": results, "errors": errors }),
        )
        .into_response();
    }

    let mut source = req.source;
    if let Some(rid) = req.search_result_id {
        match st.mgr.search_cache().lookup(&rid) {
            Some(hit) => source = Some(hit.source_url),
            None => return err_resp(BitError::not_found("search_result_id", &rid)),
        }
    }
    let torrent_bytes = match req.torrent_base64 {
        Some(b64) if !b64.is_empty() => match base64::engine::general_purpose::STANDARD.decode(b64)
        {
            Ok(b) => Some(b),
            Err(e) => return err_resp(BitError::invalid_input(format!("invalid base64: {e}"))),
        },
        _ => None,
    };
    let opts = AddOptions {
        source,
        torrent_bytes,
        filename: req.filename,
        save_path: req.save_path,
        download_path: req.download_path,
        category: req.category,
        tags: req.tags,
        paused: req.paused,
        sequential: req.sequential,
        first_last_piece_prio: req.first_last_piece_prio,
        skip_checking: req.skip_checking,
        auto_tmm: req.auto_tmm,
        content_layout: req.content_layout,
        download_limit: req.download_limit,
        upload_limit: req.upload_limit,
        ratio_limit: req.ratio_limit,
        seeding_time_limit: req.seeding_time_limit,
        rename: req.rename,
        allow_private_native: req.allow_private_native,
        ..Default::default()
    };
    ok_or_err(st.mgr.add_torrent_smart(req.profile.as_deref(), opts).await)
}

#[derive(Deserialize)]
struct DeleteReq {
    profile: Option<String>,
    hashes: Vec<String>,
    #[serde(default)]
    delete_files: bool,
    #[serde(default)]
    confirm: bool,
}

async fn handle_delete_preview(State(st): State<AppState>, Json(req): Json<DeleteReq>) -> Response {
    ok_or_err(
        st.mgr
            .preview_delete(req.profile.as_deref(), &req.hashes, req.delete_files)
            .await,
    )
}

async fn handle_delete_torrents(
    State(st): State<AppState>,
    Json(req): Json<DeleteReq>,
) -> Response {
    let preview = match st
        .mgr
        .preview_delete(req.profile.as_deref(), &req.hashes, req.delete_files)
        .await
    {
        Ok(p) => p,
        Err(e) => return err_resp(e),
    };
    let needs_confirm = (req.delete_files && st.mgr.config().safety.require_delete_confirm)
        || !preview.protected.is_empty();
    if needs_confirm && !req.confirm {
        return err_resp(BitError::confirmation_required("remove_torrents"));
    }
    let b = match st.mgr.backend(req.profile.as_deref()) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    ok_or_err(
        b.remove_torrents(&req.hashes, req.delete_files)
            .await
            .map(|_| json!({"ok": true})),
    )
}

async fn execute_backend_action(b: &dyn Backend, body: &Value) -> bit_core::Result<Value> {
    let op = body.get("op").and_then(|v| v.as_str()).unwrap_or_default();
    let hashes: Vec<String> = body
        .get("hashes")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let hash = body
        .get("hash")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    match op {
        "start" => b.start_torrents(&hashes).await?,
        "stop" => b.stop_torrents(&hashes).await?,
        "remove" => {
            b.remove_torrents(
                &hashes,
                body.get("delete_files")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            )
            .await?
        }
        "recheck" => b.recheck_torrents(&hashes).await?,
        "reannounce" => b.reannounce_torrents(&hashes).await?,
        "queue" => {
            let qa: QueueAction =
                serde_json::from_value(body.get("queue").cloned().unwrap_or_else(|| json!("top")))?;
            b.set_queue_priority(&hashes, qa).await?;
        }
        "limits" => {
            let lim: LimitOptions =
                serde_json::from_value(body.get("limits").cloned().unwrap_or_else(|| json!({})))?;
            b.set_torrent_limits(&hashes, &lim).await?;
        }
        "flags" => {
            let fl: FlagOptions =
                serde_json::from_value(body.get("flags").cloned().unwrap_or_else(|| json!({})))?;
            b.set_torrent_flags(&hashes, &fl).await?;
        }
        "location" => {
            let loc = body
                .get("location")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            b.set_location(&hashes, loc).await?;
        }
        "download_path" => {
            let p = body
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            b.set_download_path(&hashes, p).await?;
        }
        "rename" => {
            let name = body
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            b.rename_torrent(hash, name).await?;
        }
        "rename_file" => {
            b.rename_file(
                hash,
                body.get("old_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
                body.get("new_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await?;
        }
        "rename_folder" => {
            b.rename_folder(
                hash,
                body.get("old_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
                body.get("new_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await?;
        }
        "file_prio" => {
            let idx: Vec<usize> = body
                .get("file_indices")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let prio =
                FilePriority::from_code(body.get("priority").and_then(|v| v.as_i64()).unwrap_or(1));
            b.set_file_priority(hash, &idx, prio).await?;
        }
        "add_trackers" => {
            let urls: Vec<String> = body
                .get("urls")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.add_trackers(hash, &urls).await?;
        }
        "edit_tracker" => {
            b.edit_tracker(
                hash,
                body.get("orig_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
                body.get("new_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await?;
        }
        "remove_trackers" => {
            let urls: Vec<String> = body
                .get("urls")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.remove_trackers(hash, &urls).await?;
        }
        "add_peers" => {
            let peers: Vec<String> = body
                .get("peers")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.add_peers(&hashes, &peers).await?;
        }
        "ban_peers" => {
            let peers: Vec<String> = body
                .get("peers")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.ban_peers(&peers).await?;
        }
        "create_category" => {
            b.create_category(
                body.get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
                body.get("save_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await?;
        }
        "edit_category" => {
            b.edit_category(
                body.get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
                body.get("save_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await?;
        }
        "remove_categories" => {
            let names: Vec<String> = body
                .get("names")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.remove_categories(&names).await?;
        }
        "set_category" => {
            b.set_category(
                &hashes,
                body.get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await?;
        }
        "create_tags" => {
            let tags: Vec<String> = body
                .get("tags")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.create_tags(&tags).await?;
        }
        "delete_tags" => {
            let tags: Vec<String> = body
                .get("tags")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.delete_tags(&tags).await?;
        }
        "add_tags" => {
            let tags: Vec<String> = body
                .get("tags")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.add_tags(&hashes, &tags).await?;
        }
        "remove_tags" => {
            let tags: Vec<String> = body
                .get("tags")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            b.remove_tags(&hashes, &tags).await?;
        }
        "global_limits" => {
            let gl: GlobalLimitOptions = serde_json::from_value(
                body.get("global_limits")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            )?;
            b.set_global_limits(&gl).await?;
        }
        other => {
            return Err(BitError::invalid_input(format!(
                "unknown action op: {other}"
            )));
        }
    }
    Ok(json!({ "ok": true }))
}

async fn handle_profile_action(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let b = match st.mgr.backend(Some(&profile)) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    ok_or_err(execute_backend_action(b.as_ref(), &body).await)
}

async fn handle_list_categories(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
) -> Response {
    match st.mgr.backend(Some(&profile)) {
        Ok(b) => ok_or_err(b.list_categories().await),
        Err(e) => err_resp(e),
    }
}

async fn handle_list_tags(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
) -> Response {
    match st.mgr.backend(Some(&profile)) {
        Ok(b) => ok_or_err(b.list_tags().await),
        Err(e) => err_resp(e),
    }
}

async fn handle_toggle_alt_speed(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
) -> Response {
    match st.mgr.backend(Some(&profile)) {
        Ok(b) => ok_or_err(
            b.toggle_alt_speed()
                .await
                .map(|v| json!({ "alt_speed_enabled": v })),
        ),
        Err(e) => err_resp(e),
    }
}

async fn handle_get_prefs(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
) -> Response {
    match st.mgr.backend(Some(&profile)) {
        Ok(b) => ok_or_err(b.get_preferences().await),
        Err(e) => err_resp(e),
    }
}

async fn handle_set_prefs(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
    Json(prefs): Json<PreferencesMap>,
) -> Response {
    match st.mgr.backend(Some(&profile)) {
        Ok(b) => ok_or_err(b.set_preferences(prefs).await.map(|_| json!({"ok": true}))),
        Err(e) => err_resp(e),
    }
}

async fn handle_get_logs(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let lim = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let b = match st.mgr.backend(Some(&profile)) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let main = b.get_logs(lim).await.unwrap_or_default();
    let peers = b.get_peer_logs(lim).await.unwrap_or_default();
    Json(json!({ "main": main, "peers": peers })).into_response()
}

async fn handle_export_torrent(
    State(st): State<AppState>,
    AxumPath((profile, hash)): AxumPath<(String, String)>,
) -> Response {
    let b = match st.mgr.backend(Some(&profile)) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    match b.export_torrent(&hash).await {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/x-bittorrent")
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{hash}.torrent\""),
            )
            .body(Body::from(bytes))
            .unwrap(),
        Err(e) => err_resp(e),
    }
}

/// Real HTTP 206 Partial Content byte-range streaming straight from the native Rust BitTorrent engine.
async fn handle_stream_file(
    State(st): State<AppState>,
    AxumPath((_profile, hash, file_idx)): AxumPath<(String, String, usize)>,
    headers: HeaderMap,
) -> Response {
    let Some(eng) = &st.native else {
        return err_resp(BitError::unsupported("server", "native HTTP streaming"));
    };
    let (mut stream, filename, total_size) = match eng.open_stream(&hash, file_idx).await {
        Ok(v) => v,
        Err(e) => return err_resp(e),
    };
    let mime = mime_guess::from_path(&filename)
        .first_or_octet_stream()
        .to_string();

    if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok())
        && let Some((start, end)) = parse_byte_range(range_hdr, total_size)
    {
        if stream.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        }
        let len = end - start + 1;
        let limited = stream.take(len);
        let body = Body::from_stream(ReaderStream::new(limited));
        return Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{total_size}"),
            )
            .body(body)
            .unwrap();
    }

    let body = Body::from_stream(ReaderStream::new(stream));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, total_size.to_string())
        .body(body)
        .unwrap()
}

fn parse_byte_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (s, e) = first.split_once('-')?;
    if s.is_empty() {
        let suffix: u64 = e.parse().ok()?;
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = s.parse().ok()?;
    let end = if e.is_empty() {
        total - 1
    } else {
        e.parse::<u64>().ok()?.min(total - 1)
    };
    if start <= end && start < total {
        Some((start, end))
    } else {
        None
    }
}

async fn handle_search(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let include_qb = body
        .get("include_qb_search")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut remotes = Vec::new();
    if include_qb {
        for p in st.mgr.profile_names() {
            if let Ok(b) = st.mgr.backend(Some(&p))
                && b.capabilities().search_plugins
            {
                remotes.push(b);
            }
        }
    }
    let opts: SearchOptions = match serde_json::from_value(body) {
        Ok(o) => o,
        Err(e) => return err_resp(BitError::invalid_input(e.to_string())),
    };
    let agg = SearchAggregator::new(st.mgr.config().indexers, remotes);
    ok_or_err(agg.search(&opts, Some(st.mgr.search_cache())).await)
}

async fn handle_search_plugins(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
) -> Response {
    match st.mgr.backend(Some(&profile)) {
        Ok(b) => ok_or_err(b.list_search_plugins().await),
        Err(e) => err_resp(e),
    }
}

async fn handle_search_plugin_action(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let b = match st.mgr.backend(Some(&profile)) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let op = body.get("op").and_then(|v| v.as_str()).unwrap_or_default();
    let names: Vec<String> = body
        .get("names")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let sources: Vec<String> = body
        .get("sources")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let res = match op {
        "install" => b.install_search_plugins(&sources).await,
        "uninstall" => b.uninstall_search_plugins(&names).await,
        "enable" => b.enable_search_plugins(&names, true).await,
        "disable" => b.enable_search_plugins(&names, false).await,
        "update" => b.update_search_plugins().await,
        other => Err(BitError::invalid_input(format!(
            "unknown search plugin op: {other}"
        ))),
    };
    ok_or_err(res.map(|_| json!({ "ok": true })))
}

async fn handle_get_config(State(st): State<AppState>) -> Json<Value> {
    let mut cfg = st.mgr.config();
    for f in &mut cfg.rss_feeds {
        f.url = redact_url(&f.url);
    }
    Json(serde_json::to_value(cfg).unwrap_or_default())
}

#[derive(Deserialize)]
struct UpsertProfileReq {
    name: String,
    #[serde(flatten)]
    profile: ProfileConfig,
}

async fn handle_upsert_profile(
    State(st): State<AppState>,
    Json(req): Json<UpsertProfileReq>,
) -> Response {
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return err_resp(BitError::invalid_input("profile name is required"));
    }
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                // Preserve existing secrets if the UI submitted blank password/token on edit.
                let mut next = req.profile;
                if let Some(prev) = cfg.profiles.get(&name) {
                    if next.password.is_empty() {
                        next.password = prev.password.clone();
                    }
                    if next.token.is_empty() {
                        next.token = prev.token.clone();
                    }
                }
                cfg.profiles.insert(name.clone(), next);
                Ok(())
            })
            .map(|_| json!({ "ok": true, "name": name })),
    )
}

async fn handle_delete_profile(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    if name == "native" {
        return err_resp(BitError::invalid_input(
            "cannot remove the built-in native profile",
        ));
    }
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.profiles.remove(&name);
                if cfg.default_profile == name {
                    cfg.default_profile = cfg
                        .profiles
                        .keys()
                        .next()
                        .cloned()
                        .unwrap_or_else(|| "native".into());
                }
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_set_default_profile(
    State(st): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                if !cfg.profiles.contains_key(&name) {
                    return Err(BitError::not_found("profile", &name));
                }
                cfg.default_profile = name.clone();
                Ok(())
            })
            .map(|_| json!({ "ok": true, "default_profile": name })),
    )
}

async fn handle_upsert_routing_rule(
    State(st): State<AppState>,
    Json(rule): Json<RoutingRule>,
) -> Response {
    if rule.name.trim().is_empty() || rule.target_profile.trim().is_empty() {
        return err_resp(BitError::invalid_input(
            "routing rule name and target_profile are required",
        ));
    }
    let name = rule.name.clone();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.routing_rules.retain(|r| r.name != name);
                cfg.routing_rules.push(rule);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_delete_routing_rule(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.routing_rules.retain(|r| r.name != name);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_upsert_indexer(
    State(st): State<AppState>,
    Json(idx): Json<IndexerConfig>,
) -> Response {
    if idx.name.trim().is_empty() || idx.url.trim().is_empty() {
        return err_resp(BitError::invalid_input("indexer name and url are required"));
    }
    let name = idx.name.clone();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                let mut next = idx;
                if let Some(prev) = cfg.indexers.iter().find(|i| i.name == name)
                    && next.api_key.is_empty()
                {
                    next.api_key = prev.api_key.clone();
                }
                cfg.indexers.retain(|i| i.name != name);
                cfg.indexers.push(next);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_delete_indexer(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.indexers.retain(|i| i.name != name);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_upsert_watch_folder(
    State(st): State<AppState>,
    Json(wf): Json<WatchFolderConfig>,
) -> Response {
    if wf.name.trim().is_empty() || wf.dir.trim().is_empty() {
        return err_resp(BitError::invalid_input(
            "watch folder name and dir are required",
        ));
    }
    let name = wf.name.clone();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.watch_folders.retain(|w| w.name != name);
                cfg.watch_folders.push(wf);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_delete_watch_folder(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.watch_folders.retain(|w| w.name != name);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_scan_watch_folders(State(st): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(st.mgr.scan_watch_folders(true).await).unwrap_or_default())
}

async fn handle_set_schedule(
    State(st): State<AppState>,
    Json(sched): Json<BandwidthSchedule>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.bandwidth_schedule = sched;
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_sync_schedule(State(st): State<AppState>) -> Response {
    ok_or_err(st.mgr.evaluate_bandwidth_schedule().await)
}

async fn handle_upsert_ratio_group(
    State(st): State<AppState>,
    Json(rg): Json<RatioGroup>,
) -> Response {
    if rg.name.trim().is_empty() {
        return err_resp(BitError::invalid_input("ratio group name is required"));
    }
    let name = rg.name.clone();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.ratio_groups.retain(|g| g.name != name);
                cfg.ratio_groups.push(rg);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_delete_ratio_group(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.ratio_groups.retain(|g| g.name != name);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_run_ratio_groups(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let dry = body
        .get("dry_run")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    ok_or_err(st.mgr.evaluate_ratio_groups(dry).await)
}

async fn handle_upsert_hook(State(st): State<AppState>, Json(hook): Json<EventHook>) -> Response {
    if hook.name.trim().is_empty() || hook.event.trim().is_empty() {
        return err_resp(BitError::invalid_input("hook name and event are required"));
    }
    let name = hook.name.clone();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.hooks.retain(|h| h.name != name);
                cfg.hooks.push(hook);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_delete_hook(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.hooks.retain(|h| h.name != name);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_get_blocklist(State(st): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(st.mgr.blocklist_status()).unwrap_or_default())
}

async fn handle_set_blocklist(
    State(st): State<AppState>,
    Json(bl): Json<BlocklistConfig>,
) -> Response {
    if let Err(e) = st.mgr.mutate_and_save_config(|cfg| {
        cfg.blocklist = bl;
        Ok(())
    }) {
        return err_resp(e);
    }
    let cfg = st.mgr.config().blocklist;
    if cfg.enabled && (!cfg.file_path.is_empty() || !cfg.url.is_empty()) {
        ok_or_err(st.mgr.reload_blocklist().await)
    } else {
        Json(serde_json::to_value(st.mgr.blocklist_status()).unwrap_or_default()).into_response()
    }
}

async fn handle_reload_blocklist(State(st): State<AppState>) -> Response {
    ok_or_err(st.mgr.reload_blocklist().await)
}

async fn handle_check_blocklist(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let ip = body.get("ip").and_then(|v| v.as_str()).unwrap_or_default();
    if ip.is_empty() {
        return err_resp(BitError::invalid_input("ip is required"));
    }
    Json(json!({ "ip": ip, "blocked": st.mgr.check_blocklist_ip(ip) })).into_response()
}

async fn handle_apply_preset(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let preset = body
        .get("preset")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    ok_or_err(
        st.mgr
            .apply_preset(Some(&profile), preset)
            .await
            .map(|applied| json!({ "ok": true, "preset": preset, "applied": applied })),
    )
}

async fn handle_upsert_rss_feed(State(st): State<AppState>, Json(feed): Json<RssFeed>) -> Response {
    if feed.name.trim().is_empty() || feed.url.trim().is_empty() {
        return err_resp(BitError::invalid_input("feed name and url are required"));
    }
    let name = feed.name.clone();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.rss_feeds.retain(|f| f.name != name);
                cfg.rss_feeds.push(feed);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_delete_rss_feed(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.rss_feeds.retain(|f| f.name != name);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_upsert_rss_rule(State(st): State<AppState>, Json(rule): Json<RssRule>) -> Response {
    if rule.name.trim().is_empty() {
        return err_resp(BitError::invalid_input("rule name is required"));
    }
    let name = rule.name.clone();
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.rss_rules.retain(|r| r.name != name);
                cfg.rss_rules.push(rule);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_delete_rss_rule(
    State(st): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    ok_or_err(
        st.mgr
            .mutate_and_save_config(|cfg| {
                cfg.rss_rules.retain(|r| r.name != name);
                Ok(())
            })
            .map(|_| json!({ "ok": true })),
    )
}

async fn handle_remote_rss_list(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
) -> Response {
    let b = match st.mgr.backend(Some(&profile)) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let feeds = b.list_remote_rss_feeds().await;
    let rules = b.list_remote_rss_rules().await;
    match (feeds, rules) {
        (Ok(f), Ok(r)) => Json(json!({ "feeds": f, "rules": r })).into_response(),
        (Err(e), _) | (_, Err(e)) => err_resp(e),
    }
}

async fn handle_remote_rss_action(
    State(st): State<AppState>,
    AxumPath(profile): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let b = match st.mgr.backend(Some(&profile)) {
        Ok(b) => b,
        Err(e) => return err_resp(e),
    };
    let op = body.get("op").and_then(|v| v.as_str()).unwrap_or_default();
    let res = match op {
        "add_feed" => {
            b.add_remote_rss_feed(
                body.get("url").and_then(|v| v.as_str()).unwrap_or_default(),
                body.get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await
        }
        "remove_item" => {
            b.remove_remote_rss_item(
                body.get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await
        }
        "refresh" => {
            b.refresh_remote_rss_item(
                body.get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await
        }
        "set_rule" => match serde_json::from_value::<RssRule>(
            body.get("rule").cloned().unwrap_or_else(|| json!({})),
        ) {
            Ok(r) => b.set_remote_rss_rule(&r).await,
            Err(e) => Err(BitError::invalid_input(e.to_string())),
        },
        "remove_rule" => {
            b.remove_remote_rss_rule(
                body.get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            )
            .await
        }
        other => Err(BitError::invalid_input(format!(
            "unknown remote rss op: {other}"
        ))),
    };
    ok_or_err(res.map(|_| json!({ "ok": true })))
}

async fn handle_meta_inspect(Json(body): Json<Value>) -> Response {
    if let Some(b64) = body.get("torrent_base64").and_then(|v| v.as_str())
        && !b64.is_empty()
    {
        return match base64::engine::general_purpose::STANDARD.decode(b64) {
            Ok(raw) => ok_or_err(torrentmeta::inspect_bytes(&raw).map(torrentmeta::redact_meta)),
            Err(e) => err_resp(BitError::invalid_input(format!("invalid base64: {e}"))),
        };
    }
    let target = body
        .get("target")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if target.is_empty() {
        return err_resp(BitError::invalid_input(
            "target (magnet/path) or torrent_base64 is required",
        ));
    }
    ok_or_err(torrentmeta::inspect_source(target).map(torrentmeta::redact_meta))
}

async fn handle_rss_list(State(st): State<AppState>) -> Json<Value> {
    let cfg = st.mgr.config();
    let feeds: Vec<_> = cfg
        .rss_feeds
        .into_iter()
        .map(|mut f| {
            f.url = redact_url(&f.url);
            f
        })
        .collect();
    Json(json!({ "feeds": feeds, "rules": cfg.rss_rules }))
}

async fn handle_rss_run(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let dry = body
        .get("dry_run")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let cfg = st.mgr.config();
    let mut rm = RssManager::new(PathBuf::from(&cfg.daemon.state_dir).join("rss_history.json"));
    let mgr = st.mgr.clone();
    ok_or_err(
        rm.run_rules(&cfg.rss_feeds, &cfg.rss_rules, dry, |rule, item| {
            let m = mgr.clone();
            async move {
                let src = if !item.magnet_uri.is_empty() {
                    item.magnet_uri
                } else {
                    item.torrent_url
                };
                m.add_torrent_smart(
                    if rule.target_profile.is_empty() {
                        None
                    } else {
                        Some(rule.target_profile.as_str())
                    },
                    AddOptions {
                        source: Some(src),
                        category: if rule.assigned_category.is_empty() {
                            None
                        } else {
                            Some(rule.assigned_category)
                        },
                        tags: rule.tags,
                        save_path: if rule.save_path.is_empty() {
                            None
                        } else {
                            Some(rule.save_path)
                        },
                        paused: rule.add_paused,
                        ..Default::default()
                    },
                )
                .await?;
                Ok(())
            }
        })
        .await,
    )
}

async fn handle_meta_audit(Json(body): Json<Value>) -> Response {
    let target = body
        .get("target")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if target.is_empty() {
        return err_resp(BitError::invalid_input("target path is required"));
    }
    let p = Path::new(target);
    if p.is_dir() {
        ok_or_err(torrentmeta::audit_directory(p))
    } else {
        ok_or_err(torrentmeta::audit_torrent_file(p))
    }
}

async fn handle_meta_create(Json(body): Json<Value>) -> Response {
    let input_path = body
        .get("input_path")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let output_path = body
        .get("output_path")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if input_path.is_empty() || output_path.is_empty() {
        return err_resp(BitError::invalid_input(
            "input_path and output_path are required",
        ));
    }
    let trackers: Vec<String> = body
        .get("trackers")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let private = body
        .get("private")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let source = body
        .get("source")
        .and_then(|v| v.as_str())
        .map(String::from);
    let piece_length = body
        .get("piece_length")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    match torrentmeta::create_torrent(&torrentmeta::CreateOptions {
        input_path,
        trackers,
        private,
        source,
        piece_length,
        ..Default::default()
    }) {
        Ok((raw, meta)) => {
            if let Some(parent) = Path::new(&output_path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::write(&output_path, raw) {
                return err_resp(BitError::from(e));
            }
            Json(json!({ "output_path": output_path, "meta": torrentmeta::redact_meta(meta) }))
                .into_response()
        }
        Err(e) => err_resp(e),
    }
}

async fn handle_cross_seed_plan(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let p = q.get("profile").map(String::as_str);
    ok_or_err(st.mgr.plan_cross_seed(p).await)
}

async fn handle_whitelist(Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let query = q.get("q").map(String::as_str).unwrap_or("");
    Json(serde_json::to_value(ptguard::lookup_client(query)).unwrap_or_default())
}

async fn handle_sse_events(
    State(st): State<AppState>,
) -> Sse<impl Stream<Item = std::result::Result<Event, Infallible>>> {
    let stream = async_stream_poll(st.mgr.clone());
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn async_stream_poll(
    mgr: Arc<RouterManager>,
) -> impl Stream<Item = std::result::Result<Event, Infallible>> {
    futures::stream::unfold(mgr, |m| async move {
        let profiles = m.doctor().await;
        let (mut dl, mut up, mut active, mut total) = (0u64, 0u64, 0usize, 0usize);
        for p in &profiles {
            if let Some(s) = &p.stats {
                dl += s.download_speed;
                up += s.upload_speed;
                active += s.active_torrents;
                total += s.total_torrents;
            }
        }
        let (items, _) = m
            .list_torrents(Some("all"), &ListFilter::default())
            .await
            .unwrap_or_default();
        let payload = json!({
            "status": {
                "total_download_speed": dl,
                "total_upload_speed": up,
                "active_torrents": active,
                "total_torrents": total,
                "profiles": profiles,
                "routing_rules": m.config().routing_rules,
            },
            "torrents": items,
        });
        let data = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
        tokio::time::sleep(Duration::from_secs(2)).await;
        Some((Ok(Event::default().event("snapshot").data(data)), m))
    })
}

// --- Direct Native Engine Endpoints (for BitRemoteClient CLI/MCP daemon bridge) ---
fn native_or_err(st: &AppState) -> bit_core::Result<&Arc<NativeEngine>> {
    st.native
        .as_ref()
        .ok_or_else(|| BitError::daemon_unreachable("native", "native engine not started"))
}

async fn handle_native_stats(State(st): State<AppState>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_transfer_stats().await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_build_info(State(st): State<AppState>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.build_info().await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_list(State(st): State<AppState>, Json(f): Json<ListFilter>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.list_torrents(&f).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_add(State(st): State<AppState>, Json(req): Json<AddReq>) -> Response {
    let eng = match native_or_err(&st) {
        Ok(e) => e,
        Err(e) => return err_resp(e),
    };
    let torrent_bytes = match req.torrent_base64 {
        Some(b64) if !b64.is_empty() => base64::engine::general_purpose::STANDARD.decode(b64).ok(),
        _ => None,
    };
    ok_or_err(
        eng.add_torrent(AddOptions {
            source: req.source,
            torrent_bytes,
            filename: req.filename,
            save_path: req.save_path,
            category: req.category,
            tags: req.tags,
            paused: req.paused,
            sequential: req.sequential,
            first_last_piece_prio: req.first_last_piece_prio,
            skip_checking: req.skip_checking,
            auto_tmm: req.auto_tmm,
            download_limit: req.download_limit,
            upload_limit: req.upload_limit,
            ratio_limit: req.ratio_limit,
            seeding_time_limit: req.seeding_time_limit,
            rename: req.rename,
            allow_private_native: req.allow_private_native,
            ..Default::default()
        })
        .await,
    )
}
async fn handle_native_get(State(st): State<AppState>, AxumPath(h): AxumPath<String>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_torrent(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_props(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_properties(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_files(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_files(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_trackers(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_trackers(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_peers(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_peers(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_pieces(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_piece_states(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_piece_hashes(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_piece_hashes(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_webseeds(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_webseeds(&h).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_export(
    State(st): State<AppState>,
    AxumPath(h): AxumPath<String>,
) -> Response {
    let eng = match native_or_err(&st) {
        Ok(e) => e,
        Err(e) => return err_resp(e),
    };
    match eng.export_torrent(&h).await {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/x-bittorrent")
            .body(Body::from(bytes))
            .unwrap(),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_action(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(execute_backend_action(e.as_ref(), &body).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_categories(State(st): State<AppState>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.list_categories().await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_tags(State(st): State<AppState>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.list_tags().await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_alt_speed(State(st): State<AppState>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(
            e.toggle_alt_speed()
                .await
                .map(|v| json!({ "alt_speed_enabled": v })),
        ),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_get_prefs(State(st): State<AppState>) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_preferences().await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_set_prefs(
    State(st): State<AppState>,
    Json(p): Json<PreferencesMap>,
) -> Response {
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.set_preferences(p).await.map(|_| json!({"ok": true}))),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_logs(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let lim = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(50);
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_logs(lim).await),
        Err(e) => err_resp(e),
    }
}
async fn handle_native_peer_logs(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let lim = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(50);
    match native_or_err(&st) {
        Ok(e) => ok_or_err(e.get_peer_logs(lim).await),
        Err(e) => err_resp(e),
    }
}

async fn serve_embedded_web(uri: axum::http::Uri) -> Response {
    let req_path = uri.path().trim_start_matches('/');
    let asset_path = if req_path.is_empty() {
        "index.html"
    } else {
        req_path
    };
    let file = WebAssets::get(asset_path).or_else(|| WebAssets::get("index.html"));
    match file {
        Some(content) => {
            let mime = mime_guess::from_path(asset_path)
                .first_or_octet_stream()
                .to_string();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .body(Body::from(content.data.into_owned()))
                .unwrap()
        }
        None => (StatusCode::NOT_FOUND, "Web UI not built").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bit_core::config::Config;
    use bit_engine::NativeEngineConfig;
    use tempfile::tempdir;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn serves_embedded_web_ui_qb_v2_compat_mcp_and_http_range_stream() {
        let tmp = tempdir().unwrap();
        let dl = tmp.path().join("dl");
        std::fs::create_dir_all(&dl).unwrap();
        let data = b"hello-rust-bit-server-range-stream-0123456789".repeat(512);
        let file_path = dl.join("video.bin");
        std::fs::write(&file_path, &data).unwrap();

        let (tor_bytes, meta) = torrentmeta::create_torrent(&torrentmeta::CreateOptions {
            input_path: file_path.display().to_string(),
            piece_length: 16384,
            ..Default::default()
        })
        .unwrap();

        let eng = Arc::new(
            NativeEngine::start(NativeEngineConfig {
                profile_name: "native".into(),
                state_dir: tmp.path().join("state"),
                download_dir: dl.clone(),
                listen_port: 0,
                disable_dht: true,
                disable_lsd: true,
                disable_upnp: true,
                enforce_pt_guard: true,
                stream_base_url: String::new(),
            })
            .await
            .unwrap(),
        );
        eng.add_torrent(AddOptions {
            torrent_bytes: Some(tor_bytes),
            save_path: Some(dl.display().to_string()),
            ..Default::default()
        })
        .await
        .unwrap();
        for _ in 0..40 {
            if eng.get_torrent(&meta.info_hash_v1).await.unwrap().progress >= 1.0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        let mgr = Arc::new(RouterManager::new(Config::default()));
        mgr.register_backend("native", eng.clone());
        let app = build_router(AppState {
            mgr,
            native: Some(eng),
            auth_token: String::new(),
        });

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let http = reqwest::Client::new();

        // 1. Embedded Web UI serves index.html
        let html = http
            .get(format!("http://{addr}/"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(html.contains("bit — Agent-Native BitTorrent Control Plane"));

        // 2. Drop-in qBittorrent WebAPI v2 compat (version + sync/maindata + pieceHashes + rss + search)
        let qb_ver = http
            .get(format!("http://{addr}/api/v2/app/webapiVersion"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(qb_ver, "2.11.2");

        let maindata: Value = http
            .get(format!("http://{addr}/api/v2/sync/maindata?rid=0"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(maindata["rid"], json!(1));
        assert!(maindata["torrents"][&meta.info_hash_v1].is_object());
        assert!(maindata["server_state"]["connection_status"].is_string());

        let piece_hashes: Vec<String> = http
            .get(format!(
                "http://{addr}/api/v2/torrents/pieceHashes?hash={}",
                meta.info_hash_v1
            ))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!piece_hashes.is_empty());

        let plugins: Vec<Value> = http
            .get(format!("http://{addr}/api/v2/search/plugins"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!plugins.is_empty());

        // 2b. /api/v1/meta/inspect & /api/v1/config
        let insp: Value = http
            .post(format!("http://{addr}/api/v1/meta/inspect"))
            .json(&json!({ "target": format!("magnet:?xt=urn:btih:{}&dn=Sample", meta.info_hash_v1) }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(insp["info_hash_v1"], json!(meta.info_hash_v1));

        // 3. Streamable HTTP MCP endpoint
        let mcp_res = http
            .post(format!("http://{addr}/mcp"))
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}))
            .send()
            .await
            .unwrap();
        assert!(mcp_res.status().is_success());
        assert!(mcp_res.headers().contains_key("Mcp-Session-Id"));

        // 4. HTTP 206 Range Streaming straight from librqbit
        let stream_res = http
            .get(format!(
                "http://{addr}/api/v1/stream/native/{}/0",
                meta.info_hash_v1
            ))
            .header("Range", "bytes=6-19")
            .send()
            .await
            .unwrap();
        assert_eq!(stream_res.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        let chunk = stream_res.bytes().await.unwrap();
        assert_eq!(&chunk[..], &data[6..20]);

        // 5. Drop-in Transmission RPC v17 façade roundtrip via our own TransmissionClient adapter
        let tr_client = bit_adapters::transmission::TransmissionClient::new(
            bit_adapters::transmission::TransmissionOptions {
                profile: "tr-self".into(),
                base_url: format!("http://{addr}"),
                username: String::new(),
                password: String::new(),
                timeout_sec: 10,
                insecure_tls: false,
            },
        )
        .unwrap();
        let tr_stats = tr_client.get_transfer_stats().await.unwrap();
        assert_eq!(tr_stats.total_torrents, 1);
        let tr_list = tr_client
            .list_torrents(&ListFilter::default())
            .await
            .unwrap();
        assert_eq!(tr_list.len(), 1);
        assert_eq!(tr_list[0].hash, meta.info_hash_v1);
        let tr_files = tr_client.get_files(&meta.info_hash_v1).await.unwrap();
        assert_eq!(tr_files.len(), 1);
        assert_eq!(tr_files[0].path, "video.bin");
    }
}
