use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
use bit_core::ptguard;
use bit_core::redact::redact_url;
use bit_core::torrentmeta;
use bit_core::{
    AddOptions, BitError, FilePriority, FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter,
    QueueAction, Result, RssRule, TorrentState,
};
use bit_discover::rss::RssManager;
use bit_discover::search::{SearchAggregator, SearchOptions};
use bit_router::RouterManager;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub const PROTOCOL_VERSION_LATEST: &str = "2025-03-26";
pub const SERVER_NAME: &str = "bit";
pub const SERVER_VERSION: &str = "0.2.0";

const SERVER_INSTRUCTIONS: &str = r#"bit is a Rust Agent-native BitTorrent client, 1:1 multi-backend control plane, and embedded Web UI.
Non-negotiable safety rules:
1. Private tracker (BEP 27) torrents are blocked on non-whitelisted engines (native/rqbit/aria2) and routed to configured PT-whitelisted backends (qbittorrent/transmission/deluge/rtorrent). Never spoof PeerID or User-Agent.
2. Tracker passkeys and indexer API keys are redacted automatically. Pass opaque search_result_id handles from bit_search into bit_add_torrent so secrets never enter LLM context.
3. Always preview destructive deletions with dry_run=true and require confirm=true before deleting local files or H&R/protected-tag torrents."#;

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
}

pub struct McpServer {
    mgr: Arc<RouterManager>,
}

impl McpServer {
    pub fn new(mgr: Arc<RouterManager>) -> Self {
        Self { mgr }
    }

    pub async fn handle_request(&self, req: JsonRpcRequest) -> Option<JsonRpcResponse> {
        if req.method.starts_with("notifications/") {
            return None;
        }
        let id = req.id.clone();
        let make_ok = |val: Value| {
            Some(JsonRpcResponse {
                jsonrpc: "2.0".into(),
                id: id.clone(),
                result: Some(val),
                error: None,
            })
        };
        let make_err = |code: i32, msg: String| {
            Some(JsonRpcResponse {
                jsonrpc: "2.0".into(),
                id: id.clone(),
                result: None,
                error: Some(JsonRpcError { code, message: msg }),
            })
        };

        match req.method.as_str() {
            "initialize" => {
                let req_ver = req
                    .params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .unwrap_or(PROTOCOL_VERSION_LATEST);
                let ver = if req_ver == "2024-11-05" || req_ver == "2025-03-26" {
                    req_ver
                } else {
                    PROTOCOL_VERSION_LATEST
                };
                make_ok(json!({
                    "protocolVersion": ver,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
                    "instructions": SERVER_INSTRUCTIONS
                }))
            }
            "ping" => make_ok(json!({})),
            "tools/list" => make_ok(json!({ "tools": tool_definitions() })),
            "tools/call" => {
                let name = req
                    .params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let args = req
                    .params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match self.dispatch_tool(name, &args).await {
                    Ok(val) => {
                        let pretty = serde_json::to_string_pretty(&val).unwrap_or_default();
                        make_ok(json!({
                            "content": [{ "type": "text", "text": pretty }],
                            "structuredContent": val,
                            "isError": false
                        }))
                    }
                    Err(err) => {
                        let payload =
                            serde_json::to_string_pretty(&err.to_json()).unwrap_or_default();
                        make_ok(json!({
                            "content": [{ "type": "text", "text": payload }],
                            "isError": true
                        }))
                    }
                }
            }
            "resources/list" => make_ok(json!({ "resources": resource_definitions() })),
            "resources/read" => {
                let uri = req
                    .params
                    .get("uri")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                match self.read_resource(uri).await {
                    Ok(text) => make_ok(json!({
                        "contents": [{ "uri": uri, "mimeType": "application/json", "text": text }]
                    })),
                    Err(e) => make_err(-32002, e.message),
                }
            }
            "prompts/list" => make_ok(json!({ "prompts": prompt_definitions() })),
            "prompts/get" => {
                let name = req
                    .params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let args = req
                    .params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match render_prompt(name, &args) {
                    Ok((desc, messages)) => {
                        make_ok(json!({ "description": desc, "messages": messages }))
                    }
                    Err(e) => make_err(-32602, e.message),
                }
            }
            other => make_err(-32601, format!("method not found: {other}")),
        }
    }

