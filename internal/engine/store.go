package engine

import (
	"encoding/json"
	"os"
	"path/filepath"

	"github.com/Boulea7/bit/internal/core"
)

type persistedTorrent struct {
	Hash             string      `json:"hash"`
	Name             string      `json:"name"`
	Source           string      `json:"source,omitempty"`
	TorrentFile      string      `json:"torrent_file,omitempty"`
	SavePath         string      `json:"save_path"`
	Category         string      `json:"category,omitempty"`
	Tags             []string    `json:"tags,omitempty"`
	Stopped          bool        `json:"stopped"`
	Sequential       bool        `json:"sequential"`
	FirstLastPrio    bool        `json:"first_last_prio"`
	ForceStart       bool        `json:"force_start"`
	SuperSeeding     bool        `json:"super_seeding"`
	AutoTMM          bool        `json:"auto_tmm"`
	Priority         int         `json:"priority"`
	DownloadLimit    int64       `json:"download_limit"`
	UploadLimit      int64       `json:"upload_limit"`
	RatioLimit       float64     `json:"ratio_limit"`
	SeedingTimeLimit int64       `json:"seeding_time_limit"`
	AddedAt          int64       `json:"added_at"`
	CompletedAt      int64       `json:"completed_at"`
	SeedingSeconds   int64       `json:"seeding_seconds"`
	Private          bool        `json:"private"`
	Comment          string      `json:"comment,omitempty"`
	FilePriorities   map[int]int `json:"file_priorities,omitempty"`
	ExtraTrackers    [][]string  `json:"extra_trackers,omitempty"`
}

type persistedState struct {
	Torrents      map[string]*persistedTorrent `json:"torrents"`
	Categories    map[string]core.Category     `json:"categories"`
	Tags          []string                     `json:"tags"`
	DownloadLimit int64                        `json:"download_limit"`
	UploadLimit   int64                        `json:"upload_limit"`
	AltDownLimit  int64                        `json:"alt_down_limit"`
	AltUpLimit    int64                        `json:"alt_up_limit"`
	AltSpeed      bool                         `json:"alt_speed"`
	Preferences   map[string]any               `json:"preferences"`
}

func newEmptyState() *persistedState {
	return &persistedState{
		Torrents:     make(map[string]*persistedTorrent),
		Categories:   make(map[string]core.Category),
		Tags:         make([]string, 0),
		AltDownLimit: 512 * 1024,
		AltUpLimit:   256 * 1024,
		Preferences:  make(map[string]any),
	}
}

func loadState(path string) (*persistedState, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return newEmptyState(), nil
		}
		return nil, err
	}
	st := newEmptyState()
	if err := json.Unmarshal(data, st); err != nil {
		return nil, err
	}
	if st.Torrents == nil {
		st.Torrents = make(map[string]*persistedTorrent)
	}
	if st.Categories == nil {
		st.Categories = make(map[string]core.Category)
	}
	if st.Preferences == nil {
		st.Preferences = make(map[string]any)
	}
	return st, nil
}

func saveState(path string, st *persistedState) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	data, err := json.MarshalIndent(st, "", "  ")
	if err != nil {
		return err
	}
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}
