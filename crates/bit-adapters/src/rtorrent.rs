use async_trait::async_trait;
use base64::Engine as _;
use bit_core::redact::{redact_torrent, redact_url};
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, Capabilities, Category, FilePriority,
    GlobalLimitOptions, ListFilter, Peer, PreferencesMap, Result, Torrent, TorrentFile,
    TorrentState, Tracker, TransferStats,
};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RtorrentOptions {
    pub profile: String,
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub timeout_sec: u64,
    pub insecure_tls: bool,
}

pub struct RtorrentClient {
    opts: RtorrentOptions,
    http: reqwest::Client,
}

#[derive(Debug, Clone)]
enum XmlVal {
    Str(String),
    Int(i64),
    Bytes(Vec<u8>),
    Array(Vec<XmlVal>),
}

impl XmlVal {
    fn as_str(&self) -> String {
        match self {
            Self::Str(s) => s.clone(),
            Self::Int(i) => i.to_string(),
            _ => String::new(),
        }
    }
    fn as_i64(&self) -> i64 {
        match self {
            Self::Int(i) => *i,
            Self::Str(s) => s.parse().unwrap_or(0),
            _ => 0,
        }
    }
    fn as_array(&self) -> &[XmlVal] {
        match self {
            Self::Array(a) => a,
            _ => &[],
        }
    }
}

impl RtorrentClient {
    pub fn new(opts: RtorrentOptions) -> Result<Self> {
        if opts.base_url.trim().is_empty() {
            return Err(BitError::invalid_input("rtorrent rpc url is required"));
        }
        let timeout = if opts.timeout_sec == 0 {
            20
        } else {
            opts.timeout_sec
        };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout))
            .danger_accept_invalid_certs(opts.insecure_tls)
            .user_agent("bit/0.2")
            .build()
            .map_err(|e| BitError::backend(e.to_string()))?;
        Ok(Self { opts, http })
    }

    async fn call_xml(&self, method: &str, params: &[XmlVal]) -> Result<XmlVal> {
        let mut body = String::from(r#"<?xml version="1.0"?><methodCall><methodName>"#);
        body.push_str(&xml_escape(method));
        body.push_str("</methodName><params>");
        for p in params {
            body.push_str("<param>");
            encode_xml_val(&mut body, p);
            body.push_str("</param>");
        }
        body.push_str("</params></methodCall>");

        let mut req = self
            .http
            .post(&self.opts.base_url)
            .header("Content-Type", "text/xml")
            .body(body);
        if !self.opts.username.is_empty() {
            req = req.basic_auth(&self.opts.username, Some(&self.opts.password));
        }
        let resp = req
            .send()
            .await
            .map_err(|e| BitError::backend(format!("rtorrent XML-RPC {method}: {e}")))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(BitError::auth_failed(
                "rtorrent XML-RPC authentication failed",
            ));
        }
        if !status.is_success() {
            return Err(BitError::backend(format!(
                "rtorrent HTTP {}",
                status.as_u16()
            )));
        }
        decode_xml_response(&text)
    }
}