    async fn dispatch_tool(&self, name: &str, args: &Value) -> Result<Value> {
        match name {
            "bit_status" => {
                if let Some(p) = opt_str(args, "profile") {
                    let b = self.mgr.backend(Some(&p))?;
                    return Ok(serde_json::to_value(b.get_transfer_stats().await?)?);
                }
                let profiles = self.mgr.doctor().await;
                let (mut dl, mut up, mut active, mut total) = (0u64, 0u64, 0usize, 0usize);
                for p in &profiles {
                    if let Some(st) = &p.stats {
                        dl += st.download_speed;
                        up += st.upload_speed;
                        active += st.active_torrents;
                        total += st.total_torrents;
                    }
                }
                Ok(json!({
                    "total_download_speed": dl,
                    "total_upload_speed": up,
                    "active_torrents": active,
                    "total_torrents": total,
                    "profiles": profiles,
                }))
            }
            "bit_profiles" => {
                let cfg = self.mgr.config();
                if opt_bool(args, "ping").unwrap_or(true) {
                    Ok(json!({
                        "default_profile": cfg.default_profile,
                        "profiles": self.mgr.doctor().await,
                        "routing_rules": cfg.routing_rules,
                    }))
                } else {
                    Ok(json!({
                        "default_profile": cfg.default_profile,
                        "profiles": cfg.profiles,
                        "routing_rules": cfg.routing_rules,
                    }))
                }
            }
            "bit_list_torrents" => {
                let prof = opt_str(args, "profile");
                let (items, errs) = self
                    .mgr
                    .list_torrents(
                        prof.as_deref(),
                        &ListFilter {
                            state: opt_str(args, "state"),
                            category: opt_str(args, "category"),
                            tag: opt_str(args, "tag"),
                            tracker: opt_str(args, "tracker"),
                            query: opt_str(args, "query"),
                            sort: opt_str(args, "sort"),
                            reverse: opt_bool(args, "reverse").unwrap_or(false),
                            limit: Some(opt_usize(args, "limit").unwrap_or(30)),
                            offset: opt_usize(args, "offset"),
                            ..Default::default()
                        },
                    )
                    .await?;
                if opt_bool(args, "compact").unwrap_or(true) {
                    let compact: Vec<_> = items.iter().map(|t| t.compact()).collect();
                    Ok(json!({ "count": compact.len(), "torrents": compact, "errors": errs }))
                } else {
                    Ok(json!({ "count": items.len(), "torrents": items, "errors": errs }))
                }
            }
            "bit_inspect_torrent" => {
                let hash = req_str(args, "hash")?;
                let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                let t = b.get_torrent(&hash).await?;
                let mut out = json!({ "torrent": t });
                for inc in str_vec(args, "include") {
                    match inc.to_ascii_lowercase().as_str() {
                        "properties" => {
                            if let Ok(v) = b.get_properties(&t.hash).await {
                                out["properties"] = serde_json::to_value(v)?;
                            }
                        }
                        "files" => {
                            if let Ok(v) = b.get_files(&t.hash).await {
                                out["files"] = serde_json::to_value(v)?;
                            }
                        }
                        "trackers" => {
                            if let Ok(v) = b.get_trackers(&t.hash).await {
                                out["trackers"] = serde_json::to_value(v)?;
                            }
                        }
                        "peers" => {
                            if let Ok(mut v) = b.get_peers(&t.hash).await {
                                v.truncate(50);
                                out["peers"] = serde_json::to_value(v)?;
                            }
                        }
                        "pieces" => {
                            if let Ok(ps) = b.get_piece_states(&t.hash).await {
                                let complete = ps.iter().filter(|&&s| s == 2).count();
                                let dl = ps.iter().filter(|&&s| s == 1).count();
                                out["piece_summary"] = json!({
                                    "total": ps.len(),
                                    "complete": complete,
                                    "downloading": dl,
                                    "missing": ps.len().saturating_sub(complete + dl),
                                });
                            }
                        }
                        "webseeds" => {
                            if let Ok(v) = b.get_webseeds(&t.hash).await {
                                out["webseeds"] = serde_json::to_value(v)?;
                            }
                        }
                        "stream_url" => {
                            if let Ok(u) = b.stream_url(&t.hash, 0).await {
                                out["stream_url_file_0"] = json!(u);
                            }
                        }
                        _ => {}
                    }
                }
                Ok(out)
            }
            "bit_add_torrent" => {
                let mut source = opt_str(args, "source");
                if let Some(rid) = opt_str(args, "search_result_id") {
                    let hit = self
                        .mgr
                        .search_cache()
                        .lookup(&rid)
                        .ok_or_else(|| BitError::not_found("search_result_id", &rid))?;
                    source = Some(hit.source_url);
                }
                let torrent_bytes = match opt_str(args, "torrent_base64") {
                    Some(b64) => Some(
                        base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .map_err(|e| BitError::invalid_input(format!("invalid base64: {e}")))?,
                    ),
                    None => None,
                };
                if source.is_none() && torrent_bytes.is_none() {
                    return Err(BitError::invalid_input(
                        "provide source, torrent_base64, or search_result_id",
                    ));
                }
                let res = self
                    .mgr
                    .add_torrent_smart(
                        opt_str(args, "profile").as_deref(),
                        AddOptions {
                            source,
                            torrent_bytes,
                            save_path: opt_str(args, "save_path"),
                            category: opt_str(args, "category"),
                            tags: str_vec(args, "tags"),
                            paused: opt_bool(args, "paused").unwrap_or(false),
                            sequential: opt_bool(args, "sequential").unwrap_or(false),
                            first_last_piece_prio: opt_bool(args, "first_last_prio")
                                .unwrap_or(false),
                            skip_checking: opt_bool(args, "skip_checking").unwrap_or(false),
                            auto_tmm: opt_bool(args, "auto_tmm"),
                            content_layout: opt_str(args, "content_layout"),
                            download_limit: opt_i64(args, "download_limit"),
                            upload_limit: opt_i64(args, "upload_limit"),
                            ratio_limit: opt_f64(args, "ratio_limit"),
                            seeding_time_limit: opt_i64(args, "seeding_time_limit"),
                            rename: opt_str(args, "rename"),
                            allow_private_native: opt_bool(args, "allow_private_native")
                                .unwrap_or(false),
                            ..Default::default()
                        },
                    )
                    .await?;
                Ok(serde_json::to_value(res)?)
            }
            "bit_control_torrents" => {
                let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                let action = req_str(args, "action")?.to_ascii_lowercase();
                let hashes = str_vec(args, "hashes");
                match action.as_str() {
                    "start" | "resume" => b.start_torrents(&hashes).await?,
                    "stop" | "pause" => b.stop_torrents(&hashes).await?,
                    "recheck" | "verify" => b.recheck_torrents(&hashes).await?,
                    "reannounce" => b.reannounce_torrents(&hashes).await?,
                    "queue_top" => b.set_queue_priority(&hashes, QueueAction::Top).await?,
                    "queue_up" => b.set_queue_priority(&hashes, QueueAction::Up).await?,
                    "queue_down" => b.set_queue_priority(&hashes, QueueAction::Down).await?,
                    "queue_bottom" => b.set_queue_priority(&hashes, QueueAction::Bottom).await?,
                    "set_flags" => {
                        b.set_torrent_flags(
                            &hashes,
                            &FlagOptions {
                                sequential: opt_bool(args, "sequential"),
                                first_last_prio: opt_bool(args, "first_last_prio"),
                                force_start: opt_bool(args, "force_start"),
                                super_seeding: opt_bool(args, "super_seeding"),
                                auto_tmm: opt_bool(args, "auto_tmm"),
                            },
                        )
                        .await?
                    }
                    other => {
                        return Err(BitError::invalid_input(format!(
                            "unknown control action: {other}"
                        )));
                    }
                }
                Ok(json!({ "ok": true, "action": action, "count": hashes.len() }))
            }
            "bit_remove_torrents" => {
                let prof = opt_str(args, "profile");
                let hashes = str_vec(args, "hashes");
                let delete_files = opt_bool(args, "delete_files").unwrap_or(false);
                let dry_run = opt_bool(args, "dry_run").unwrap_or(false);
                let confirm = opt_bool(args, "confirm").unwrap_or(false);

                let preview = self
                    .mgr
                    .preview_delete(prof.as_deref(), &hashes, delete_files)
                    .await?;
                if dry_run {
                    return Ok(json!({ "dry_run": true, "preview": preview }));
                }
                let needs_confirm = (delete_files
                    && self.mgr.config().safety.require_delete_confirm)
                    || !preview.protected.is_empty();
                if needs_confirm && !confirm {
                    return Ok(json!({
                        "blocked": true,
                        "error": BitError::confirmation_required("remove_torrents").message,
                        "preview": preview
                    }));
                }
                let b = self.mgr.backend(prof.as_deref())?;
                b.remove_torrents(&hashes, delete_files).await?;
                Ok(json!({ "ok": true, "removed": hashes.len(), "delete_files": delete_files }))
            }
            "bit_manage_files" => {
                let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                let action = req_str(args, "action")?.to_ascii_lowercase();
                match action.as_str() {
                    "set_priority" => {
                        let hash = req_str(args, "hash")?;
                        let indices = usize_vec(args, "file_indices");
                        let prio = FilePriority::from_code(opt_i64(args, "priority").unwrap_or(1));
                        b.set_file_priority(&hash, &indices, prio).await?;
                    }
                    "move_location" => {
                        let mut hashes = str_vec(args, "hashes");
                        if hashes.is_empty()
                            && let Some(h) = opt_str(args, "hash")
                        {
                            hashes.push(h);
                        }
                        b.set_location(&hashes, &req_str(args, "location")?).await?;
                    }
                    "set_download_path" => {
                        let hashes = str_vec(args, "hashes");
                        b.set_download_path(&hashes, &req_str(args, "location")?)
                            .await?;
                    }
                    "rename_torrent" => {
                        b.rename_torrent(&req_str(args, "hash")?, &req_str(args, "name")?)
                            .await?;
                    }
                    "rename_file" => {
                        b.rename_file(
                            &req_str(args, "hash")?,
                            &req_str(args, "old_path")?,
                            &req_str(args, "new_path")?,
                        )
                        .await?;
                    }
                    "rename_folder" => {
                        b.rename_folder(
                            &req_str(args, "hash")?,
                            &req_str(args, "old_path")?,
                            &req_str(args, "new_path")?,
                        )
                        .await?;
                    }
                    "export_torrent" => {
                        let bytes = b.export_torrent(&req_str(args, "hash")?).await?;
                        if let Some(out) = opt_str(args, "output_path") {
                            std::fs::write(&out, &bytes)?;
                            return Ok(
                                json!({ "ok": true, "output_path": out, "bytes": bytes.len() }),
                            );
                        }
                        return Ok(json!({
                            "ok": true,
                            "bytes": bytes.len(),
                            "torrent_base64": base64::engine::general_purpose::STANDARD.encode(&bytes)
                        }));
                    }
                    other => {
                        return Err(BitError::invalid_input(format!(
                            "unknown file action: {other}"
                        )));
                    }
                }
                Ok(json!({ "ok": true, "action": action }))
            }
            "bit_manage_taxonomy" => {
                let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                match req_str(args, "action")?.to_ascii_lowercase().as_str() {
                    "list_categories" => Ok(serde_json::to_value(b.list_categories().await?)?),
                    "create_category" => {
                        b.create_category(
                            &req_str(args, "name")?,
                            &opt_str(args, "save_path").unwrap_or_default(),
                        )
                        .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "edit_category" => {
                        b.edit_category(
                            &req_str(args, "name")?,
                            &opt_str(args, "save_path").unwrap_or_default(),
                        )
                        .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "remove_categories" => {
                        b.remove_categories(&str_vec(args, "names")).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "set_category" => {
                        b.set_category(&str_vec(args, "hashes"), &req_str(args, "name")?)
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "list_tags" => Ok(serde_json::to_value(b.list_tags().await?)?),
                    "create_tags" => {
                        b.create_tags(&str_vec(args, "tags")).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "delete_tags" => {
                        b.delete_tags(&str_vec(args, "tags")).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "add_tags" => {
                        b.add_tags(&str_vec(args, "hashes"), &str_vec(args, "tags"))
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "remove_tags" => {
                        b.remove_tags(&str_vec(args, "hashes"), &str_vec(args, "tags"))
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    other => Err(BitError::invalid_input(format!(
                        "unknown taxonomy action: {other}"
                    ))),
                }
            }
            "bit_manage_limits_and_prefs" => {
                let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                match req_str(args, "action")?.to_ascii_lowercase().as_str() {
                    "set_global_limits" => {
                        b.set_global_limits(&GlobalLimitOptions {
                            download_limit: opt_i64(args, "download_limit"),
                            upload_limit: opt_i64(args, "upload_limit"),
                        })
                        .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "toggle_alt_speed" => {
                        let on = b.toggle_alt_speed().await?;
                        Ok(json!({ "alt_speed_enabled": on }))
                    }
                    "set_torrent_limits" => {
                        b.set_torrent_limits(
                            &str_vec(args, "hashes"),
                            &LimitOptions {
                                download_limit: opt_i64(args, "download_limit"),
                                upload_limit: opt_i64(args, "upload_limit"),
                                ratio_limit: opt_f64(args, "ratio_limit"),
                                seeding_time_limit: opt_i64(args, "seeding_time_limit"),
                                inactive_seeding_time_limit: None,
                            },
                        )
                        .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "add_trackers" => {
                        b.add_trackers(&req_str(args, "hash")?, &str_vec(args, "urls"))
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "edit_tracker" => {
                        b.edit_tracker(
                            &req_str(args, "hash")?,
                            &req_str(args, "orig_url")?,
                            &req_str(args, "new_url")?,
                        )
                        .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "remove_trackers" => {
                        b.remove_trackers(&req_str(args, "hash")?, &str_vec(args, "urls"))
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "add_peers" => {
                        b.add_peers(&str_vec(args, "hashes"), &str_vec(args, "peers"))
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "ban_peers" => {
                        b.ban_peers(&str_vec(args, "peers")).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "get_preferences" => Ok(serde_json::to_value(b.get_preferences().await?)?),
                    "set_preferences" => {
                        let prefs = serde_json::from_value(
                            args.get("preferences")
                                .cloned()
                                .unwrap_or_else(|| json!({})),
                        )?;
                        b.set_preferences(prefs).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "get_logs" => Ok(serde_json::to_value(
                        b.get_logs(opt_usize(args, "limit").unwrap_or(50)).await?,
                    )?),
                    "get_peer_logs" => Ok(serde_json::to_value(
                        b.get_peer_logs(opt_usize(args, "limit").unwrap_or(50))
                            .await?,
                    )?),
                    other => Err(BitError::invalid_input(format!("unknown action: {other}"))),
                }
            }
            "bit_search" => {
                let mut remotes = Vec::new();
                if opt_bool(args, "include_qb_search").unwrap_or(false) {
                    for p in self.mgr.profile_names() {
                        if let Ok(b) = self.mgr.backend(Some(&p))
                            && b.capabilities().search_plugins
                        {
                            remotes.push(b);
                        }
                    }
                }
                let agg = SearchAggregator::new(self.mgr.config().indexers, remotes);
                let resp = agg
                    .search(
                        &SearchOptions {
                            query: req_str(args, "query")?,
                            category: opt_str(args, "category").unwrap_or_default(),
                            indexers: str_vec(args, "indexers"),
                            prefer_resolution: opt_str(args, "prefer_resolution"),
                            prefer_source: opt_str(args, "prefer_source"),
                            prefer_codec: opt_str(args, "prefer_codec"),
                            freeleech_only: opt_bool(args, "freeleech_only").unwrap_or(false),
                            freeleech_bonus: true,
                            min_seeders: opt_i64(args, "min_seeders").unwrap_or(0).max(0) as u64,
                            limit: opt_usize(args, "limit").unwrap_or(15),
                            redact_secrets: true,
                            ..Default::default()
                        },
                        Some(self.mgr.search_cache()),
                    )
                    .await?;
                Ok(serde_json::to_value(resp)?)
            }
            "bit_manage_search_plugins" => {
                let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                match req_str(args, "action")?.to_ascii_lowercase().as_str() {
                    "list" => Ok(serde_json::to_value(b.list_search_plugins().await?)?),
                    "install" => {
                        b.install_search_plugins(&str_vec(args, "sources")).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "uninstall" => {
                        b.uninstall_search_plugins(&str_vec(args, "names")).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "enable" => {
                        b.enable_search_plugins(&str_vec(args, "names"), true)
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "disable" => {
                        b.enable_search_plugins(&str_vec(args, "names"), false)
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "update" => {
                        b.update_search_plugins().await?;
                        Ok(json!({ "ok": true }))
                    }
                    other => Err(BitError::invalid_input(format!(
                        "unknown search plugin action: {other}"
                    ))),
                }
            }
            "bit_manage_rss" => {
                let cfg = self.mgr.config();
                match req_str(args, "action")?.to_ascii_lowercase().as_str() {
                    "list" => {
                        let feeds: Vec<_> = cfg
                            .rss_feeds
                            .into_iter()
                            .map(|mut f| {
                                f.url = redact_url(&f.url);
                                f
                            })
                            .collect();
                        Ok(json!({ "feeds": feeds, "rules": cfg.rss_rules }))
                    }
                    "run_rules" => {
                        let dry = opt_bool(args, "dry_run").unwrap_or(true);
                        let mut rm = RssManager::new(
                            PathBuf::from(&cfg.daemon.state_dir).join("rss_history.json"),
                        );
                        let mgr = self.mgr.clone();
                        let res = rm
                            .run_rules(&cfg.rss_feeds, &cfg.rss_rules, dry, |rule, item| {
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
                            .await?;
                        Ok(serde_json::to_value(res)?)
                    }
                    "list_remote" => {
                        let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                        Ok(json!({
                            "feeds": b.list_remote_rss_feeds().await?,
                            "rules": b.list_remote_rss_rules().await?,
                        }))
                    }
                    "add_remote_feed" => {
                        let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                        b.add_remote_rss_feed(
                            &req_str(args, "feed_url")?,
                            &opt_str(args, "feed_path").unwrap_or_default(),
                        )
                        .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "remove_remote_item" => {
                        let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                        b.remove_remote_rss_item(&req_str(args, "feed_path")?)
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    "set_remote_rule" => {
                        let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                        let rule: RssRule = serde_json::from_value(
                            args.get("rule").cloned().unwrap_or_else(|| json!({})),
                        )?;
                        b.set_remote_rss_rule(&rule).await?;
                        Ok(json!({ "ok": true }))
                    }
                    "remove_remote_rule" => {
                        let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                        b.remove_remote_rss_rule(&req_str(args, "rule_name")?)
                            .await?;
                        Ok(json!({ "ok": true }))
                    }
                    other => Err(BitError::invalid_input(format!(
                        "unknown rss action: {other}"
                    ))),
                }
            }
            "bit_inspect_or_audit_meta" => {
                let target = req_str(args, "target")?;
                if target.to_ascii_lowercase().starts_with("magnet:?") {
                    return Ok(serde_json::to_value(torrentmeta::redact_meta(
                        torrentmeta::parse_magnet(&target)?,
                    ))?);
                }
                let p = Path::new(&target);
                if p.is_dir() {
                    Ok(serde_json::to_value(torrentmeta::audit_directory(p)?)?)
                } else if opt_bool(args, "audit").unwrap_or(true) {
                    Ok(serde_json::to_value(torrentmeta::audit_torrent_file(p)?)?)
                } else {
                    Ok(serde_json::to_value(torrentmeta::redact_meta(
                        torrentmeta::inspect_file(p)?,
                    ))?)
                }
            }
            "bit_create_torrent" => {
                let (raw, meta) = torrentmeta::create_torrent(&torrentmeta::CreateOptions {
                    input_path: req_str(args, "input_path")?,
                    trackers: str_vec(args, "trackers"),
                    private: opt_bool(args, "private").unwrap_or(false),
                    source: opt_str(args, "source"),
                    comment: opt_str(args, "comment"),
                    piece_length: opt_i64(args, "piece_length").unwrap_or(0).max(0) as u64,
                    ..Default::default()
                })?;
                let out_path = req_str(args, "output_path")?;
                if let Some(parent) = Path::new(&out_path).parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&out_path, raw)?;
                Ok(json!({
                    "output_path": out_path,
                    "meta": torrentmeta::redact_meta(meta),
                }))
            }
            "bit_plan_cross_seed" => Ok(serde_json::to_value(
                self.mgr
                    .plan_cross_seed(opt_str(args, "profile").as_deref())
                    .await?,
            )?),
            "bit_pt_whitelist" => Ok(serde_json::to_value(ptguard::lookup_client(
                &opt_str(args, "query").unwrap_or_default(),
            ))?),
            "bit_wait_progress" => {
                let b = self.mgr.backend(opt_str(args, "profile").as_deref())?;
                let hash = req_str(args, "hash")?;
                let target = opt_f64(args, "target_progress").unwrap_or(1.0);
                let timeout = opt_i64(args, "timeout_sec").unwrap_or(20).clamp(1, 60) as u64;
                let deadline = Instant::now() + Duration::from_secs(timeout);
                loop {
                    let t = b.get_torrent(&hash).await?;
                    if t.progress >= target || t.state == TorrentState::Error {
                        return Ok(
                            json!({ "reached": t.progress >= target, "torrent": t.compact() }),
                        );
                    }
                    if Instant::now() >= deadline {
                        return Ok(
                            json!({ "reached": false, "timed_out": true, "torrent": t.compact() }),
                        );
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
            "bit_manage_automation" => {
                let action = req_str(args, "action")?.to_ascii_lowercase();
                match action.as_str() {
                    "watch_scan" => Ok(serde_json::to_value(
                        self.mgr.scan_watch_folders(true).await,
                    )?),
                    "schedule_sync" => Ok(serde_json::to_value(
                        self.mgr.evaluate_bandwidth_schedule().await?,
                    )?),
                    "ratio_run" => {
                        let dry = opt_bool(args, "dry_run").unwrap_or(true);
                        Ok(serde_json::to_value(
                            self.mgr.evaluate_ratio_groups(dry).await?,
                        )?)
                    }
                    "blocklist_status" => Ok(serde_json::to_value(self.mgr.blocklist_status())?),
                    "blocklist_reload" => {
                        Ok(serde_json::to_value(self.mgr.reload_blocklist().await?)?)
                    }
                    "blocklist_check" => {
                        let ip = req_str(args, "ip")?;
                        Ok(json!({ "ip": ip, "blocked": self.mgr.check_blocklist_ip(&ip) }))
                    }
                    "apply_preset" => {
                        let preset = req_str(args, "preset")?;
                        let applied = self
                            .mgr
                            .apply_preset(opt_str(args, "profile").as_deref(), &preset)
                            .await?;
                        Ok(json!({ "ok": true, "preset": preset, "applied": applied }))
                    }
                    other => Err(BitError::invalid_input(format!(
                        "unknown automation action: {other}"
                    ))),
                }
            }
            other => Err(BitError::invalid_input(format!(
                "unknown MCP tool: {other}"
            ))),
        }
    }

    async fn read_resource(&self, uri: &str) -> Result<String> {
        let val = match uri {
            "torrent://status" => serde_json::to_value(self.mgr.doctor().await)?,
            "torrent://profiles" => {
                let cfg = self.mgr.config();
                json!({ "default_profile": cfg.default_profile, "profiles": cfg.profiles, "routing_rules": cfg.routing_rules })
            }
            "torrent://torrents" => {
                let (items, errs) = self
                    .mgr
                    .list_torrents(
                        Some("all"),
                        &ListFilter {
                            limit: Some(100),
                            ..Default::default()
                        },
                    )
                    .await?;
                let compact: Vec<_> = items.iter().map(|t| t.compact()).collect();
                json!({ "torrents": compact, "errors": errs })
            }
            "torrent://whitelist" => serde_json::to_value(ptguard::whitelist_database())?,
            _ => return Err(BitError::not_found("resource", uri)),
        };
        Ok(serde_json::to_string_pretty(&val)?)
    }
}

/// Runs MCP JSON-RPC 2.0 over newline-delimited stdin/stdout.
pub async fn serve_stdio(mgr: Arc<RouterManager>) -> Result<()> {
    let srv = McpServer::new(mgr);
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<JsonRpcRequest>(trimmed) {
            Ok(req) => srv.handle_request(req).await,
            Err(e) => Some(JsonRpcResponse {
                jsonrpc: "2.0".into(),
                id: None,
                result: None,
                error: Some(JsonRpcError {
                    code: -32700,
                    message: format!("parse error: {e}"),
                }),
            }),
        };
        if let Some(r) = resp {
            let mut line_out = serde_json::to_string(&r)?;
            line_out.push('\n');
            stdout.write_all(line_out.as_bytes()).await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

/// Returns an Axum Router exposing Streamable HTTP MCP at `/mcp`.
pub fn http_router(mgr: Arc<RouterManager>) -> Router {
    let srv = Arc::new(McpServer::new(mgr));
    Router::new()
        .route(
            "/mcp",
            post(handle_http_mcp)
                .get(|| async {
                    Json(json!({
                        "server": SERVER_NAME,
                        "version": SERVER_VERSION,
                        "protocol": PROTOCOL_VERSION_LATEST,
                        "endpoint": "/mcp"
                    }))
                })
                .delete(|| async { StatusCode::NO_CONTENT }),
        )
        .with_state(srv)
}

async fn handle_http_mcp(
    State(srv): State<Arc<McpServer>>,
    headers: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> impl IntoResponse {
    let mut resp_headers = HeaderMap::new();
    let sid = headers
        .get("Mcp-Session-Id")
        .and_then(|v| v.to_str().ok())
        .map(String::from)
        .unwrap_or_else(|| {
            let mut b = [0u8; 16];
            rand::fill(&mut b);
            hex::encode(b)
        });
    if let Ok(hv) = sid.parse() {
        resp_headers.insert("Mcp-Session-Id", hv);
    }
    match srv.handle_request(req).await {
        Some(r) => (
            StatusCode::OK,
            resp_headers,
            Json(serde_json::to_value(r).unwrap()),
        )
            .into_response(),
        None => (StatusCode::ACCEPTED, resp_headers).into_response(),
    }
}

fn tool_definitions() -> Value {
    json!([
        { "name": "bit_status", "description": "Get global transfer speeds, active counts, and profile health.", "inputSchema": { "type": "object", "properties": { "profile": { "type": "string" } } }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_profiles", "description": "List configured backends, 1:1 capabilities, PT whitelist flags, and routing rules.", "inputSchema": { "type": "object", "properties": { "ping": { "type": "boolean" } } }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_list_torrents", "description": "List torrents from one or all profiles with filters (state, category, tag, tracker), sorting, pagination, and compact mode.", "inputSchema": { "type": "object", "properties": { "profile": { "type": "string" }, "state": { "type": "string" }, "category": { "type": "string" }, "tag": { "type": "string" }, "tracker": { "type": "string" }, "query": { "type": "string" }, "sort": { "type": "string" }, "reverse": { "type": "boolean" }, "limit": { "type": "integer" }, "offset": { "type": "integer" }, "compact": { "type": "boolean" } } }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_inspect_torrent", "description": "Inspect one torrent plus optional properties, files, trackers, peers, pieces, webseeds, and stream_url.", "inputSchema": { "type": "object", "properties": { "hash": { "type": "string" }, "profile": { "type": "string" }, "include": { "type": "array", "items": { "type": "string" } } }, "required": ["hash"] }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_add_torrent", "description": "Add torrent from magnet, URL, local path, base64, or opaque search_result_id with smart PT/BD routing.", "inputSchema": { "type": "object", "properties": { "source": { "type": "string" }, "search_result_id": { "type": "string" }, "torrent_base64": { "type": "string" }, "profile": { "type": "string" }, "save_path": { "type": "string" }, "category": { "type": "string" }, "tags": { "type": "array", "items": { "type": "string" } }, "paused": { "type": "boolean" }, "sequential": { "type": "boolean" }, "first_last_prio": { "type": "boolean" }, "skip_checking": { "type": "boolean" }, "auto_tmm": { "type": "boolean" }, "content_layout": { "type": "string" }, "download_limit": { "type": "integer" }, "upload_limit": { "type": "integer" }, "ratio_limit": { "type": "number" }, "seeding_time_limit": { "type": "integer" }, "rename": { "type": "string" }, "allow_private_native": { "type": "boolean" } } } },
        { "name": "bit_control_torrents", "description": "Batch control: start, stop, recheck, reannounce, queue_top/up/down/bottom, set_flags.", "inputSchema": { "type": "object", "properties": { "action": { "type": "string" }, "hashes": { "type": "array", "items": { "type": "string" } }, "profile": { "type": "string" }, "sequential": { "type": "boolean" }, "first_last_prio": { "type": "boolean" }, "force_start": { "type": "boolean" }, "super_seeding": { "type": "boolean" }, "auto_tmm": { "type": "boolean" } }, "required": ["action", "hashes"] }, "annotations": { "idempotentHint": true } },
        { "name": "bit_remove_torrents", "description": "Remove torrents with dry_run H&R/protected-tag preview and confirm gate.", "inputSchema": { "type": "object", "properties": { "hashes": { "type": "array", "items": { "type": "string" } }, "profile": { "type": "string" }, "delete_files": { "type": "boolean" }, "dry_run": { "type": "boolean" }, "confirm": { "type": "boolean" } }, "required": ["hashes"] }, "annotations": { "destructiveHint": true } },
        { "name": "bit_manage_files", "description": "Manage files/paths: set_priority, move_location, set_download_path, rename_torrent, rename_file, rename_folder, export_torrent.", "inputSchema": { "type": "object", "properties": { "action": { "type": "string" }, "profile": { "type": "string" }, "hash": { "type": "string" }, "hashes": { "type": "array", "items": { "type": "string" } }, "file_indices": { "type": "array", "items": { "type": "integer" } }, "priority": { "type": "integer" }, "location": { "type": "string" }, "name": { "type": "string" }, "old_path": { "type": "string" }, "new_path": { "type": "string" }, "output_path": { "type": "string" } }, "required": ["action"] } },
        { "name": "bit_manage_taxonomy", "description": "Categories and tags CRUD & assignment.", "inputSchema": { "type": "object", "properties": { "action": { "type": "string" }, "profile": { "type": "string" }, "name": { "type": "string" }, "save_path": { "type": "string" }, "names": { "type": "array", "items": { "type": "string" } }, "tags": { "type": "array", "items": { "type": "string" } }, "hashes": { "type": "array", "items": { "type": "string" } } }, "required": ["action"] } },
        { "name": "bit_manage_limits_and_prefs", "description": "Global/torrent limits, alt-speed, trackers, add/ban peers, preferences, and logs.", "inputSchema": { "type": "object", "properties": { "action": { "type": "string" }, "profile": { "type": "string" }, "hash": { "type": "string" }, "hashes": { "type": "array", "items": { "type": "string" } }, "download_limit": { "type": "integer" }, "upload_limit": { "type": "integer" }, "ratio_limit": { "type": "number" }, "seeding_time_limit": { "type": "integer" }, "urls": { "type": "array", "items": { "type": "string" } }, "orig_url": { "type": "string" }, "new_url": { "type": "string" }, "peers": { "type": "array", "items": { "type": "string" } }, "preferences": { "type": "object" }, "limit": { "type": "integer" } }, "required": ["action"] } },
        { "name": "bit_search", "description": "Aggregated search across Prowlarr/Torznab/public/qB plugins with quality parsing, ranking, and secret-isolated search_result_id handles.", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" }, "category": { "type": "string" }, "indexers": { "type": "array", "items": { "type": "string" } }, "prefer_resolution": { "type": "string" }, "prefer_source": { "type": "string" }, "prefer_codec": { "type": "string" }, "freeleech_only": { "type": "boolean" }, "min_seeders": { "type": "integer" }, "limit": { "type": "integer" }, "include_qb_search": { "type": "boolean" } }, "required": ["query"] }, "annotations": { "readOnlyHint": true, "openWorldHint": true } },
        { "name": "bit_manage_search_plugins", "description": "Manage qBittorrent Python search plugins: list, install, uninstall, enable, disable, update.", "inputSchema": { "type": "object", "properties": { "action": { "type": "string" }, "profile": { "type": "string" }, "sources": { "type": "array", "items": { "type": "string" } }, "names": { "type": "array", "items": { "type": "string" } } }, "required": ["action"] } },
        { "name": "bit_manage_rss", "description": "Manage local and remote qBittorrent RSS feeds and auto-download rules (supports dry_run).", "inputSchema": { "type": "object", "properties": { "action": { "type": "string" }, "profile": { "type": "string" }, "feed_url": { "type": "string" }, "feed_path": { "type": "string" }, "rule_name": { "type": "string" }, "rule": { "type": "object" }, "dry_run": { "type": "boolean" } }, "required": ["action"] } },
        { "name": "bit_inspect_or_audit_meta", "description": "Inspect .torrent/magnet metadata or run PT/BD compliance audit on a .torrent or release directory.", "inputSchema": { "type": "object", "properties": { "target": { "type": "string" }, "audit": { "type": "boolean" } }, "required": ["target"] }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_create_torrent", "description": "Create PT/BD-compliant .torrent with automatic piece-size ladder and junk stripping.", "inputSchema": { "type": "object", "properties": { "input_path": { "type": "string" }, "output_path": { "type": "string" }, "trackers": { "type": "array", "items": { "type": "string" } }, "private": { "type": "boolean" }, "source": { "type": "string" }, "comment": { "type": "string" }, "piece_length": { "type": "integer" } }, "required": ["input_path", "output_path"] } },
        { "name": "bit_plan_cross_seed", "description": "Plan safe hardlink cross-seeding across completed torrents.", "inputSchema": { "type": "object", "properties": { "profile": { "type": "string" } } }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_pt_whitelist", "description": "Query the curated PT/BD client compliance reference database.", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" } } }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_wait_progress", "description": "Wait efficiently for a torrent to reach target_progress up to timeout_sec (max 60s).", "inputSchema": { "type": "object", "properties": { "hash": { "type": "string" }, "profile": { "type": "string" }, "target_progress": { "type": "number" }, "timeout_sec": { "type": "integer" } }, "required": ["hash"] }, "annotations": { "readOnlyHint": true } },
        { "name": "bit_manage_automation", "description": "Trigger or inspect multi-client automation: watch_scan, schedule_sync, ratio_run (supports dry_run), blocklist_status, blocklist_reload, blocklist_check, apply_preset (balanced/seedbox_racing/nas_archival/public_streaming).", "inputSchema": { "type": "object", "properties": { "action": { "type": "string" }, "profile": { "type": "string" }, "dry_run": { "type": "boolean" }, "ip": { "type": "string" }, "preset": { "type": "string" } }, "required": ["action"] } }
    ])
}

fn resource_definitions() -> Value {
    json!([
        { "uri": "torrent://status", "name": "Global Transfer Status", "mimeType": "application/json" },
        { "uri": "torrent://profiles", "name": "Configured Profiles & Routing", "mimeType": "application/json" },
        { "uri": "torrent://torrents", "name": "Active Torrents Summary", "mimeType": "application/json" },
        { "uri": "torrent://whitelist", "name": "PT Client Whitelist Reference", "mimeType": "application/json" }
    ])
}

fn prompt_definitions() -> Value {
    json!([
        { "name": "find-and-download", "description": "Search indexers, rank quality/freeleech/seeders, and enqueue safely via search_result_id.", "arguments": [{ "name": "query", "required": true }, { "name": "prefer_quality", "required": false }] },
        { "name": "audit-pt-release", "description": "Audit a .torrent file or BDMV release directory against PT/BD rules.", "arguments": [{ "name": "path", "required": true }] },
        { "name": "triage-stalled-torrents", "description": "Diagnose stalled or errored torrents across all profiles." },
        { "name": "safe-ratio-cleanup", "description": "Preview safe cleanup candidates while protecting H&R and permanent seeding tasks." }
    ])
}

fn render_prompt(name: &str, args: &Value) -> Result<(&'static str, Value)> {
    let (desc, text) = match name {
        "find-and-download" => (
            "Search and download optimal release",
            format!(
                "Use bit_search for {:?} (prefer: {:?}), summarize top 5 ranked hits with resolution/source/HDR/audio/size/seeders/freeleech, and enqueue the chosen hit via bit_add_torrent(search_result_id=...).",
                opt_str(args, "query").unwrap_or_default(),
                opt_str(args, "prefer_quality").unwrap_or_default()
            ),
        ),
        "audit-pt-release" => (
            "Audit PT/BD release compliance",
            format!(
                "Run bit_inspect_or_audit_meta on {:?} and report all PT/BD compliance checks (private flag, piece size, BDMV/CERTIFICATE integrity, junk files).",
                opt_str(args, "path").unwrap_or_default()
            ),
        ),
        "triage-stalled-torrents" => (
            "Triage stalled or errored torrents",
            "Call bit_list_torrents(profile='all'), inspect stalled/errored tasks with bit_inspect_torrent(include=['trackers','peers']), and recommend targeted fixes.".into(),
        ),
        "safe-ratio-cleanup" => (
            "Safe ratio cleanup",
            "List completed torrents, protect H&R/keep-tagged items, and preview deletions via bit_remove_torrents(dry_run=true) before asking for confirmation.".into(),
        ),
        _ => return Err(BitError::not_found("prompt", name)),
    };
    Ok((
        desc,
        json!([{ "role": "user", "content": { "type": "text", "text": text } }]),
    ))
}

fn opt_str(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
fn req_str(v: &Value, k: &str) -> Result<String> {
    opt_str(v, k).ok_or_else(|| BitError::invalid_input(format!("missing required parameter {k}")))
}
fn opt_bool(v: &Value, k: &str) -> Option<bool> {
    v.get(k).and_then(|x| x.as_bool())
}
fn opt_i64(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(|x| x.as_i64())
}
fn opt_usize(v: &Value, k: &str) -> Option<usize> {
    v.get(k).and_then(|x| x.as_u64()).map(|n| n as usize)
}
fn opt_f64(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64())
}
fn str_vec(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(|t| t.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}
fn usize_vec(v: &Value, k: &str) -> Vec<usize> {
    v.get(k)
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|n| n.as_u64().map(|u| u as usize))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bit_core::config::Config;

    #[tokio::test]
    async fn handles_initialize_tools_list_and_whitelist_call() {
        let mgr = Arc::new(RouterManager::new(Config::default()));
        let srv = McpServer::new(mgr);

        let init = srv
            .handle_request(JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "initialize".into(),
                params: json!({ "protocolVersion": "2025-03-26" }),
            })
            .await
            .unwrap();
        assert!(init.error.is_none());

        let tools = srv
            .handle_request(JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(2)),
                method: "tools/list".into(),
                params: json!({}),
            })
            .await
            .unwrap();
        assert_eq!(tools.result.unwrap()["tools"].as_array().unwrap().len(), 19);

        let call = srv
            .handle_request(JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(3)),
                method: "tools/call".into(),
                params: json!({ "name": "bit_pt_whitelist", "arguments": { "query": "qbittorrent" } }),
            })
            .await
            .unwrap();
        assert_eq!(call.result.unwrap()["isError"], json!(false));
    }
}
