package ptguard

import (
	"strings"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
)

// ClientComplianceEntry summarizes a client's standing on strict private trackers.
type ClientComplianceEntry struct {
	Client          string `json:"client"`
	BackendKind     string `json:"backend_kind,omitempty"`
	Tier            string `json:"tier"` // whitelisted, conditional, unlisted, banned
	PeerIDPrefix    string `json:"peer_id_prefix"`
	UserAgentSample string `json:"user_agent_sample"`
	Notes           string `json:"notes"`
	RecommendedFor  string `json:"recommended_for"`
}

// Decision describes whether a torrent may be added to a target profile under PT guardrails.
type Decision struct {
	Allowed           bool     `json:"allowed"`
	Profile           string   `json:"profile"`
	Reason            string   `json:"reason,omitempty"`
	Warnings          []string `json:"warnings,omitempty"`
	SuggestedProfiles []string `json:"suggested_profiles,omitempty"`
}

// WhitelistDatabase returns the curated reference of BitTorrent clients and PT tracker compliance.
func WhitelistDatabase() []ClientComplianceEntry {
	return []ClientComplianceEntry{
		{
			Client:          "qBittorrent (official stable)",
			BackendKind:     string(core.BackendQBittorrent),
			Tier:            "whitelisted",
			PeerIDPrefix:    "-qB4670- / -qB5030-",
			UserAgentSample: "qBittorrent/5.0.3",
			Notes:           "Disable Anonymous Mode on PT. Pin versions and verify tracker whitelist before upgrading. Consider libtorrent 1.2 or tuned POSIX disk IO for large BDMV libraries.",
			RecommendedFor:  "All-round PT/BD primary client, automation, RSS, and *arr integration",
		},
		{
			Client:          "Transmission (3.x / 4.x)",
			BackendKind:     string(core.BackendTransmission),
			Tier:            "whitelisted",
			PeerIDPrefix:    "-TR4060-",
			UserAgentSample: "Transmission/4.0.6",
			Notes:           "Very low memory footprint and reliable long-term seeding. Fewer queue and RSS controls than qBittorrent.",
			RecommendedFor:  "NAS long-term archival seeding of large BDMV/BD ISO libraries",
		},
		{
			Client:          "Deluge (2.x + ltconfig)",
			BackendKind:     string(core.BackendDeluge),
			Tier:            "whitelisted",
			PeerIDPrefix:    "-DE211s-",
			UserAgentSample: "Deluge/2.1.1 libtorrent/2.0.10.0",
			Notes:           "Client-server architecture with direct libtorrent tuning via ltconfig. Avoid plugin interference with announce traffic.",
			RecommendedFor:  "High-bandwidth seedbox racing and initial swarm peering",
		},
		{
			Client:          "rTorrent / ruTorrent",
			BackendKind:     string(core.BackendRTorrent),
			Tier:            "whitelisted",
			PeerIDPrefix:    "-lt0D80-",
			UserAgentSample: "rtorrent/0.9.8/0.13.8",
			Notes:           "Handles thousands of simultaneous seeding torrents with low CPU/RAM overhead.",
			RecommendedFor:  "Large-scale seedboxes (5,000+ torrents) and long-term PT seeding",
		},
		{
			Client:          "BiglyBT",
			Tier:            "conditional",
			PeerIDPrefix:    "-BI3600-",
			UserAgentSample: "BiglyBT 3.6.0.0",
			Notes:           "Protocol compliant and accepted by many trackers, though elite strict-whitelist trackers may only allow the Big 4.",
			RecommendedFor:  "Power users needing swarm merging, I2P/Tor, or complex tag automation",
		},
		{
			Client:          "PicoTorrent",
			Tier:            "conditional",
			PeerIDPrefix:    "-PI0260-",
			UserAgentSample: "PicoTorrent/0.26.0",
			Notes:           "Uses standard libtorrent-rasterbar, but small user base means strict whitelists often omit it.",
			RecommendedFor:  "Lightweight Windows desktop usage on trackers that allow it",
		},
		{
			Client:          "bit native engine (anacrolix/torrent)",
			BackendKind:     string(core.BackendNative),
			Tier:            "unlisted",
			PeerIDPrefix:    "-BT0100-",
			UserAgentSample: "bit/0.1",
			Notes:           "Implements BEP 27 (disables DHT/PEX/LSD on private flag) but is not on PT whitelists. Never spoof another client's PeerID; route PT torrents to qBittorrent/Transmission/Deluge/rTorrent instead.",
			RecommendedFor:  "Zero-config public BT, Linux ISOs, open datasets, and HTTP streaming",
		},
		{
			Client:          "rqbit (librqbit)",
			BackendKind:     string(core.BackendRqbit),
			Tier:            "unlisted",
			PeerIDPrefix:    "-RQ0800-",
			UserAgentSample: "rqbit/8",
			Notes:           "Fast Rust engine with BEP 27 and HTTP streaming, but rarely whitelisted on strict PT trackers.",
			RecommendedFor:  "Public BT streaming and modern REST-driven headless downloads",
		},
		{
			Client:          "aria2",
			BackendKind:     string(core.BackendAria2),
			Tier:            "banned",
			PeerIDPrefix:    "A2-1-37-0-",
			UserAgentSample: "aria2/1.37.0",
			Notes:           "Multi-protocol downloader commonly blocked or restricted on PT trackers due to non-standard seeding and scriptability.",
			RecommendedFor:  "HTTP/HTTPS/Metalink downloads and public BT only",
		},
		{
			Client:          "qBittorrent Enhanced Edition",
			Tier:            "banned",
			PeerIDPrefix:    "-qB4650- (modified)",
			UserAgentSample: "qBittorrent Enhanced",
			Notes:           "Anti-leech patches modify peer handshake/blocking behavior; widely banned on private trackers.",
			RecommendedFor:  "Public Chinese BT swarms only; never use on PT",
		},
		{
			Client:          "uTorrent 2.2.1 / 3.x",
			Tier:            "banned",
			PeerIDPrefix:    "-UT2210- / -UT355S-",
			UserAgentSample: "uTorrent/2210",
			Notes:           "2.2.1 is unmaintained with known security vulnerabilities and is being removed from elite PT whitelists; 3.x is adware and widely banned.",
			RecommendedFor:  "Deprecated; migrate to qBittorrent or Transmission",
		},
		{
			Client:          "BitComet / Xunlei (Thunder)",
			Tier:            "banned",
			PeerIDPrefix:    "-BCxxxx- / -XLxxxx-",
			UserAgentSample: "BitComet",
			Notes:           "Globally banned on private trackers due to leeching behavior, LT-seeding, and inaccurate ratio reporting.",
			RecommendedFor:  "Never use on private trackers",
		},
	}
}