#[async_trait]
impl Backend for RtorrentClient {
    fn name(&self) -> &str {
        &self.opts.profile
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Rtorrent
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            pt_whitelisted: true,
            file_priority: true,
            categories: true,
            global_limits: true,
            move_location: true,
            recheck: true,
            reannounce: true,
            ..Default::default()
        }
    }

    async fn list_torrents(&self, f: &ListFilter) -> Result<Vec<Torrent>> {
        let params: Vec<XmlVal> = [
            "",
            "main",
            "d.hash=",
            "d.name=",
            "d.size_bytes=",
            "d.completed_bytes=",
            "d.up.total=",
            "d.down.rate=",
            "d.up.rate=",
            "d.ratio=",
            "d.is_active=",
            "d.complete=",
            "d.is_private=",
            "d.directory=",
            "d.custom1=",
            "d.message=",
        ]
        .into_iter()
        .map(|s| XmlVal::Str(s.into()))
        .collect();

        let val = self.call_xml("d.multicall2", &params).await?;
        let mut out = Vec::new();
        for row in val.as_array() {
            let cols = row.as_array();
            if cols.len() < 14 {
                continue;
            }
            let hash = cols[0].as_str().to_ascii_lowercase();
            if !f.hashes.is_empty() && !f.hashes.iter().any(|h| h.eq_ignore_ascii_case(&hash)) {
                continue;
            }
            let size = cols[2].as_i64().max(0) as u64;
            let done = cols[3].as_i64().max(0) as u64;
            let active = cols[8].as_i64() == 1;
            let complete = cols[9].as_i64() == 1;
            let state = if !active {
                TorrentState::Stopped
            } else if complete {
                TorrentState::Seeding
            } else {
                TorrentState::Downloading
            };
            let t = redact_torrent(Torrent {
                profile: self.opts.profile.clone(),
                backend_kind: BackendKind::Rtorrent,
                hash,
                hash_v2: None,
                name: cols[1].as_str(),
                state,
                raw_state: state.to_string(),
                progress: if size > 0 {
                    done as f64 / size as f64
                } else {
                    0.0
                },
                size,
                total_size: size,
                downloaded: done,
                uploaded: cols[4].as_i64().max(0) as u64,
                downloaded_session: 0,
                uploaded_session: 0,
                amount_left: size.saturating_sub(done),
                download_speed: cols[5].as_i64().max(0) as u64,
                upload_speed: cols[6].as_i64().max(0) as u64,
                ratio: cols[7].as_i64() as f64 / 1000.0,
                eta: -1,
                num_seeds: 0,
                num_leeches: 0,
                total_seeds: 0,
                total_leeches: 0,
                availability: 1.0,
                priority: 0,
                category: cols[12].as_str(),
                tags: Vec::new(),
                save_path: cols[11].as_str(),
                download_path: String::new(),
                content_path: String::new(),
                tracker: String::new(),
                private: cols[10].as_i64() == 1,
                sequential: false,
                first_last_prio: false,
                force_start: false,
                super_seeding: false,
                auto_tmm: false,
                download_limit: 0,
                upload_limit: 0,
                ratio_limit: 0.0,
                seeding_time_limit: 0,
                inactive_seeding_time_limit: 0,
                seeding_time: 0,
                time_active: 0,
                added_at: 0,
                completed_at: 0,
                last_activity: 0,
                magnet_uri: String::new(),
                comment: String::new(),
                error: cols[13].as_str(),
            });
            if let Some(cat) = &f.category
                && !cat.is_empty()
                && !t.category.eq_ignore_ascii_case(cat)
            {
                continue;
            }
            if let Some(q) = &f.query
                && !q.is_empty()
                && !t
                    .name
                    .to_ascii_lowercase()
                    .contains(&q.to_ascii_lowercase())
            {
                continue;
            }
            out.push(t);
        }
        if let Some(lim) = f.limit
            && lim > 0
            && out.len() > lim
        {
            out.truncate(lim);
        }
        Ok(out)
    }

    async fn get_torrent(&self, hash: &str) -> Result<Torrent> {
        self.list_torrents(&ListFilter {
            hashes: vec![hash.to_string()],
            ..Default::default()
        })
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| BitError::not_found("torrent", hash))
    }

    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult> {
        let mut raw_bytes = opts.torrent_bytes.clone();
        if raw_bytes.is_none()
            && let Some(src) = &opts.source
        {
            let low = src.trim().to_ascii_lowercase();
            if !low.starts_with("magnet:?")
                && !low.starts_with("http://")
                && !low.starts_with("https://")
                && Path::new(src.trim()).exists()
            {
                raw_bytes = Some(std::fs::read(src.trim())?);
            }
        }
        let mut cmds = Vec::new();
        if let Some(sp) = opts.save_path
            && !sp.is_empty()
        {
            cmds.push(XmlVal::Str(format!("d.directory.set={sp}")));
        }
        if let Some(cat) = opts.category
            && !cat.is_empty()
        {
            cmds.push(XmlVal::Str(format!("d.custom1.set={cat}")));
        }

        if let Some(b) = raw_bytes {
            let method = if opts.paused {
                "load.raw"
            } else {
                "load.raw_start"
            };
            let mut params = vec![XmlVal::Str(String::new()), XmlVal::Bytes(b)];
            params.extend(cmds);
            self.call_xml(method, &params).await?;
        } else if let Some(src) = opts.source {
            let method = if opts.paused {
                "load.normal"
            } else {
                "load.start"
            };
            let mut params = vec![XmlVal::Str(String::new()), XmlVal::Str(src)];
            params.extend(cmds);
            self.call_xml(method, &params).await?;
        } else {
            return Err(BitError::invalid_input("source or torrent_bytes required"));
        }

        Ok(AddResult {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Rtorrent,
            hash: String::new(),
            name: String::new(),
            private: false,
            routed_by: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            self.call_xml("d.start", &[XmlVal::Str(h.to_ascii_uppercase())])
                .await?;
        }
        Ok(())
    }

    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            self.call_xml("d.stop", &[XmlVal::Str(h.to_ascii_uppercase())])
                .await?;
        }
        Ok(())
    }

    async fn remove_torrents(&self, hashes: &[String], _delete_files: bool) -> Result<()> {
        for h in hashes {
            let up = h.to_ascii_uppercase();
            let _ = self.call_xml("d.stop", &[XmlVal::Str(up.clone())]).await;
            let _ = self.call_xml("d.close", &[XmlVal::Str(up.clone())]).await;
            self.call_xml("d.erase", &[XmlVal::Str(up)]).await?;
        }
        Ok(())
    }

    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            self.call_xml("d.check_hash", &[XmlVal::Str(h.to_ascii_uppercase())])
                .await?;
        }
        Ok(())
    }

    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            self.call_xml("d.tracker_announce", &[XmlVal::Str(h.to_ascii_uppercase())])
                .await?;
        }
        Ok(())
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        let val = self
            .call_xml(
                "f.multicall",
                &[
                    XmlVal::Str(hash.to_ascii_uppercase()),
                    XmlVal::Str(String::new()),
                    XmlVal::Str("f.path=".into()),
                    XmlVal::Str("f.size_bytes=".into()),
                    XmlVal::Str("f.completed_chunks=".into()),
                    XmlVal::Str("f.size_chunks=".into()),
                    XmlVal::Str("f.priority=".into()),
                ],
            )
            .await?;
        Ok(val
            .as_array()
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let c = row.as_array();
                if c.len() < 5 {
                    return None;
                }
                let chunks = c[3].as_i64();
                let prog = if chunks > 0 {
                    c[2].as_i64() as f64 / chunks as f64
                } else {
                    1.0
                };
                let prio = match c[4].as_i64() {
                    0 => FilePriority::Skip,
                    2 => FilePriority::High,
                    _ => FilePriority::Normal,
                };
                Some(TorrentFile {
                    index: i,
                    path: c[0].as_str(),
                    size: c[1].as_i64().max(0) as u64,
                    progress: prog,
                    priority: prio,
                    availability: 1.0,
                    is_seed: prog >= 1.0,
                })
            })
            .collect())
    }

    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()> {
        let up = hash.to_ascii_uppercase();
        let val = match priority {
            FilePriority::Skip => 0,
            FilePriority::High | FilePriority::Max => 2,
            FilePriority::Normal => 1,
        };
        for &idx in file_indices {
            self.call_xml(
                "f.priority.set",
                &[XmlVal::Str(format!("{up}:f{idx}")), XmlVal::Int(val)],
            )
            .await?;
        }
        self.call_xml("d.update_priorities", &[XmlVal::Str(up)])
            .await?;
        Ok(())
    }

    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        let val = self
            .call_xml(
                "t.multicall",
                &[
                    XmlVal::Str(hash.to_ascii_uppercase()),
                    XmlVal::Str(String::new()),
                    XmlVal::Str("t.url=".into()),
                    XmlVal::Str("t.group=".into()),
                    XmlVal::Str("t.is_enabled=".into()),
                    XmlVal::Str("t.scrape_complete=".into()),
                    XmlVal::Str("t.scrape_incomplete=".into()),
                ],
            )
            .await?;
        Ok(val
            .as_array()
            .iter()
            .filter_map(|row| {
                let c = row.as_array();
                if c.len() < 5 {
                    return None;
                }
                Some(Tracker {
                    url: redact_url(&c[0].as_str()),
                    tier: c[1].as_i64() as i32,
                    status: if c[2].as_i64() == 0 {
                        "disabled"
                    } else {
                        "working"
                    }
                    .into(),
                    num_peers: 0,
                    num_seeds: c[3].as_i64(),
                    num_leeches: c[4].as_i64(),
                    num_downloaded: 0,
                    message: String::new(),
                })
            })
            .collect())
    }

    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        let val = self
            .call_xml(
                "p.multicall",
                &[
                    XmlVal::Str(hash.to_ascii_uppercase()),
                    XmlVal::Str(String::new()),
                    XmlVal::Str("p.address=".into()),
                    XmlVal::Str("p.port=".into()),
                    XmlVal::Str("p.client_version=".into()),
                    XmlVal::Str("p.completed_percent=".into()),
                    XmlVal::Str("p.down_rate=".into()),
                    XmlVal::Str("p.up_rate=".into()),
                    XmlVal::Str("p.down_total=".into()),
                    XmlVal::Str("p.up_total=".into()),
                ],
            )
            .await?;
        Ok(val
            .as_array()
            .iter()
            .filter_map(|row| {
                let c = row.as_array();
                if c.len() < 8 {
                    return None;
                }
                Some(Peer {
                    address: c[0].as_str(),
                    port: c[1].as_i64().max(0) as u16,
                    client: c[2].as_str(),
                    country: String::new(),
                    progress: (c[3].as_i64() as f64 / 100.0).clamp(0.0, 1.0),
                    download_speed: c[4].as_i64().max(0) as u64,
                    upload_speed: c[5].as_i64().max(0) as u64,
                    downloaded: c[6].as_i64().max(0) as u64,
                    uploaded: c[7].as_i64().max(0) as u64,
                    flags: String::new(),
                    connection: "TCP".into(),
                    relevance: 0.0,
                })
            })
            .collect())
    }

    async fn get_preferences(&self) -> Result<PreferencesMap> {
        let mut prefs = PreferencesMap::new();
        if let Ok(dir) = self.call_xml("directory.default", &[]).await {
            prefs.insert("save_path".into(), serde_json::json!(dir.as_str()));
        }
        if let Ok(dl) = self.call_xml("throttle.global_down.max_rate", &[]).await {
            prefs.insert("dl_limit".into(), serde_json::json!(dl.as_i64()));
        }
        if let Ok(up) = self.call_xml("throttle.global_up.max_rate", &[]).await {
            prefs.insert("up_limit".into(), serde_json::json!(up.as_i64()));
        }
        Ok(prefs)
    }

    async fn set_location(&self, hashes: &[String], location: &str) -> Result<()> {
        for h in hashes {
            self.call_xml(
                "d.directory.set",
                &[
                    XmlVal::Str(h.to_ascii_uppercase()),
                    XmlVal::Str(location.into()),
                ],
            )
            .await?;
        }
        Ok(())
    }

    async fn list_categories(&self) -> Result<Vec<Category>> {
        let items = self.list_torrents(&ListFilter::default()).await?;
        let mut names = Vec::new();
        for it in items {
            if !it.category.is_empty() && !names.contains(&it.category) {
                names.push(it.category);
            }
        }
        names.sort();
        Ok(names
            .into_iter()
            .map(|name| Category {
                name,
                save_path: String::new(),
                download_path: String::new(),
            })
            .collect())
    }

    async fn set_category(&self, hashes: &[String], category: &str) -> Result<()> {
        for h in hashes {
            self.call_xml(
                "d.custom1.set",
                &[
                    XmlVal::Str(h.to_ascii_uppercase()),
                    XmlVal::Str(category.into()),
                ],
            )
            .await?;
        }
        Ok(())
    }

    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        let ver = self.call_xml("system.client_version", &[]).await?;
        let dl = self
            .call_xml("throttle.global_down.rate", &[])
            .await
            .map(|v| v.as_i64().max(0) as u64)
            .unwrap_or(0);
        let up = self
            .call_xml("throttle.global_up.rate", &[])
            .await
            .map(|v| v.as_i64().max(0) as u64)
            .unwrap_or(0);
        Ok(TransferStats {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Rtorrent,
            backend_version: format!("rTorrent {}", ver.as_str()),
            webapi_version: "xml-rpc".into(),
            download_speed: dl,
            upload_speed: up,
            downloaded_total: 0,
            uploaded_total: 0,
            download_limit: 0,
            upload_limit: 0,
            alt_speed_enabled: false,
            dht_nodes: 0,
            connection_status: "connected".into(),
            free_space_bytes: 0,
            active_torrents: 0,
            total_torrents: 0,
        })
    }

    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        if let Some(dl) = limits.download_limit {
            self.call_xml(
                "throttle.global_down.max_rate.set",
                &[XmlVal::Str(String::new()), XmlVal::Int(dl)],
            )
            .await?;
        }
        if let Some(up) = limits.upload_limit {
            self.call_xml(
                "throttle.global_up.max_rate.set",
                &[XmlVal::Str(String::new()), XmlVal::Int(up)],
            )
            .await?;
        }
        Ok(())
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn encode_xml_val(out: &mut String, v: &XmlVal) {
    out.push_str("<value>");
    match v {
        XmlVal::Str(s) => {
            out.push_str("<string>");
            out.push_str(&xml_escape(s));
            out.push_str("</string>");
        }
        XmlVal::Int(i) => {
            out.push_str("<i8>");
            out.push_str(&i.to_string());
            out.push_str("</i8>");
        }
        XmlVal::Bytes(b) => {
            out.push_str("<base64>");
            out.push_str(&base64::engine::general_purpose::STANDARD.encode(b));
            out.push_str("</base64>");
        }
        XmlVal::Array(items) => {
            out.push_str("<array><data>");
            for it in items {
                encode_xml_val(out, it);
            }
            out.push_str("</data></array>");
        }
    }
    out.push_str("</value>");
}

