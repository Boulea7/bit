package config

import (
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strings"

	"github.com/Boulea7/bit/internal/core"
	"gopkg.in/yaml.v3"
)

// ProfileConfig configures a single BitTorrent backend instance.
type ProfileConfig struct {
	Kind          core.BackendKind `yaml:"kind" json:"kind"`
	URL           string           `yaml:"url,omitempty" json:"url,omitempty"`
	Username      string           `yaml:"username,omitempty" json:"username,omitempty"`
	Password      string           `yaml:"password,omitempty" json:"-"`
	Token         string           `yaml:"token,omitempty" json:"-"`
	SavePath      string           `yaml:"save_path,omitempty" json:"save_path,omitempty"`
	DataDir       string           `yaml:"data_dir,omitempty" json:"data_dir,omitempty"`
	ListenAddr    string           `yaml:"listen_addr,omitempty" json:"listen_addr,omitempty"`
	PTWhitelisted *bool            `yaml:"pt_whitelisted,omitempty" json:"pt_whitelisted,omitempty"`
	TimeoutSec    int              `yaml:"timeout_sec,omitempty" json:"timeout_sec,omitempty"`
	InsecureTLS   bool             `yaml:"insecure_tls,omitempty" json:"insecure_tls,omitempty"`
	Description   string           `yaml:"description,omitempty" json:"description,omitempty"`
}

// IsPTWhitelisted reports whether this profile is allowed to receive private tracker torrents.
func (p ProfileConfig) IsPTWhitelisted() bool {
	if p.PTWhitelisted != nil {
		return *p.PTWhitelisted
	}
	return p.Kind.IsPTWhitelistedKind()
}

// RoutingRule routes newly added torrents to a specific profile based on metadata attributes.
type RoutingRule struct {
	Name           string   `yaml:"name" json:"name"`
	Private        *bool    `yaml:"private,omitempty" json:"private,omitempty"`
	TrackerDomains []string `yaml:"tracker_domains,omitempty" json:"tracker_domains,omitempty"`
	IsBDMV         *bool    `yaml:"is_bdmv,omitempty" json:"is_bdmv,omitempty"`
	MinSizeBytes   int64    `yaml:"min_size_bytes,omitempty" json:"min_size_bytes,omitempty"`
	Category       string   `yaml:"category,omitempty" json:"category,omitempty"`
	TargetProfile  string   `yaml:"target_profile" json:"target_profile"`
	SavePath       string   `yaml:"save_path,omitempty" json:"save_path,omitempty"`
	AssignCategory string   `yaml:"assign_category,omitempty" json:"assign_category,omitempty"`
	AssignTags     []string `yaml:"assign_tags,omitempty" json:"assign_tags,omitempty"`
	Preallocate    *bool    `yaml:"preallocate,omitempty" json:"preallocate,omitempty"`
}

// IndexerConfig defines one search source (Torznab/Prowlarr/Jackett/Bitmagnet/TorrentCSV/Nyaa).
type IndexerConfig struct {
	Name    string `yaml:"name" json:"name"`
	Type    string `yaml:"type" json:"type"` // torznab, prowlarr, torrentcsv, bitmagnet, nyaa
	URL     string `yaml:"url" json:"url"`
	APIKey  string `yaml:"api_key,omitempty" json:"-"`
	Enabled bool   `yaml:"enabled" json:"enabled"`
	Private bool   `yaml:"private,omitempty" json:"private,omitempty"`
}

// DaemonConfig controls the local bit daemon HTTP/Unix control plane.
type DaemonConfig struct {
	ListenAddr     string `yaml:"listen_addr" json:"listen_addr"`
	SocketPath     string `yaml:"socket_path,omitempty" json:"socket_path,omitempty"`
	StateDir       string `yaml:"state_dir" json:"state_dir"`
	DownloadDir    string `yaml:"download_dir" json:"download_dir"`
	TorrentPort    int    `yaml:"torrent_port" json:"torrent_port"`
	RSSPollMinutes int    `yaml:"rss_poll_minutes" json:"rss_poll_minutes"`
	AuthToken      string `yaml:"auth_token,omitempty" json:"-"`
}

// SafetyConfig controls PT compliance guardrails and destructive operation gates.
type SafetyConfig struct {
	EnforcePTGuard       bool     `yaml:"enforce_pt_guard" json:"enforce_pt_guard"`
	RedactPasskeys       bool     `yaml:"redact_passkeys" json:"redact_passkeys"`
	RequireDeleteConfirm bool     `yaml:"require_delete_confirm" json:"require_delete_confirm"`
	ProtectedTags        []string `yaml:"protected_tags" json:"protected_tags"`
}

// Config is the root YAML configuration for bit.
type Config struct {
	DefaultProfile string                   `yaml:"default_profile" json:"default_profile"`
	Profiles       map[string]ProfileConfig `yaml:"profiles" json:"profiles"`
	RoutingRules   []RoutingRule            `yaml:"routing_rules,omitempty" json:"routing_rules,omitempty"`
	Indexers       []IndexerConfig          `yaml:"indexers,omitempty" json:"indexers,omitempty"`
	RSSFeeds       []core.RSSFeed           `yaml:"rss_feeds,omitempty" json:"rss_feeds,omitempty"`
	RSSRules       []core.RSSRule           `yaml:"rss_rules,omitempty" json:"rss_rules,omitempty"`
	Daemon         DaemonConfig             `yaml:"daemon" json:"daemon"`
	Safety         SafetyConfig             `yaml:"safety" json:"safety"`
}

