mod commands;
mod output;

use bit_core::config::Config;
use bit_core::ptguard;
use bit_core::redact::redact_url;
use bit_core::torrentmeta;
use bit_core::{
    AddOptions, BitError, FilePriority, FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter,
    PreferencesMap, QueueAction, Result, TorrentState,
};
use bit_discover::rss::RssManager;
use bit_discover::search::{SearchAggregator, SearchOptions};
use bit_engine::{NativeEngine, NativeEngineConfig};
use bit_router::RouterManager;
use bit_server::{AppState, build_router};
use clap::Parser;
use commands::*;
use output::{
    OutputOpts, emit_error, emit_value, fmt_bytes, fmt_eta, fmt_speed, short_hash, truncate,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let out = OutputOpts {
        json: cli.json,
        jsonl: cli.jsonl,
        fields: cli.fields.clone(),
        compact: cli.compact,
        quiet: cli.quiet,
    };

    if let Err(err) = run(cli, &out).await {
        emit_error(&out, &err);
        std::process::exit(err.exit_code());
    }
}

async fn run(cli: Cli, out: &OutputOpts) -> Result<()> {
    match cli.command {
        Commands::Version => {
            let info = json!({
                "name": "bit",
                "version": env!("CARGO_PKG_VERSION"),
                "engine": "rust/librqbit",
                "web_ui": "embedded (react+tailwind)",
                "mcp_protocol": bit_mcp::PROTOCOL_VERSION_LATEST,
            });
            if out.structured() {
                emit_value(out, &info)?;
            } else {
                println!(
                    "bit {} (Rust + librqbit + embedded Web UI + MCP {})",
                    env!("CARGO_PKG_VERSION"),
                    bit_mcp::PROTOCOL_VERSION_LATEST
                );
            }
            return Ok(());
        }
        Commands::Whitelist(args) => {
            let entries = ptguard::lookup_client(args.query.as_deref().unwrap_or(""));
            if out.structured() {
                emit_value(out, &entries)?;
            } else {
                println!(
                    "{:<34} {:<12} {:<24} RECOMMENDED FOR",
                    "CLIENT", "TIER", "PEER_ID"
                );
                for e in entries {
                    println!(
                        "{:<34} {:<12} {:<24} {}",
                        truncate(&e.client, 34),
                        e.tier,
                        truncate(&e.peer_id_prefix, 24),
                        truncate(&e.recommended_for, 54)
                    );
                }
            }
            return Ok(());
        }
        Commands::Meta(args) => return handle_meta(args, out),
        Commands::Config(args) => return handle_config(args, cli.config.as_deref(), out),
        _ => {}
    }

    let cfg = Config::load(cli.config.as_deref())?;
    let mgr = Arc::new(RouterManager::new(cfg.clone()));
    let prof = cli.profile.as_deref();

    match cli.command {
        Commands::Serve(args) => handle_serve(cfg, cli.config, args).await,
        Commands::Mcp(args) => handle_mcp(mgr, args).await,
        Commands::Status => {
            let profiles = mgr.doctor().await;
            let (mut dl, mut up, mut active, mut total) = (0u64, 0u64, 0usize, 0usize);
            for p in &profiles {
                if let Some(s) = &p.stats {
                    dl += s.download_speed;
                    up += s.upload_speed;
                    active += s.active_torrents;
                    total += s.total_torrents;
                }
            }
            if out.structured() {
                emit_value(
                    out,
                    &json!({
                        "total_download_speed": dl,
                        "total_upload_speed": up,
                        "active_torrents": active,
                        "total_torrents": total,
                        "profiles": profiles,
                    }),
                )?;
            } else {
                println!(
                    "Global: ↓ {}  ↑ {}  Active: {} / {}",
                    fmt_speed(dl),
                    fmt_speed(up),
                    active,
                    total
                );
                println!(
                    "{:<16} {:<13} {:<8} {:<10} {:<14} DETAIL",
                    "PROFILE", "KIND", "PT_OK", "STATUS", "VERSION"
                );
                for p in profiles {
                    let status = if p.reachable { "online" } else { "offline" };
                    let detail = if p.reachable {
                        p.stats
                            .as_ref()
                            .map(|s| {
                                format!(
                                    "↓{} ↑{} ({} tasks)",
                                    fmt_speed(s.download_speed),
                                    fmt_speed(s.upload_speed),
                                    s.total_torrents
                                )
                            })
                            .unwrap_or_default()
                    } else {
                        truncate(&p.error, 48)
                    };
                    println!(
                        "{:<16} {:<13} {:<8} {:<10} {:<14} {}",
                        p.name,
                        p.kind,
                        if p.pt_whitelisted { "yes" } else { "no" },
                        status,
                        truncate(&p.version, 14),
                        detail
                    );
                }
            }
            Ok(())
        }
        Commands::Profiles => {
            let cfg = mgr.config();
            if out.structured() {
                emit_value(out, &cfg.profiles)?;
            } else {
                println!(
                    "{:<16} {:<13} {:<8} {:<8} URL / SAVE PATH",
                    "PROFILE", "KIND", "DEFAULT", "PT_OK"
                );
                for (name, p) in &cfg.profiles {
                    println!(
                        "{:<16} {:<13} {:<8} {:<8} {}",
                        name,
                        p.kind,
                        if name == &cfg.default_profile {
                            "*"
                        } else {
                            ""
                        },
                        if p.is_pt_whitelisted() { "yes" } else { "no" },
                        if !p.url.is_empty() {
                            redact_url(&p.url)
                        } else {
                            p.save_path.clone()
                        }
                    );
                }
            }
            Ok(())
        }
        Commands::Doctor => {
            let report = mgr.doctor().await;
            if out.structured() {
                emit_value(out, &report)?;
            } else {
                for p in report {
                    println!(
                        "[{}] {} ({}) pt_whitelisted={} reachable={} version={}",
                        if p.reachable { "OK" } else { "ERR" },
                        p.name,
                        p.kind,
                        p.pt_whitelisted,
                        p.reachable,
                        p.version
                    );
                    if !p.error.is_empty() {
                        println!("  error: {}", p.error);
                    }
                    println!(
                        "  caps: tags={} cats={} pieces={} peers={} stream={} rss={} search_plugins={}",
                        p.capabilities.tags,
                        p.capabilities.categories,
                        p.capabilities.piece_states,
                        p.capabilities.peers_inspect,
                        p.capabilities.native_streaming,
                        p.capabilities.rss,
                        p.capabilities.search_plugins
                    );
                }
            }
            Ok(())
        }
        Commands::Ls(args) => {
            let (items, errs) = mgr
                .list_torrents(
                    prof,
                    &ListFilter {
                        state: args.state,
                        category: args.category,
                        tag: args.tag,
                        tracker: args.tracker,
                        query: args.query,
                        sort: args.sort,
                        reverse: args.reverse,
                        limit: args.limit,
                        offset: args.offset,
                        ..Default::default()
                    },
                )
                .await?;
            if out.structured() {
                if out.compact {
                    let compact: Vec<_> = items.iter().map(|t| t.compact()).collect();
                    emit_value(out, &json!({ "torrents": compact, "errors": errs }))?;
                } else {
                    emit_value(out, &json!({ "torrents": items, "errors": errs }))?;
                }
            } else if out.quiet {
                for t in items {
                    println!("{}", t.hash);
                }
            } else {
                println!(
                    "{:<11} {:<11} {:<12} {:>6} {:>10} {:>10} {:>10} {:>5} {:>7} NAME",
                    "HASH", "PROFILE", "STATE", "PROG", "SIZE", "↓SPEED", "↑SPEED", "RATIO", "ETA"
                );
                for t in &items {
                    println!(
                        "{:<11} {:<11} {:<12} {:>5.1}% {:>10} {:>10} {:>10} {:>5.2} {:>7} {}",
                        short_hash(&t.hash),
                        truncate(&t.profile, 11),
                        t.state,
                        t.progress * 100.0,
                        fmt_bytes(t.size),
                        fmt_speed(t.download_speed),
                        fmt_speed(t.upload_speed),
                        t.ratio,
                        fmt_eta(t.eta),
                        truncate(&t.name, 48)
                    );
                }
                if items.is_empty() {
                    println!("(no torrents)");
                }
                for (k, v) in errs {
                    eprintln!("warning [{k}]: {v}");
                }
            }
            Ok(())
        }
        Commands::Get(args) => {
            let b = mgr.backend(prof)?;
            let t = b.get_torrent(&args.hash).await?;
            let incs: Vec<String> = args
                .include
                .split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            let want = |k: &str| incs.iter().any(|x| x == k || x == "all");
            let mut payload = json!({ "torrent": t });
            if want("properties")
                && let Ok(v) = b.get_properties(&t.hash).await
            {
                payload["properties"] = serde_json::to_value(v)?;
            }
            if want("files")
                && let Ok(v) = b.get_files(&t.hash).await
            {
                payload["files"] = serde_json::to_value(v)?;
            }
            if want("trackers")
                && let Ok(v) = b.get_trackers(&t.hash).await
            {
                payload["trackers"] = serde_json::to_value(v)?;
            }
            if want("peers")
                && let Ok(v) = b.get_peers(&t.hash).await
            {
                payload["peers"] = serde_json::to_value(v)?;
            }
            if want("pieces")
                && let Ok(ps) = b.get_piece_states(&t.hash).await
            {
                let complete = ps.iter().filter(|&&s| s == 2).count();
                let dl = ps.iter().filter(|&&s| s == 1).count();
                payload["pieces"] = json!({
                    "total": ps.len(),
                    "complete": complete,
                    "downloading": dl,
                    "missing": ps.len().saturating_sub(complete + dl),
                });
            }
            if want("webseeds")
                && let Ok(v) = b.get_webseeds(&t.hash).await
            {
                payload["webseeds"] = serde_json::to_value(v)?;
            }
            if out.structured() {
                emit_value(out, &payload)?;
            } else {
                println!("Name:     {}", t.name);
                println!("Hash:     {}", t.hash);
                println!("Profile:  {} ({})", t.profile, t.backend_kind);
                println!(
                    "State:    {}  Progress: {:.1}%  Size: {}  Ratio: {:.2}",
                    t.state,
                    t.progress * 100.0,
                    fmt_bytes(t.size),
                    t.ratio
                );
                println!(
                    "Speed:    ↓ {}  ↑ {}  ETA: {}  Private: {}",
                    fmt_speed(t.download_speed),
                    fmt_speed(t.upload_speed),
                    fmt_eta(t.eta),
                    t.private
                );
                println!("SavePath: {}", t.save_path);
                if let Some(files) = payload.get("files").and_then(|v| v.as_array()) {
                    println!("Files ({}):", files.len());
                    for f in files.iter().take(20) {
                        println!(
                            "  [{}] {} ({}, {:.1}%)",
                            f["index"],
                            f["name"].as_str().unwrap_or(""),
                            fmt_bytes(f["size"].as_u64().unwrap_or(0)),
                            f["progress"].as_f64().unwrap_or(0.0) * 100.0
                        );
                    }
                }
                if let Some(trackers) = payload.get("trackers").and_then(|v| v.as_array()) {
                    println!("Trackers ({}):", trackers.len());
                    for tr in trackers {
                        println!(
                            "  [{}] {} ({})",
                            tr["status"].as_str().unwrap_or(""),
                            tr["url"].as_str().unwrap_or(""),
                            tr["message"].as_str().unwrap_or("")
                        );
                    }
                }
            }
            Ok(())
        }
        Commands::Add(args) => {
            let tags = args
                .tags
                .map(|s| {
                    s.split(',')
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let res = mgr
                .add_torrent_smart(
                    prof,
                    AddOptions {
                        source: Some(args.source),
                        save_path: args.save_path,
                        download_path: args.download_path,
                        category: args.category,
                        tags,
                        paused: args.paused,
                        sequential: args.sequential,
                        first_last_piece_prio: args.first_last,
                        skip_checking: args.skip_checking,
                        auto_tmm: args.auto_tmm,
                        content_layout: args.content_layout,
                        download_limit: args.dl_limit,
                        upload_limit: args.up_limit,
                        ratio_limit: args.ratio_limit,
                        seeding_time_limit: args.seeding_time_limit,
                        rename: args.rename,
                        allow_private_native: args.allow_private_native,
                        ..Default::default()
                    },
                )
                .await?;
            if out.structured() {
                emit_value(out, &res)?;
            } else if out.quiet {
                println!("{}", res.hash);
            } else {
                println!(
                    "Added {} [{}] -> {} ({}, routed_by={})",
                    if res.name.is_empty() {
                        &res.hash
                    } else {
                        &res.name
                    },
                    short_hash(&res.hash),
                    res.profile,
                    res.backend_kind,
                    res.routed_by
                );
                for w in res.warnings {
                    eprintln!("warning: {w}");
                }
            }
            Ok(())
        }
        Commands::Start(args) => {
            mgr.backend(prof)?.start_torrents(&args.hashes).await?;
            emit_ok(out, "started", &args.hashes)
        }
        Commands::Stop(args) => {
            mgr.backend(prof)?.stop_torrents(&args.hashes).await?;
            emit_ok(out, "stopped", &args.hashes)
        }
        Commands::Recheck(args) => {
            mgr.backend(prof)?.recheck_torrents(&args.hashes).await?;
            emit_ok(out, "recheck_queued", &args.hashes)
        }
        Commands::Reannounce(args) => {
            mgr.backend(prof)?.reannounce_torrents(&args.hashes).await?;
            emit_ok(out, "reannounced", &args.hashes)
        }
        Commands::Rm(args) => {
            let preview = mgr
                .preview_delete(prof, &args.hashes, args.delete_files)
                .await?;
            if args.dry_run {
                if out.structured() {
                    emit_value(out, &json!({ "dry_run": true, "preview": preview }))?;
                } else {
                    println!(
                        "Dry-run delete ({} targets, delete_files={}):",
                        preview.targets.len(),
                        preview.delete_files
                    );
                    for t in &preview.targets {
                        println!(
                            "  - {} [{}] ({})",
                            t.name,
                            short_hash(&t.hash),
                            fmt_bytes(t.size)
                        );
                    }
                    for p in &preview.protected {
                        eprintln!("PROTECTED: {p}");
                    }
                    for w in &preview.warnings {
                        eprintln!("WARNING: {w}");
                    }
                }
                return Ok(());
            }
            let needs_confirm = (args.delete_files && mgr.config().safety.require_delete_confirm)
                || !preview.protected.is_empty();
            if needs_confirm && !args.confirm {
                return Err(BitError::confirmation_required("rm")
                    .with_details(serde_json::to_value(&preview)?));
            }
            mgr.backend(prof)?
                .remove_torrents(&args.hashes, args.delete_files)
                .await?;
            emit_ok(out, "removed", &args.hashes)
        }
        Commands::Watch(args) => {
            let b = mgr.backend(prof)?;
            let start = Instant::now();
            loop {
                let t = b.get_torrent(&args.hash).await?;
                if out.jsonl {
                    println!("{}", serde_json::to_string(&t.compact())?);
                } else if !out.structured() {
                    println!(
                        "[{}] {:.1}%  ↓ {}  ↑ {}  ETA {}  {}",
                        t.state,
                        t.progress * 100.0,
                        fmt_speed(t.download_speed),
                        fmt_speed(t.upload_speed),
                        fmt_eta(t.eta),
                        truncate(&t.name, 44)
                    );
                }
                if t.progress >= args.target || t.state == TorrentState::Error {
                    if out.json && !out.jsonl {
                        emit_value(
                            out,
                            &json!({ "reached": t.progress >= args.target, "torrent": t }),
                        )?;
                    }
                    return Ok(());
                }
                if args.timeout > 0 && start.elapsed() >= Duration::from_secs(args.timeout) {
                    if out.json && !out.jsonl {
                        emit_value(
                            out,
                            &json!({ "reached": false, "timed_out": true, "torrent": t }),
                        )?;
                    }
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_secs(args.interval.max(1))).await;
            }
        }
        Commands::Find(args) => {
            let mut remotes = Vec::new();
            if args.include_qb {
                for p in mgr.profile_names() {
                    if let Ok(b) = mgr.backend(Some(&p))
                        && b.capabilities().search_plugins
                    {
                        remotes.push(b);
                    }
                }
            }
            let indexers = args
                .indexers
                .map(|s| {
                    s.split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let agg = SearchAggregator::new(mgr.config().indexers, remotes);
            let res = agg
                .search(
                    &SearchOptions {
                        query: args.query,
                        category: args.category,
                        indexers,
                        prefer_resolution: args.prefer_resolution,
                        prefer_source: args.prefer_source,
                        prefer_codec: args.prefer_codec,
                        freeleech_only: args.freeleech,
                        freeleech_bonus: true,
                        min_seeders: args.min_seeders,
                        limit: args.limit,
                        redact_secrets: true,
                        ..Default::default()
                    },
                    Some(mgr.search_cache()),
                )
                .await?;
            if out.structured() {
                emit_value(out, &res)?;
            } else {
                println!(
                    "{:<12} {:>6} {:>9} {:>5} {:>5} {:<16} TITLE",
                    "INDEXER", "SCORE", "SIZE", "SEED", "LEECH", "QUALITY"
                );
                for r in &res.results {
                    let qual = r
                        .release
                        .as_ref()
                        .map(|p| {
                            let hdr = p.hdr.join("/");
                            [p.resolution.as_str(), p.source.as_str(), hdr.as_str()]
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_default();
                    let fl = if r.freeleech { "[FL] " } else { "" };
                    println!(
                        "{:<12} {:>6.1} {:>9} {:>5} {:>5} {:<16} {}{}",
                        truncate(&r.indexer, 12),
                        r.score,
                        fmt_bytes(r.size),
                        r.seeders,
                        r.leechers,
                        truncate(&qual, 16),
                        fl,
                        truncate(&r.title, 56)
                    );
                }
                if res.results.is_empty() {
                    println!("(no results)");
                }
                for (k, v) in res.errors {
                    eprintln!("indexer warning [{k}]: {v}");
                }
            }
            Ok(())
        }
        Commands::Files(args) => {
            let files = mgr.backend(prof)?.get_files(&args.hash).await?;
            if out.structured() {
                emit_value(out, &files)?;
            } else {
                println!(
                    "{:<5} {:>6} {:>10} {:<8} PATH",
                    "IDX", "PROG", "SIZE", "PRIO"
                );
                for f in files {
                    println!(
                        "{:<5} {:>5.1}% {:>10} {:<8} {}",
                        f.index,
                        f.progress * 100.0,
                        fmt_bytes(f.size),
                        format!("{:?}", f.priority),
                        f.path
                    );
                }
            }
            Ok(())
        }
        Commands::FilePrio(args) => {
            let idx: Vec<usize> = args
                .indices
                .split(',')
                .filter_map(|s| s.trim().parse().ok())
                .collect();
            let prio = parse_file_prio(&args.priority)?;
            mgr.backend(prof)?
                .set_file_priority(&args.hash, &idx, prio)
                .await?;
            emit_ok(out, "file_priority_updated", &idx)
        }
        Commands::Trackers(args) => {
            let b = mgr.backend(prof)?;
            match args.action {
                TrackerCmd::List { hash } => {
                    let list = b.get_trackers(&hash).await?;
                    if out.structured() {
                        emit_value(out, &list)?;
                    } else {
                        for tr in list {
                            println!(
                                "[{}] tier={} {} ({})",
                                tr.status, tr.tier, tr.url, tr.message
                            );
                        }
                    }
                    Ok(())
                }
                TrackerCmd::Add { hash, urls } => {
                    b.add_trackers(&hash, &urls).await?;
                    emit_ok(out, "trackers_added", &urls)
                }
                TrackerCmd::Edit {
                    hash,
                    orig_url,
                    new_url,
                } => {
                    b.edit_tracker(&hash, &orig_url, &new_url).await?;
                    emit_ok(out, "tracker_edited", &hash)
                }
                TrackerCmd::Remove { hash, urls } => {
                    b.remove_trackers(&hash, &urls).await?;
                    emit_ok(out, "trackers_removed", &urls)
                }
            }
        }
        Commands::Peers(args) => {
            let b = mgr.backend(prof)?;
            match args.action {
                PeerCmd::List { hash } => {
                    let peers = b.get_peers(&hash).await?;
                    if out.structured() {
                        emit_value(out, &peers)?;
                    } else {
                        println!(
                            "{:<22} {:>6} {:>10} {:>10} CLIENT",
                            "ADDRESS", "PROG", "↓SPEED", "↑SPEED"
                        );
                        for p in peers {
                            println!(
                                "{:<22} {:>5.1}% {:>10} {:>10} {}",
                                format!("{}:{}", p.address, p.port),
                                p.progress * 100.0,
                                fmt_speed(p.download_speed),
                                fmt_speed(p.upload_speed),
                                p.client
                            );
                        }
                    }
                    Ok(())
                }
                PeerCmd::Add { hash, peers } => {
                    b.add_peers(&[hash], &peers).await?;
                    emit_ok(out, "peers_added", &peers)
                }
                PeerCmd::Ban { peers } => {
                    b.ban_peers(&peers).await?;
                    emit_ok(out, "peers_banned", &peers)
                }
            }
        }
        Commands::Pieces(args) => {
            let b = mgr.backend(prof)?;
            if args.hashes {
                let h = b.get_piece_hashes(&args.hash).await?;
                if out.structured() {
                    emit_value(out, &h)?;
                } else {
                    for (i, x) in h.iter().enumerate() {
                        println!("{i}: {x}");
                    }
                }
            } else {
                let ps = b.get_piece_states(&args.hash).await?;
                let done = ps.iter().filter(|&&s| s == 2).count();
                let dl = ps.iter().filter(|&&s| s == 1).count();
                let miss = ps.len().saturating_sub(done + dl);
                if out.structured() {
                    emit_value(
                        out,
                        &json!({ "total": ps.len(), "complete": done, "downloading": dl, "missing": miss, "states": ps }),
                    )?;
                } else {
                    println!(
                        "Pieces: total={} complete={} downloading={} missing={}",
                        ps.len(),
                        done,
                        dl,
                        miss
                    );
                    let bar: String = ps
                        .iter()
                        .take(120)
                        .map(|&s| match s {
                            2 => '#',
                            1 => '+',
                            _ => '.',
                        })
                        .collect();
                    println!("[{bar}]");
                }
            }
            Ok(())
        }
        Commands::Webseeds(args) => {
            let ws = mgr.backend(prof)?.get_webseeds(&args.hash).await?;
            if out.structured() {
                emit_value(out, &ws)?;
            } else {
                for w in ws {
                    println!("{}", w.url);
                }
            }
            Ok(())
        }
        Commands::Export(args) => {
            let raw = mgr.backend(prof)?.export_torrent(&args.hash).await?;
            if let Some(parent) = args.output.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&args.output, &raw)?;
            emit_ok(
                out,
                "exported",
                &json!({ "path": args.output, "bytes": raw.len() }),
            )
        }
        Commands::Stream(args) => {
            let url = mgr
                .backend(prof)?
                .stream_url(&args.hash, args.file_index)
                .await?;
            if out.structured() {
                emit_value(out, &json!({ "stream_url": url }))?;
            } else {
                println!("{url}");
            }
            Ok(())
        }
        Commands::Move(args) => {
            mgr.backend(prof)?
                .set_location(&args.hashes, &args.location)
                .await?;
            emit_ok(out, "moved", &args.location)
        }
        Commands::Rename(args) => {
            mgr.backend(prof)?
                .rename_torrent(&args.hash, &args.name)
                .await?;
            emit_ok(out, "renamed", &args.name)
        }
        Commands::RenameFile(args) => {
            mgr.backend(prof)?
                .rename_file(&args.hash, &args.old_path, &args.new_path)
                .await?;
            emit_ok(out, "file_renamed", &args.new_path)
        }
        Commands::RenameFolder(args) => {
            mgr.backend(prof)?
                .rename_folder(&args.hash, &args.old_path, &args.new_path)
                .await?;
            emit_ok(out, "folder_renamed", &args.new_path)
        }
        Commands::Queue(args) => {
            let qa = match args.action.to_ascii_lowercase().as_str() {
                "top" => QueueAction::Top,
                "up" | "increase" => QueueAction::Up,
                "down" | "decrease" => QueueAction::Down,
                "bottom" => QueueAction::Bottom,
                other => {
                    return Err(BitError::invalid_input(format!(
                        "invalid queue action: {other}"
                    )));
                }
            };
            mgr.backend(prof)?
                .set_queue_priority(&args.hashes, qa)
                .await?;
            emit_ok(out, "queue_updated", &args.action)
        }
        Commands::Limit(args) => {
            mgr.backend(prof)?
                .set_torrent_limits(
                    &args.hashes,
                    &LimitOptions {
                        download_limit: args.dl,
                        upload_limit: args.up,
                        ratio_limit: args.ratio,
                        seeding_time_limit: args.seeding_time,
                        inactive_seeding_time_limit: args.inactive_seeding_time,
                    },
                )
                .await?;
            emit_ok(out, "limits_updated", &args.hashes)
        }
        Commands::Toggle(args) => {
            mgr.backend(prof)?
                .set_torrent_flags(
                    &args.hashes,
                    &FlagOptions {
                        sequential: args.sequential,
                        first_last_prio: args.first_last,
                        auto_tmm: args.auto_tmm,
                        super_seeding: args.super_seeding,
                        force_start: args.force_start,
                    },
                )
                .await?;
            emit_ok(out, "flags_updated", &args.hashes)
        }
        Commands::Cat(args) => {
            let b = mgr.backend(prof)?;
            match args.action {
                CatCmd::List => {
                    let cats = b.list_categories().await?;
                    if out.structured() {
                        emit_value(out, &cats)?;
                    } else {
                        for c in cats {
                            println!("{:<20} {}", c.name, c.save_path);
                        }
                    }
                    Ok(())
                }
                CatCmd::Create { name, save_path } => {
                    b.create_category(&name, &save_path).await?;
                    emit_ok(out, "category_created", &name)
                }
                CatCmd::Edit { name, save_path } => {
                    b.edit_category(&name, &save_path).await?;
                    emit_ok(out, "category_edited", &name)
                }
                CatCmd::Remove { names } => {
                    b.remove_categories(&names).await?;
                    emit_ok(out, "categories_removed", &names)
                }
                CatCmd::Set { category, hashes } => {
                    b.set_category(&hashes, &category).await?;
                    emit_ok(out, "category_set", &category)
                }
            }
        }
        Commands::Tag(args) => {
            let b = mgr.backend(prof)?;
            match args.action {
                TagCmd::List => {
                    let tags = b.list_tags().await?;
                    if out.structured() {
                        emit_value(out, &tags)?;
                    } else {
                        for t in tags {
                            println!("{t}");
                        }
                    }
                    Ok(())
                }
                TagCmd::Create { tags } => {
                    b.create_tags(&tags).await?;
                    emit_ok(out, "tags_created", &tags)
                }
                TagCmd::Delete { tags } => {
                    b.delete_tags(&tags).await?;
                    emit_ok(out, "tags_deleted", &tags)
                }
                TagCmd::Add { tag, hashes } => {
                    b.add_tags(&hashes, std::slice::from_ref(&tag)).await?;
                    emit_ok(out, "tag_added", &tag)
                }
                TagCmd::Remove { tag, hashes } => {
                    b.remove_tags(&hashes, std::slice::from_ref(&tag)).await?;
                    emit_ok(out, "tag_removed", &tag)
                }
            }
        }
        Commands::Speed(args) => {
            let b = mgr.backend(prof)?;
            match args.action {
                SpeedCmd::Set { dl, up } => {
                    b.set_global_limits(&GlobalLimitOptions {
                        download_limit: dl,
                        upload_limit: up,
                    })
                    .await?;
                    emit_ok(out, "global_limits_updated", &json!({ "dl": dl, "up": up }))
                }
                SpeedCmd::AltToggle => {
                    let enabled = b.toggle_alt_speed().await?;
                    if out.structured() {
                        emit_value(out, &json!({ "alt_speed_enabled": enabled }))?;
                    } else {
                        println!(
                            "Alternative speed mode: {}",
                            if enabled { "ON" } else { "OFF" }
                        );
                    }
                    Ok(())
                }
            }
        }
        Commands::Prefs(args) => {
            let b = mgr.backend(prof)?;
            match args.action {
                PrefsCmd::Get => {
                    let p = b.get_preferences().await?;
                    emit_value(out, &p)
                }
                PrefsCmd::Set {
                    json_patch,
                    confirm,
                } => {
                    if !confirm {
                        return Err(BitError::confirmation_required("prefs set"));
                    }
                    let patch: PreferencesMap = serde_json::from_str(&json_patch)?;
                    b.set_preferences(patch).await?;
                    emit_ok(out, "preferences_updated", &true)
                }
            }
        }
        Commands::Logs(args) => {
            let b = mgr.backend(prof)?;
            if args.peers {
                let logs = b.get_peer_logs(args.limit).await?;
                if out.structured() {
                    emit_value(out, &logs)?;
                } else {
                    for l in logs {
                        println!(
                            "[{}] {} blocked={} ({})",
                            l.timestamp, l.ip, l.blocked, l.reason
                        );
                    }
                }
            } else {
                let logs = b.get_logs(args.limit).await?;
                if out.structured() {
                    emit_value(out, &logs)?;
                } else {
                    for l in logs {
                        println!("[{}] [{}] {}", l.timestamp, l.level, l.message);
                    }
                }
            }
            Ok(())
        }
        Commands::Plugins(args) => {
            let b = mgr.backend(prof)?;
            match args.action {
                PluginCmd::List => {
                    let list = b.list_search_plugins().await?;
                    if out.structured() {
                        emit_value(out, &list)?;
                    } else {
                        for p in list {
                            println!(
                                "{:<20} v{:<8} enabled={} {}",
                                p.name, p.version, p.enabled, p.url
                            );
                        }
                    }
                    Ok(())
                }
                PluginCmd::Install { sources } => {
                    b.install_search_plugins(&sources).await?;
                    emit_ok(out, "plugins_installed", &sources)
                }
                PluginCmd::Uninstall { names } => {
                    b.uninstall_search_plugins(&names).await?;
                    emit_ok(out, "plugins_uninstalled", &names)
                }
                PluginCmd::Enable { names } => {
                    b.enable_search_plugins(&names, true).await?;
                    emit_ok(out, "plugins_enabled", &names)
                }
                PluginCmd::Disable { names } => {
                    b.enable_search_plugins(&names, false).await?;
                    emit_ok(out, "plugins_disabled", &names)
                }
                PluginCmd::Update => {
                    b.update_search_plugins().await?;
                    emit_ok(out, "plugins_updated", &true)
                }
            }
        }
        Commands::Rss(args) => handle_rss(mgr, prof, args, out).await,
        Commands::Auto(args) => handle_auto(mgr, prof, args, out).await,
        Commands::CrossSeed(args) => match args.action {
            CrossSeedCmd::Plan => {
                let plan = mgr.plan_cross_seed(prof).await?;
                if out.structured() {
                    emit_value(out, &plan)?;
                } else {
                    for c in plan {
                        println!(
                            "[{}] {} ({}) profile={} {}",
                            if c.ready { "READY" } else { "WAIT" },
                            c.name,
                            fmt_bytes(c.size),
                            c.source_profile,
                            if c.ready {
                                c.recommended_step
                            } else {
                                c.blockers.join("; ")
                            }
                        );
                    }
                }
                Ok(())
            }
        },
        Commands::Version | Commands::Whitelist(_) | Commands::Meta(_) | Commands::Config(_) => {
            unreachable!()
        }
    }
}

async fn handle_serve(
    mut cfg: Config,
    config_path: Option<PathBuf>,
    args: ServeArgs,
) -> Result<()> {
    let listen = args
        .listen
        .unwrap_or_else(|| cfg.daemon.listen_addr.clone());
    let torrent_port = args.torrent_port.unwrap_or(cfg.daemon.torrent_port);
    let download_dir = args
        .download_dir
        .unwrap_or_else(|| PathBuf::from(&cfg.daemon.download_dir));
    let state_dir = args
        .state_dir
        .unwrap_or_else(|| PathBuf::from(&cfg.daemon.state_dir));
    cfg.daemon.listen_addr = listen.clone();
    cfg.daemon.torrent_port = torrent_port;
    cfg.daemon.download_dir = download_dir.display().to_string();
    cfg.daemon.state_dir = state_dir.display().to_string();

    let mgr = Arc::new(RouterManager::new(cfg.clone()).with_config_path(config_path));
    let native = if args.no_native {
        None
    } else {
        let eng = Arc::new(
            NativeEngine::start(NativeEngineConfig {
                profile_name: "native".into(),
                state_dir: state_dir.clone(),
                download_dir,
                listen_port: torrent_port,
                disable_dht: args.disable_dht,
                disable_lsd: args.disable_lsd,
                disable_upnp: args.disable_upnp,
                enforce_pt_guard: cfg.safety.enforce_pt_guard,
                stream_base_url: format!("http://{listen}"),
            })
            .await?,
        );
        mgr.register_backend("native", eng.clone());

        // Background share-limit (ratio / seeding time) auto-stop monitor.
        let limit_eng = eng.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(30));
            loop {
                ticker.tick().await;
                let _ = limit_eng.enforce_share_limits().await;
            }
        });
        Some(eng)
    };

    // Background RSS rule poller when configured.
    let rss_mgr = mgr.clone();
    let rss_state_dir = state_dir.clone();
    tokio::spawn(async move {
        loop {
            let cur = rss_mgr.config();
            let mins = cur.daemon.rss_poll_minutes.max(1);
            tokio::time::sleep(Duration::from_secs(mins * 60)).await;
            let cur = rss_mgr.config();
            if cur.rss_feeds.is_empty() || cur.rss_rules.is_empty() {
                continue;
            }
            let mut rm = RssManager::new(rss_state_dir.join("rss_history.json"));
            let m = rss_mgr.clone();
            let _ = rm
                .run_rules(&cur.rss_feeds, &cur.rss_rules, false, |rule, item| {
                    let m = m.clone();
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
                .await;
        }
    });

    // Load configured IP blocklist once on startup if configured.
    if cfg.blocklist.enabled
        && (!cfg.blocklist.file_path.is_empty() || !cfg.blocklist.url.is_empty())
    {
        let _ = mgr.reload_blocklist().await;
    }

    // Background watch folder scanner (every 10s when watch folders are configured).
    let wf_mgr = mgr.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(10));
        loop {
            ticker.tick().await;
            if !wf_mgr.config().watch_folders.is_empty() {
                let _ = wf_mgr.scan_watch_folders(false).await;
            }
        }
    });

    // Background scheduler: bandwidth turtle-mode schedule, ratio groups, lifecycle hooks, and blocklist peer enforcement.
    let auto_mgr = mgr.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        loop {
            ticker.tick().await;
            let cur = auto_mgr.config();
            if cur.bandwidth_schedule.enabled {
                let _ = auto_mgr.evaluate_bandwidth_schedule().await;
            }
            if !cur.ratio_groups.is_empty() {
                let _ = auto_mgr.evaluate_ratio_groups(false).await;
            }
            if !cur.hooks.is_empty() {
                let _ = auto_mgr.poll_lifecycle_hooks().await;
            }
            if cur.blocklist.enabled {
                let _ = auto_mgr.enforce_blocklist_on_peers().await;
            }
        }
    });

    let state = AppState {
        mgr: mgr.clone(),
        native,
        auth_token: cfg.daemon.auth_token.clone(),
    };
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .map_err(|e| BitError::backend(format!("bind {listen}: {e}")))?;

    eprintln!("bit daemon listening on http://{listen}");
    eprintln!("  Web UI:          http://{listen}/");
    eprintln!("  REST API v1:     http://{listen}/api/v1/status");
    eprintln!("  qB WebAPI v2:    http://{listen}/api/v2/app/webapiVersion");
    eprintln!("  TransmissionRPC: http://{listen}/transmission/rpc");
    eprintln!("  MCP Streamable:  http://{listen}/mcp");

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
            eprintln!("\nshutting down bit daemon...");
        })
        .await
        .map_err(|e| BitError::backend(format!("server error: {e}")))?;
    Ok(())
}