fn decode_xml_response(xml: &str) -> Result<XmlVal> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut stack: Vec<Vec<XmlVal>> = Vec::new();
    let mut current_tag = String::new();
    let mut current_text = String::new();
    let mut in_fault = false;
    let mut top: Option<XmlVal> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if tag == "fault" {
                    in_fault = true;
                } else if tag == "array" {
                    stack.push(Vec::new());
                }
                current_tag = tag;
                current_text.clear();
            }
            Ok(Event::Text(e)) => {
                current_text.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(Event::CData(e)) => {
                current_text.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(Event::GeneralRef(e)) => {
                if let Ok(Some(ch)) = e.resolve_char_ref() {
                    current_text.push(ch);
                } else if let Ok(name) = e.decode() {
                    match name.as_ref() {
                        "amp" => current_text.push('&'),
                        "lt" => current_text.push('<'),
                        "gt" => current_text.push('>'),
                        "quot" => current_text.push('"'),
                        "apos" => current_text.push('\''),
                        other => {
                            current_text.push('&');
                            current_text.push_str(other);
                            current_text.push(';');
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let produced = match tag.as_str() {
                    "string" => Some(XmlVal::Str(current_text.clone())),
                    "int" | "i4" | "i8" => {
                        Some(XmlVal::Int(current_text.trim().parse().unwrap_or(0)))
                    }
                    "array" => stack.pop().map(XmlVal::Array),
                    "value" if current_tag == "value" && !current_text.is_empty() => {
                        Some(XmlVal::Str(current_text.clone()))
                    }
                    _ => None,
                };
                if let Some(val) = produced {
                    if let Some(arr) = stack.last_mut() {
                        arr.push(val);
                    } else {
                        top = Some(val);
                    }
                }
                current_tag.clear();
                current_text.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(BitError::backend(format!("rtorrent XML parse error: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    if in_fault {
        return Err(BitError::backend(format!(
            "rtorrent XML-RPC fault: {top:?}"
        )));
    }
    Ok(top.unwrap_or(XmlVal::Str(String::new())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::post;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn parses_xmlrpc_multicall_and_redacts_tracker_passkey() {
        let app = Router::new().route(
            "/RPC2",
            post(|body: String| async move {
                if body.contains("<methodName>system.client_version</methodName>") {
                    return r#"<?xml version="1.0"?><methodResponse><params><param><value><string>0.9.8</string></value></param></params></methodResponse>"#;
                }
                if body.contains("<methodName>d.multicall2</methodName>") {
                    return r#"<?xml version="1.0"?><methodResponse><params><param><value><array><data><value><array><data>
                        <value><string>AABBCCDD00112233445566778899AABBCCDDEEFF</string></value>
                        <value><string>Archival.BDMV.2160p</string></value>
                        <value><i8>40000000000</i8></value>
                        <value><i8>40000000000</i8></value>
                        <value><i8>80000000000</i8></value>
                        <value><i8>0</i8></value>
                        <value><i8>524288</i8></value>
                        <value><i8>2000</i8></value>
                        <value><i8>1</i8></value>
                        <value><i8>1</i8></value>
                        <value><i8>1</i8></value>
                        <value><string>/data/bdmv</string></value>
                        <value><string>bdmv</string></value>
                        <value><string></string></value>
                    </data></array></value></data></array></value></param></params></methodResponse>"#;
                }
                if body.contains("<methodName>t.multicall</methodName>") {
                    return r#"<?xml version="1.0"?><methodResponse><params><param><value><array><data><value><array><data>
                        <value><string>https://pt.example.org/announce.php?passkey=deadbeef0123456789abcdef01234567&amp;ipv6=1</string></value>
                        <value><i8>0</i8></value>
                        <value><i8>1</i8></value>
                        <value><i8>12</i8></value>
                        <value><i8>3</i8></value>
                    </data></array></value></data></array></value></param></params></methodResponse>"#;
                }
                r#"<?xml version="1.0"?><methodResponse><params><param><value><i4>0</i4></value></param></params></methodResponse>"#
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = RtorrentClient::new(RtorrentOptions {
            profile: "sb-rt".into(),
            base_url: format!("http://{addr}/RPC2"),
            username: String::new(),
            password: String::new(),
            timeout_sec: 5,
            insecure_tls: false,
        })
        .unwrap();

        let items = client.list_torrents(&ListFilter::default()).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].hash, "aabbccdd00112233445566778899aabbccddeeff");
        assert!(items[0].private);
        assert_eq!(items[0].category, "bdmv");

        let trackers = client.get_trackers(&items[0].hash).await.unwrap();
        assert_eq!(trackers.len(), 1);
        assert!(!trackers[0].url.contains("deadbeef"));
        assert!(trackers[0].url.contains("REDACTED"));
        assert!(trackers[0].url.contains("ipv6=1"));

        let stats = client.get_transfer_stats().await.unwrap();
        assert!(stats.backend_version.contains("0.9.8"));
    }
}