// DefaultConfigPath resolves $BIT_CONFIG or ~/.config/bit/config.yaml.
func DefaultConfigPath() string {
	if env := strings.TrimSpace(os.Getenv("BIT_CONFIG")); env != "" {
		return env
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return "config.yaml"
	}
	return filepath.Join(home, ".config", "bit", "config.yaml")
}

// Default returns a ready-to-run standalone configuration with the built-in native engine.
func Default() *Config {
	home, _ := os.UserHomeDir()
	if home == "" {
		home = "."
	}
	stateDir := filepath.Join(home, ".local", "share", "bit")
	downloadDir := filepath.Join(home, "Downloads", "bit")
	return &Config{
		DefaultProfile: "native",
		Profiles: map[string]ProfileConfig{
			"native": {
				Kind:        core.BackendNative,
				URL:         "http://127.0.0.1:19090",
				SavePath:    downloadDir,
				DataDir:     stateDir,
				Description: "Built-in pure-Go BitTorrent engine (for public BT and streaming; private trackers auto-blocked)",
			},
		},
		Daemon: DaemonConfig{
			ListenAddr:     "127.0.0.1:19090",
			SocketPath:     filepath.Join(stateDir, "bitd.sock"),
			StateDir:       stateDir,
			DownloadDir:    downloadDir,
			TorrentPort:    42069,
			RSSPollMinutes: 15,
		},
		Safety: SafetyConfig{
			EnforcePTGuard:       true,
			RedactPasskeys:       true,
			RequireDeleteConfirm: true,
			ProtectedTags:        []string{"hr", "keep", "pt-perm"},
		},
	}
}

var envPlaceholderRe = regexp.MustCompile(`\$\{([A-Za-z_][A-Za-z0-9_]*)\}`)

// Load reads a YAML configuration file, expanding ${ENV_VAR} references.
// When the file does not exist, Default() is returned without error.
func Load(path string) (*Config, error) {
	if path == "" {
		path = DefaultConfigPath()
	}
	data, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return Default(), nil
		}
		return nil, fmt.Errorf("read config %s: %w", path, err)
	}
	expanded := envPlaceholderRe.ReplaceAllStringFunc(string(data), func(match string) string {
		key := match[2 : len(match)-1]
		if val, ok := os.LookupEnv(key); ok {
			return val
		}
		return ""
	})

	cfg := Default()
	// Clear default profiles before unmarshaling only if user defines profiles.
	var probe struct {
		Profiles map[string]ProfileConfig `yaml:"profiles"`
	}
	if err := yaml.Unmarshal([]byte(expanded), &probe); err != nil {
		return nil, fmt.Errorf("parse config %s: %w", path, err)
	}
	if len(probe.Profiles) > 0 {
		cfg.Profiles = make(map[string]ProfileConfig)
	}
	if err := yaml.Unmarshal([]byte(expanded), cfg); err != nil {
		return nil, fmt.Errorf("unmarshal config %s: %w", path, err)
	}
	if cfg.DefaultProfile == "" {
		if _, ok := cfg.Profiles["native"]; ok {
			cfg.DefaultProfile = "native"
		} else {
			for name := range cfg.Profiles {
				cfg.DefaultProfile = name
				break
			}
		}
	}
	expandTildePaths(cfg)
	return cfg, nil
}

// Save writes cfg to path with 0600 permissions to protect credentials.
func Save(path string, cfg *Config) error {
	if path == "" {
		path = DefaultConfigPath()
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	data, err := yaml.Marshal(cfg)
	if err != nil {
		return err
	}
	return os.WriteFile(path, data, 0o600)
}

// WhitelistedProfileNames returns all configured profiles allowed for private tracker torrents.
func (c *Config) WhitelistedProfileNames() []string {
	// Prefer qBittorrent -> Transmission -> Deluge -> rTorrent -> others for predictable routing.
	order := []core.BackendKind{
		core.BackendQBittorrent,
		core.BackendTransmission,
		core.BackendDeluge,
		core.BackendRTorrent,
	}
	out := make([]string, 0)
	seen := make(map[string]bool)
	for _, kind := range order {
		for name, p := range c.Profiles {
			if p.Kind == kind && p.IsPTWhitelisted() && !seen[name] {
				out = append(out, name)
				seen[name] = true
			}
		}
	}
	for name, p := range c.Profiles {
		if p.IsPTWhitelisted() && !seen[name] {
			out = append(out, name)
			seen[name] = true
		}
	}
	return out
}

func expandTildePaths(cfg *Config) {
	home, err := os.UserHomeDir()
	if err != nil || home == "" {
		return
	}
	expand := func(p string) string {
		if p == "~" {
			return home
		}
		if strings.HasPrefix(p, "~/") {
			return filepath.Join(home, p[2:])
		}
		return p
	}
	cfg.Daemon.StateDir = expand(cfg.Daemon.StateDir)
	cfg.Daemon.DownloadDir = expand(cfg.Daemon.DownloadDir)
	cfg.Daemon.SocketPath = expand(cfg.Daemon.SocketPath)
	for k, p := range cfg.Profiles {
		p.SavePath = expand(p.SavePath)
		p.DataDir = expand(p.DataDir)
		cfg.Profiles[k] = p
	}
	for i := range cfg.RoutingRules {
		cfg.RoutingRules[i].SavePath = expand(cfg.RoutingRules[i].SavePath)
	}
}
