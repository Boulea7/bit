use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::{BitError, Result, TorrentMeta};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientComplianceEntry {
    pub client: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub backend_kind: String,
    pub tier: String, // whitelisted, conditional, unlisted, banned
    pub peer_id_prefix: String,
    pub user_agent_sample: String,
    pub notes: String,
    pub recommended_for: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardDecision {
    pub allowed: bool,
    pub profile: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggested_profiles: Vec<String>,
}

pub fn whitelist_database() -> Vec<ClientComplianceEntry> {
    vec![
        ClientComplianceEntry {
            client: "qBittorrent (official stable)".into(),
            backend_kind: "qbittorrent".into(),
            tier: "whitelisted".into(),
            peer_id_prefix: "-qB4670- / -qB5030-".into(),
            user_agent_sample: "qBittorrent/5.0.3".into(),
            notes: "Disable Anonymous Mode on PT. Pin versions to your trackers' whitelist intersection. Consider libtorrent 1.2 or POSIX disk IO on large BDMV libraries.".into(),
            recommended_for: "All-round PT/BD primary client, RSS, search plugins, and *arr automation".into(),
        },
        ClientComplianceEntry {
            client: "Transmission (3.x / 4.x)".into(),
            backend_kind: "transmission".into(),
            tier: "whitelisted".into(),
            peer_id_prefix: "-TR4060-".into(),
            user_agent_sample: "Transmission/4.0.6".into(),
            notes: "Ultra-low memory footprint and rock-solid archival seeding.".into(),
            recommended_for: "NAS long-term seeding of large 4K BDMV/BD ISO libraries".into(),
        },
        ClientComplianceEntry {
            client: "Deluge (2.x + ltconfig)".into(),
            backend_kind: "deluge".into(),
            tier: "whitelisted".into(),
            peer_id_prefix: "-DE211s-".into(),
            user_agent_sample: "Deluge/2.1.1 libtorrent/2.0.10.0".into(),
            notes: "Client-server architecture with deep libtorrent tuning via ltconfig.".into(),
            recommended_for: "High-bandwidth seedbox racing and initial swarm peering".into(),
        },
        ClientComplianceEntry {
            client: "rTorrent / ruTorrent".into(),
            backend_kind: "rtorrent".into(),
            tier: "whitelisted".into(),
            peer_id_prefix: "-lt0D80-".into(),
            user_agent_sample: "rtorrent/0.9.8/0.13.8".into(),
            notes: "Scales cleanly to 5,000-10,000+ simultaneous seeding torrents.".into(),
            recommended_for: "Large-scale seedboxes and long-term PT seeding".into(),
        },
        ClientComplianceEntry {
            client: "BiglyBT".into(),
            backend_kind: "biglybt".into(),
            tier: "conditional".into(),
            peer_id_prefix: "-BI3600-".into(),
            user_agent_sample: "BiglyBT 3.6.0.0".into(),
            notes: "Protocol-compliant Java client accepted on many trackers, though strict elite trackers may limit to Big 4.".into(),
            recommended_for: "Swarm merging, I2P/Tor, and advanced tag rules".into(),
        },
        ClientComplianceEntry {
            client: "PicoTorrent".into(),
            backend_kind: String::new(),
            tier: "conditional".into(),
            peer_id_prefix: "-PI0260-".into(),
            user_agent_sample: "PicoTorrent/0.26.0".into(),
            notes: "Standard libtorrent-rasterbar core, but often absent from strict whitelists due to small user base.".into(),
            recommended_for: "Lightweight Windows desktop on trackers that allow it".into(),
        },
        ClientComplianceEntry {
            client: "bit native engine (Rust / librqbit)".into(),
            backend_kind: "native".into(),
            tier: "unlisted".into(),
            peer_id_prefix: "-BT0200-".into(),
            user_agent_sample: "bit/0.2".into(),
            notes: "Implements BEP 27 (disables DHT/PEX/LSD on private flag) but is not on PT whitelists. Never spoof PeerID; route PT torrents to qBittorrent/Transmission/Deluge/rTorrent.".into(),
            recommended_for: "Zero-config public BT, Linux ISOs, datasets, and instant HTTP Range streaming".into(),
        },
        ClientComplianceEntry {
            client: "rqbit (librqbit)".into(),
            backend_kind: "rqbit".into(),
            tier: "unlisted".into(),
            peer_id_prefix: "-RQ0910-".into(),
            user_agent_sample: "rqbit/9.1.0".into(),
            notes: "Fast pure-Rust engine with BEP 27 and streaming, rarely whitelisted on strict PT trackers.".into(),
            recommended_for: "Public BT streaming and REST-driven headless downloads".into(),
        },
        ClientComplianceEntry {
            client: "aria2".into(),
            backend_kind: "aria2".into(),
            tier: "banned".into(),
            peer_id_prefix: "A2-1-37-0-".into(),
            user_agent_sample: "aria2/1.37.0".into(),
            notes: "Commonly blocked on PT trackers due to non-standard seeding statistics and scriptability.".into(),
            recommended_for: "HTTP/HTTPS/Metalink and public BT only".into(),
        },
        ClientComplianceEntry {
            client: "qBittorrent Enhanced Edition".into(),
            backend_kind: String::new(),
            tier: "banned".into(),
            peer_id_prefix: "-qBxxxx- (modified)".into(),
            user_agent_sample: "qBittorrent Enhanced".into(),
            notes: "Anti-leech patches alter handshake and blocking behavior; widely banned on PT.".into(),
            recommended_for: "Public Chinese BT swarms only; never use on PT".into(),
        },
        ClientComplianceEntry {
            client: "uTorrent 2.2.1 / 3.x".into(),
            backend_kind: String::new(),
            tier: "banned".into(),
            peer_id_prefix: "-UT2210- / -UT355S-".into(),
            user_agent_sample: "uTorrent/2210".into(),
            notes: "2.2.1 has unpatched security vulnerabilities and is being removed from elite PT whitelists; 3.x is adware.".into(),
            recommended_for: "Deprecated; migrate to qBittorrent or Transmission".into(),
        },
        ClientComplianceEntry {
            client: "BitComet / Xunlei (Thunder)".into(),
            backend_kind: String::new(),
            tier: "banned".into(),
            peer_id_prefix: "-BCxxxx- / -XLxxxx-".into(),
            user_agent_sample: "BitComet".into(),
            notes: "Globally banned on PT due to leeching behavior, LT-seeding, and ratio reporting issues.".into(),
            recommended_for: "Never use on private trackers".into(),
        },
    ]
}

pub fn lookup_client(query: &str) -> Vec<ClientComplianceEntry> {
    let db = whitelist_database();
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return db;
    }
    db.into_iter()
        .filter(|e| {
            e.client.to_ascii_lowercase().contains(&q)
                || e.backend_kind.to_ascii_lowercase().contains(&q)
                || e.tier.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

pub fn evaluate_add(
    cfg: &Config,
    profile_name: &str,
    meta: Option<&TorrentMeta>,
    allow_private_native: bool,
) -> Result<GuardDecision> {
    let prof = cfg
        .profiles
        .get(profile_name)
        .ok_or_else(|| BitError::not_found("profile", profile_name))?;

    let mut dec = GuardDecision {
        allowed: true,
        profile: profile_name.to_string(),
        reason: String::new(),
        warnings: Vec::new(),
        suggested_profiles: Vec::new(),
    };

    let is_private = meta
        .map(|m| m.private || m.contains_passkey)
        .unwrap_or(false);
    if !is_private {
        return Ok(dec);
    }

    if prof.is_pt_whitelisted() {
        if let Some(m) = meta
            && (m.is_bdmv || m.is_bdiso)
        {
            dec.warnings.push("Blu-ray full disc detected: ensure full disk pre-allocation and keep seeding to satisfy H&R rules".into());
        }
        return Ok(dec);
    }

    let suggested = cfg.whitelisted_profile_names();
    if !cfg.safety.enforce_pt_guard || allow_private_native {
        dec.warnings.push(format!(
            "PT guard bypassed on non-whitelisted backend {profile_name} ({}); only safe on self-hosted trackers without client whitelists",
            prof.kind
        ));
        dec.suggested_profiles = suggested;
        return Ok(dec);
    }

    Err(BitError::pt_blocked(
        profile_name,
        prof.kind.as_str(),
        &suggested,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProfileConfig;
    use crate::{BackendKind, ErrorCode};

    #[test]
    fn blocks_private_on_native_and_suggests_qb() {
        let mut cfg = Config::default();
        cfg.profiles.insert(
            "pt-qb".into(),
            ProfileConfig {
                kind: BackendKind::Qbittorrent,
                url: "http://127.0.0.1:8080".into(),
                username: String::new(),
                password: String::new(),
                token: String::new(),
                save_path: String::new(),
                data_dir: String::new(),
                pt_whitelisted: None,
                timeout_sec: 20,
                insecure_tls: false,
                description: String::new(),
            },
        );
        let priv_meta = TorrentMeta {
            name: "Film.BDMV".into(),
            private: true,
            is_bdmv: true,
            ..Default::default()
        };

        let err = evaluate_add(&cfg, "native", Some(&priv_meta), false).unwrap_err();
        assert_eq!(err.code, ErrorCode::PtWhitelistBlocked);

        let ok = evaluate_add(&cfg, "pt-qb", Some(&priv_meta), false).unwrap();
        assert!(ok.allowed && !ok.warnings.is_empty());
    }
}