// LookupClient searches the whitelist database by case-insensitive substring match.
func LookupClient(query string) []ClientComplianceEntry {
	db := WhitelistDatabase()
	q := strings.TrimSpace(strings.ToLower(query))
	if q == "" {
		return db
	}
	out := make([]ClientComplianceEntry, 0)
	for _, entry := range db {
		if strings.Contains(strings.ToLower(entry.Client), q) ||
			strings.Contains(strings.ToLower(entry.BackendKind), q) ||
			strings.Contains(strings.ToLower(entry.Tier), q) {
			out = append(out, entry)
		}
	}
	return out
}

// EvaluateAdd enforces BEP 27 private tracker guardrails before enqueueing a torrent.
func EvaluateAdd(cfg *config.Config, profileName string, meta *core.TorrentMeta, allowPrivateNative bool) (Decision, error) {
	prof, ok := cfg.Profiles[profileName]
	if !ok {
		return Decision{}, core.NewNotFoundError("profile", profileName)
	}

	decision := Decision{
		Allowed: true,
		Profile: profileName,
	}

	isPrivate := meta != nil && (meta.Private || meta.ContainsPasskey)
	if !isPrivate {
		return decision, nil
	}

	if prof.IsPTWhitelisted() {
		if meta.IsBDMV || meta.IsBDISO {
			decision.Warnings = append(decision.Warnings, "Blu-ray full disc detected: ensure full disk pre-allocation and keep seeding to satisfy H&R rules")
		}
		return decision, nil
	}

	suggested := cfg.WhitelistedProfileNames()
	if !cfg.Safety.EnforcePTGuard || allowPrivateNative {
		decision.Warnings = append(decision.Warnings,
			"PT guard bypassed for private torrent on non-whitelisted backend "+profileName+" ("+string(prof.Kind)+"); only safe on self-hosted trackers without client whitelists")
		decision.SuggestedProfiles = suggested
		return decision, nil
	}

	decision.Allowed = false
	decision.Reason = "private torrent (BEP 27 / embedded passkey) blocked on non-whitelisted backend"
	decision.SuggestedProfiles = suggested
	return decision, core.NewPTBlockedError(profileName, prof.Kind, suggested)
}