async fn handle_mcp(mgr: Arc<RouterManager>, args: McpArgs) -> Result<()> {
    match args.transport.to_ascii_lowercase().as_str() {
        "stdio" => bit_mcp::serve_stdio(mgr).await,
        "http" | "streamable-http" => {
            let app = bit_mcp::http_router(mgr);
            let listener = tokio::net::TcpListener::bind(&args.listen)
                .await
                .map_err(|e| BitError::backend(format!("bind MCP HTTP {}: {e}", args.listen)))?;
            eprintln!(
                "bit MCP Streamable HTTP listening on http://{}/mcp",
                args.listen
            );
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await
                .map_err(|e| BitError::backend(format!("MCP HTTP error: {e}")))?;
            Ok(())
        }
        other => Err(BitError::invalid_input(format!(
            "unsupported MCP transport \"{other}\" (expected stdio or http)"
        ))),
    }
}

async fn handle_rss(
    mgr: Arc<RouterManager>,
    prof: Option<&str>,
    args: RssArgs,
    out: &OutputOpts,
) -> Result<()> {
    match args.action {
        RssCmd::List => {
            let cfg = mgr.config();
            let feeds: Vec<_> = cfg
                .rss_feeds
                .into_iter()
                .map(|mut f| {
                    f.url = redact_url(&f.url);
                    f
                })
                .collect();
            if out.structured() {
                emit_value(out, &json!({ "feeds": feeds, "rules": cfg.rss_rules }))?;
            } else {
                println!("Local RSS Feeds ({}):", feeds.len());
                for f in feeds {
                    println!("  - {} ({})", f.name, f.url);
                }
                println!("Local RSS Rules ({}):", cfg.rss_rules.len());
                for r in cfg.rss_rules {
                    println!(
                        "  - {} enabled={} target={} must={:?}",
                        r.name, r.enabled, r.target_profile, r.must_contain
                    );
                }
            }
            Ok(())
        }
        RssCmd::Run { apply } => {
            let cfg = mgr.config();
            let mut rm =
                RssManager::new(PathBuf::from(&cfg.daemon.state_dir).join("rss_history.json"));
            let m = mgr.clone();
            let res = rm
                .run_rules(&cfg.rss_feeds, &cfg.rss_rules, !apply, |rule, item| {
                    let m = m.clone();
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
            if out.structured() {
                emit_value(out, &res)?;
            } else {
                println!("Matched {} RSS items (dry_run={}):", res.len(), !apply);
                for m in res {
                    println!(
                        "  [{}] rule={} added={} {}",
                        m.feed, m.rule, m.added, m.item.title
                    );
                }
            }
            Ok(())
        }
        RssCmd::RemoteList => {
            let b = mgr.backend(prof)?;
            let feeds = b.list_remote_rss_feeds().await?;
            let rules = b.list_remote_rss_rules().await?;
            emit_value(out, &json!({ "feeds": feeds, "rules": rules }))
        }
        RssCmd::RemoteAddFeed { url, path } => {
            mgr.backend(prof)?.add_remote_rss_feed(&url, &path).await?;
            emit_ok(out, "remote_rss_feed_added", &path)
        }
        RssCmd::RemoteRemove { path } => {
            mgr.backend(prof)?.remove_remote_rss_item(&path).await?;
            emit_ok(out, "remote_rss_item_removed", &path)
        }
        RssCmd::RemoteRemoveRule { name } => {
            mgr.backend(prof)?.remove_remote_rss_rule(&name).await?;
            emit_ok(out, "remote_rss_rule_removed", &name)
        }
    }
}

async fn handle_auto(
    mgr: Arc<RouterManager>,
    prof: Option<&str>,
    args: AutoArgs,
    out: &OutputOpts,
) -> Result<()> {
    match args.action {
        AutoCmd::WatchScan => {
            let report = mgr.scan_watch_folders(true).await;
            if out.structured() {
                emit_value(out, &report)?;
            } else {
                println!(
                    "Scanned {} watch folders: {} added, {} skipped, {} errors",
                    report.scanned_folders,
                    report.added.len(),
                    report.skipped,
                    report.errors.len()
                );
                for item in report.added {
                    println!(
                        "  + [{}] {} -> {} ({})",
                        item.folder, item.file, item.profile, item.action
                    );
                }
                for e in report.errors {
                    eprintln!("  ! {e}");
                }
            }
            Ok(())
        }
        AutoCmd::ScheduleSync => {
            let rep = mgr.evaluate_bandwidth_schedule().await?;
            if out.structured() {
                emit_value(out, &rep)?;
            } else {
                println!(
                    "Schedule enabled={} active_window={} alt_speed={} changed={}",
                    rep.enabled, rep.active_window, rep.alt_speed_enabled, rep.changed
                );
            }
            Ok(())
        }
        AutoCmd::RatioRun { apply } => {
            let rep = mgr.evaluate_ratio_groups(!apply).await?;
            if out.structured() {
                emit_value(out, &rep)?;
            } else {
                println!(
                    "Evaluated {} torrents (dry_run={}): {} actions",
                    rep.evaluated_torrents,
                    rep.dry_run,
                    rep.actions.len()
                );
                for a in rep.actions {
                    println!(
                        "  [{}] {} ({}) ratio={:.2} action={} applied={} {}",
                        a.group, a.name, a.profile, a.ratio, a.action, a.applied, a.skipped_reason
                    );
                }
            }
            Ok(())
        }
        AutoCmd::BlocklistReload => {
            let st = mgr.reload_blocklist().await?;
            if out.structured() {
                emit_value(out, &st)?;
            } else {
                println!(
                    "Blocklist reloaded: enabled={} entries={} source={}",
                    st.enabled, st.entries, st.source
                );
            }
            Ok(())
        }
        AutoCmd::BlocklistCheck { ip } => {
            let _ = mgr.reload_blocklist().await;
            let blocked = mgr.check_blocklist_ip(&ip);
            if out.structured() {
                emit_value(out, &json!({ "ip": ip, "blocked": blocked }))?;
            } else {
                println!("{ip}: {}", if blocked { "BLOCKED" } else { "allowed" });
            }
            Ok(())
        }
        AutoCmd::Preset { name } => {
            let patch = mgr.apply_preset(prof, &name).await?;
            if out.structured() {
                emit_value(out, &json!({ "preset": name, "applied": patch }))?;
            } else {
                println!(
                    "Applied tuning preset \"{name}\" ({} settings)",
                    patch.len()
                );
            }
            Ok(())
        }
    }
}

fn handle_meta(args: MetaArgs, out: &OutputOpts) -> Result<()> {
    match args.action {
        MetaCmd::Inspect { target } => {
            let meta = torrentmeta::redact_meta(torrentmeta::inspect_source(&target)?);
            if out.structured() {
                emit_value(out, &meta)?;
            } else {
                println!("Name:         {}", meta.name);
                println!("InfoHash v1:  {}", meta.info_hash_v1);
                if !meta.info_hash_v2.is_empty() {
                    println!("InfoHash v2:  {}", meta.info_hash_v2);
                }
                println!(
                    "Private:      {}  PieceLen: {}  Pieces: {}  Files: {}  Total: {}",
                    meta.private,
                    fmt_bytes(meta.piece_length),
                    meta.piece_count,
                    meta.files.len(),
                    fmt_bytes(meta.total_size)
                );
                if meta.is_bdmv || meta.is_bdiso {
                    println!(
                        "Blu-ray:      BDMV={} BDISO={}",
                        meta.is_bdmv, meta.is_bdiso
                    );
                }
                if !meta.announce.is_empty() {
                    println!("Announce:     {}", meta.announce);
                }
            }
            Ok(())
        }
        MetaCmd::Create {
            input,
            output,
            trackers,
            private,
            source,
            comment,
            piece_length,
            include_junk,
        } => {
            let (raw, meta) = torrentmeta::create_torrent(&torrentmeta::CreateOptions {
                input_path: input,
                trackers,
                private,
                source,
                comment,
                piece_length,
                include_junk,
                ..Default::default()
            })?;
            if let Some(parent) = output.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&output, &raw)?;
            let clean = torrentmeta::redact_meta(meta);
            if out.structured() {
                emit_value(
                    out,
                    &json!({ "output_path": output, "bytes": raw.len(), "meta": clean }),
                )?;
            } else {
                println!(
                    "Created {} ({} bytes) info_hash={} piece_len={} private={}",
                    output.display(),
                    raw.len(),
                    clean.info_hash_v1,
                    fmt_bytes(clean.piece_length),
                    clean.private
                );
            }
            Ok(())
        }
        MetaCmd::Audit { target } => {
            let p = Path::new(&target);
            let report = if p.is_dir() {
                torrentmeta::audit_directory(p)?
            } else {
                torrentmeta::audit_torrent_file(p)?
            };
            if out.structured() {
                emit_value(out, &report)?;
            } else {
                println!(
                    "Audit: {}  passed={}  recommended_piece_length={}",
                    report.target,
                    report.passed,
                    fmt_bytes(report.recommended_piece_bytes)
                );
                if report.issues.is_empty() {
                    println!("  (no compliance issues)");
                } else {
                    for i in report.issues {
                        println!("  [{}] {}: {}", i.severity, i.code, i.message);
                    }
                }
            }
            Ok(())
        }
    }
}

fn handle_config(args: ConfigArgs, custom_path: Option<&Path>, out: &OutputOpts) -> Result<()> {
    match args.action {
        ConfigCmd::Init { force } => {
            let path = custom_path
                .map(PathBuf::from)
                .unwrap_or_else(Config::default_path);
            if path.exists() && !force {
                return Err(BitError::invalid_input(format!(
                    "config already exists at {} (pass --force to overwrite)",
                    path.display()
                )));
            }
            let saved = Config::default().save(Some(&path))?;
            if out.structured() {
                emit_value(out, &json!({ "ok": true, "path": saved }))?;
            } else {
                println!("Wrote default config to {}", saved.display());
            }
            Ok(())
        }
        ConfigCmd::Show => {
            let path = custom_path
                .map(PathBuf::from)
                .unwrap_or_else(Config::default_path);
            let cfg = Config::load(custom_path)?;
            if out.structured() {
                emit_value(out, &json!({ "path": path, "config": cfg }))?;
            } else {
                println!("Config path: {}", path.display());
                println!("Default profile: {}", cfg.default_profile);
                println!("Daemon listen: {}", cfg.daemon.listen_addr);
                println!(
                    "Profiles: {}",
                    cfg.profiles.keys().cloned().collect::<Vec<_>>().join(", ")
                );
            }
            Ok(())
        }
    }
}

fn parse_file_prio(s: &str) -> Result<FilePriority> {
    match s.trim().to_ascii_lowercase().as_str() {
        "0" | "skip" | "do_not_download" => Ok(FilePriority::Skip),
        "1" | "normal" => Ok(FilePriority::Normal),
        "6" | "high" => Ok(FilePriority::High),
        "7" | "max" | "maximal" => Ok(FilePriority::Max),
        other => Err(BitError::invalid_input(format!(
            "invalid file priority \"{other}\" (expected 0/skip, 1/normal, 6/high, 7/max)"
        ))),
    }
}

fn emit_ok<T: serde::Serialize>(out: &OutputOpts, action: &str, target: &T) -> Result<()> {
    if out.structured() {
        emit_value(
            out,
            &json!({ "ok": true, "action": action, "target": target }),
        )
    } else if !out.quiet {
        println!("{action}: ok");
        Ok(())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_and_full_cli_commands() {
        let c1 = Cli::try_parse_from(["bit", "ls", "--state", "downloading", "--json"]).unwrap();
        assert!(c1.json);
        assert!(matches!(c1.command, Commands::Ls(_)));

        let c2 = Cli::try_parse_from([
            "bit",
            "-p",
            "pt-qb",
            "add",
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
            "--paused",
            "--category",
            "movies",
            "--tags",
            "hr,4k",
        ])
        .unwrap();
        assert_eq!(c2.profile.as_deref(), Some("pt-qb"));
        assert!(matches!(c2.command, Commands::Add(_)));

        let c3 = Cli::try_parse_from(["bit", "serve", "--listen", "127.0.0.1:19190"]).unwrap();
        assert!(matches!(c3.command, Commands::Serve(_)));
    }
}
