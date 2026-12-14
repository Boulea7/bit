package daemon

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/engine"
)

// Server exposes the native BitTorrent engine over a local HTTP control plane and media streamer.
type Server struct {
	eng        *engine.NativeEngine
	authToken  string
	httpServer *http.Server
	mux        *http.ServeMux
}

// NewServer creates a local control-plane server backed by eng.
func NewServer(eng *engine.NativeEngine, authToken string) *Server {
	s := &Server{
		eng:       eng,
		authToken: authToken,
		mux:       http.NewServeMux(),
	}
	s.registerRoutes()
	s.httpServer = &http.Server{
		Handler:           s.withAuth(s.mux),
		ReadHeaderTimeout: 10 * time.Second,
	}
	return s
}

// Handler returns the HTTP handler for httptest or embedded mounting.
func (s *Server) Handler() http.Handler {
	return s.withAuth(s.mux)
}

// ListenAndServe starts serving on TCP listenAddr and optionally a Unix socket path.
func (s *Server) ListenAndServe(ctx context.Context, listenAddr, socketPath string) error {
	ln, err := net.Listen("tcp", listenAddr)
	if err != nil {
		return err
	}
	defer ln.Close()

	var unixLn net.Listener
	if socketPath != "" {
		_ = os.Remove(socketPath)
		if uln, uErr := net.Listen("unix", socketPath); uErr == nil {
			unixLn = uln
			defer func() {
				unixLn.Close()
				_ = os.Remove(socketPath)
			}()
			go func() {
				_ = s.httpServer.Serve(unixLn)
			}()
		}
	}

	errCh := make(chan error, 1)
	go func() {
		if err := s.httpServer.Serve(ln); err != nil && err != http.ErrServerClosed {
			errCh <- err
		}
		close(errCh)
	}()

	select {
	case <-ctx.Done():
		shutCtx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		return s.httpServer.Shutdown(shutCtx)
	case err := <-errCh:
		return err
	}
}

func (s *Server) withAuth(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if s.authToken != "" && r.URL.Path != "/api/v1/health" {
			got := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
			if got != s.authToken {
				writeJSONError(w, http.StatusUnauthorized, &core.AppError{
					Code:    core.ErrCodeAuthFailed,
					Message: "invalid daemon bearer token",
				})
				return
			}
		}
		next.ServeHTTP(w, r)
	})
}

func (s *Server) registerRoutes() {
	s.mux.HandleFunc("/api/v1/health", s.handleHealth)
	s.mux.HandleFunc("/api/v1/stats", s.handleStats)
	s.mux.HandleFunc("/api/v1/capabilities", s.handleCapabilities)
	s.mux.HandleFunc("/api/v1/torrents", s.handleTorrents)
	s.mux.HandleFunc("/api/v1/torrents/action", s.handleAction)
	s.mux.HandleFunc("/api/v1/torrents/", s.handleTorrentSubresource)
	s.mux.HandleFunc("/api/v1/categories", s.handleCategories)
	s.mux.HandleFunc("/api/v1/tags", s.handleTags)
	s.mux.HandleFunc("/api/v1/limits", s.handleGlobalLimits)
	s.mux.HandleFunc("/api/v1/alt-speed", s.handleAltSpeed)
	s.mux.HandleFunc("/api/v1/ban-peers", s.handleBanPeers)
	s.mux.HandleFunc("/api/v1/preferences", s.handlePreferences)
	s.mux.HandleFunc("/api/v1/logs", s.handleLogs)
	s.mux.HandleFunc("/api/v1/stream/", s.handleStream)
	s.mux.HandleFunc("/api/v1/events", s.handleEvents)
}

func (s *Server) handleHealth(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, map[string]any{
		"status":  "ok",
		"backend": core.BackendNative,
		"profile": s.eng.Name(),
	})
}

func (s *Server) handleStats(w http.ResponseWriter, r *http.Request) {
	stats, err := s.eng.GetTransferStats(r.Context())
	if err != nil {
		writeErr(w, err)
		return
	}
	writeJSON(w, http.StatusOK, stats)
}

func (s *Server) handleCapabilities(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.eng.Capabilities())
}

type addPayload struct {
	core.AddOptions
	TorrentBase64 string `json:"torrent_base64,omitempty"`
}

func (s *Server) handleTorrents(w http.ResponseWriter, r *http.Request) {
	switch r.Method {
	case http.MethodGet:
		q := r.URL.Query()
		limit, _ := strconv.Atoi(q.Get("limit"))
		offset, _ := strconv.Atoi(q.Get("offset"))
		filter := core.ListFilter{
			State:    q.Get("state"),
			Category: q.Get("category"),
			Tag:      q.Get("tag"),
			Query:    q.Get("query"),
			Sort:     q.Get("sort"),
			Reverse:  q.Get("reverse") == "true",
			Limit:    limit,
			Offset:   offset,
		}
		if hashes := q.Get("hashes"); hashes != "" {
			filter.Hashes = strings.Split(hashes, ",")
		}
		items, err := s.eng.ListTorrents(r.Context(), filter)
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, items)
	case http.MethodPost:
		var req addPayload
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			writeJSONError(w, http.StatusBadRequest, err)
			return
		}
		if req.TorrentBase64 != "" {
			raw, err := base64.StdEncoding.DecodeString(req.TorrentBase64)
			if err != nil {
				writeJSONError(w, http.StatusBadRequest, err)
				return
			}
			req.AddOptions.TorrentBytes = raw
		}
		res, err := s.eng.AddTorrent(r.Context(), req.AddOptions)
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusCreated, res)
	default:
		w.WriteHeader(http.StatusMethodNotAllowed)
	}
}

func (s *Server) handleTorrentSubresource(w http.ResponseWriter, r *http.Request) {
	rel := strings.TrimPrefix(r.URL.Path, "/api/v1/torrents/")
	parts := strings.Split(strings.Trim(rel, "/"), "/")
	if len(parts) == 0 || parts[0] == "" {
		w.WriteHeader(http.StatusNotFound)
		return
	}
	hash := parts[0]
	sub := ""
	if len(parts) > 1 {
		sub = parts[1]
	}

	switch sub {
	case "":
		switch r.Method {
		case http.MethodGet:
			t, err := s.eng.GetTorrent(r.Context(), hash)
			if err != nil {
				writeErr(w, err)
				return
			}
			writeJSON(w, http.StatusOK, t)
		case http.MethodDelete:
			delFiles := r.URL.Query().Get("delete_files") == "true"
			if err := s.eng.RemoveTorrents(r.Context(), []string{hash}, delFiles); err != nil {
				writeErr(w, err)
				return
			}
			writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
		default:
			w.WriteHeader(http.StatusMethodNotAllowed)
		}
	case "files":
		files, err := s.eng.GetFiles(r.Context(), hash)
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, files)
	case "trackers":
		tr, err := s.eng.GetTrackers(r.Context(), hash)
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, tr)
	case "peers":
		peers, err := s.eng.GetPeers(r.Context(), hash)
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, peers)
	case "pieces":
		pieces, err := s.eng.GetPieceStates(r.Context(), hash)
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, pieces)
	default:
		w.WriteHeader(http.StatusNotFound)
	}
}

type actionRequest struct {
	Op          string            `json:"op"`
	Hashes      []string          `json:"hashes,omitempty"`
	Hash        string            `json:"hash,omitempty"`
	DeleteFiles bool              `json:"delete_files,omitempty"`
	Location    string            `json:"location,omitempty"`
	Name        string            `json:"name,omitempty"`
	OldPath     string            `json:"old_path,omitempty"`
	NewPath     string            `json:"new_path,omitempty"`
	Queue       core.QueueAction  `json:"queue,omitempty"`
	Limits      core.LimitOptions `json:"limits,omitempty"`
	Flags       core.FlagOptions  `json:"flags,omitempty"`
	FileIndices []int             `json:"file_indices,omitempty"`
	Priority    core.FilePriority `json:"priority,omitempty"`
	Category    string            `json:"category,omitempty"`
	Tags        []string          `json:"tags,omitempty"`
	URLs        []string          `json:"urls,omitempty"`
	OrigURL     string            `json:"orig_url,omitempty"`
	NewURL      string            `json:"new_url,omitempty"`
}

func (s *Server) handleAction(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	var req actionRequest
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeJSONError(w, http.StatusBadRequest, err)
		return
	}
	var err error
	switch req.Op {
	case "start":
		err = s.eng.StartTorrents(r.Context(), req.Hashes)
	case "stop":
		err = s.eng.StopTorrents(r.Context(), req.Hashes)
	case "remove":
		err = s.eng.RemoveTorrents(r.Context(), req.Hashes, req.DeleteFiles)
	case "recheck":
		err = s.eng.RecheckTorrents(r.Context(), req.Hashes)
	case "reannounce":
		err = s.eng.ReannounceTorrents(r.Context(), req.Hashes)
	case "location":
		err = s.eng.SetLocation(r.Context(), req.Hashes, req.Location)
	case "rename":
		err = s.eng.RenameTorrent(r.Context(), req.Hash, req.Name)
	case "rename_file":
		err = s.eng.RenameFile(r.Context(), req.Hash, req.OldPath, req.NewPath)
	case "queue":
		err = s.eng.SetQueuePriority(r.Context(), req.Hashes, req.Queue)
	case "limits":
		err = s.eng.SetTorrentLimits(r.Context(), req.Hashes, req.Limits)
	case "flags":
		err = s.eng.SetTorrentFlags(r.Context(), req.Hashes, req.Flags)
	case "file_prio":
		err = s.eng.SetFilePriority(r.Context(), req.Hash, req.FileIndices, req.Priority)
	case "set_category":
		err = s.eng.SetCategory(r.Context(), req.Hashes, req.Category)
	case "add_tags":
		err = s.eng.AddTags(r.Context(), req.Hashes, req.Tags)
	case "remove_tags":
		err = s.eng.RemoveTags(r.Context(), req.Hashes, req.Tags)
	case "add_trackers":
		err = s.eng.AddTrackers(r.Context(), req.Hash, req.URLs)
	case "edit_tracker":
		err = s.eng.EditTracker(r.Context(), req.Hash, req.OrigURL, req.NewURL)
	case "remove_trackers":
		err = s.eng.RemoveTrackers(r.Context(), req.Hash, req.URLs)
	default:
		writeJSONError(w, http.StatusBadRequest, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "unknown action op: " + req.Op})
		return
	}
	if err != nil {
		writeErr(w, err)
		return
	}
	writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
}

func (s *Server) handleCategories(w http.ResponseWriter, r *http.Request) {
	switch r.Method {
	case http.MethodGet:
		cats, err := s.eng.ListCategories(r.Context())
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, cats)
	case http.MethodPost:
		var req struct {
			Action   string   `json:"action"` // create, edit, remove
			Name     string   `json:"name"`
			SavePath string   `json:"save_path"`
			Names    []string `json:"names"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			writeJSONError(w, http.StatusBadRequest, err)
			return
		}
		var err error
		switch req.Action {
		case "remove":
			err = s.eng.RemoveCategories(r.Context(), req.Names)
		case "edit":
			err = s.eng.EditCategory(r.Context(), req.Name, req.SavePath)
		default:
			err = s.eng.CreateCategory(r.Context(), req.Name, req.SavePath)
		}
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
	default:
		w.WriteHeader(http.StatusMethodNotAllowed)
	}
}

func (s *Server) handleTags(w http.ResponseWriter, r *http.Request) {
	switch r.Method {
	case http.MethodGet:
		tags, err := s.eng.ListTags(r.Context())
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, tags)
	case http.MethodPost:
		var req struct {
			Action string   `json:"action"` // create, delete
			Tags   []string `json:"tags"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			writeJSONError(w, http.StatusBadRequest, err)
			return
		}
		var err error
		if req.Action == "delete" {
			err = s.eng.DeleteTags(r.Context(), req.Tags)
		} else {
			err = s.eng.CreateTags(r.Context(), req.Tags)
		}
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
	default:
		w.WriteHeader(http.StatusMethodNotAllowed)
	}
}

func (s *Server) handleGlobalLimits(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	var req core.GlobalLimitOptions
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeJSONError(w, http.StatusBadRequest, err)
		return
	}
	if err := s.eng.SetGlobalLimits(r.Context(), req); err != nil {
		writeErr(w, err)
		return
	}
	writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
}

func (s *Server) handleAltSpeed(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	enabled, err := s.eng.ToggleAltSpeed(r.Context())
	if err != nil {
		writeErr(w, err)
		return
	}
	writeJSON(w, http.StatusOK, map[string]bool{"alt_speed_enabled": enabled})
}

func (s *Server) handleBanPeers(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	var req struct {
		Peers []string `json:"peers"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeJSONError(w, http.StatusBadRequest, err)
		return
	}
	if err := s.eng.BanPeers(r.Context(), req.Peers); err != nil {
		writeErr(w, err)
		return
	}
	writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
}

func (s *Server) handlePreferences(w http.ResponseWriter, r *http.Request) {
	switch r.Method {
	case http.MethodGet:
		prefs, err := s.eng.GetPreferences(r.Context())
		if err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, prefs)
	case http.MethodPost:
		var prefs map[string]any
		if err := json.NewDecoder(r.Body).Decode(&prefs); err != nil {
			writeJSONError(w, http.StatusBadRequest, err)
			return
		}
		if err := s.eng.SetPreferences(r.Context(), prefs); err != nil {
			writeErr(w, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
	default:
		w.WriteHeader(http.StatusMethodNotAllowed)
	}
}

func (s *Server) handleLogs(w http.ResponseWriter, r *http.Request) {
	limit, _ := strconv.Atoi(r.URL.Query().Get("limit"))
	logs, err := s.eng.GetLogs(r.Context(), limit)
	if err != nil {
		writeErr(w, err)
		return
	}
	writeJSON(w, http.StatusOK, logs)
}

func (s *Server) handleStream(w http.ResponseWriter, r *http.Request) {
	rel := strings.TrimPrefix(r.URL.Path, "/api/v1/stream/")
	parts := strings.Split(strings.Trim(rel, "/"), "/")
	if len(parts) != 2 {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	idx, err := strconv.Atoi(parts[1])
	if err != nil {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	reader, filename, _, err := s.eng.OpenFileReader(parts[0], idx)
	if err != nil {
		writeErr(w, err)
		return
	}
	defer reader.Close()
	http.ServeContent(w, r, filename, time.Now(), reader)
}

func (s *Server) handleEvents(w http.ResponseWriter, r *http.Request) {
	flusher, ok := w.(http.Flusher)
	if !ok {
		http.Error(w, "streaming unsupported", http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", "text/event-stream")
	w.Header().Set("Cache-Control", "no-cache")
	w.Header().Set("Connection", "keep-alive")

	ticker := time.NewTicker(1 * time.Second)
	defer ticker.Stop()

	sendSnapshot := func() {
		items, err := s.eng.ListTorrents(r.Context(), core.ListFilter{})
		if err != nil {
			return
		}
		b, _ := json.Marshal(items)
		_, _ = fmt.Fprintf(w, "event: snapshot\ndata: %s\n\n", b)
		flusher.Flush()
	}

	sendSnapshot()
	for {
		select {
		case <-r.Context().Done():
			return
		case <-ticker.C:
			sendSnapshot()
		}
	}
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

func writeErr(w http.ResponseWriter, err error) {
	status := http.StatusInternalServerError
	if core.IsCode(err, core.ErrCodeNotFound) {
		status = http.StatusNotFound
	} else if core.IsCode(err, core.ErrCodePTBlocked) {
		status = http.StatusForbidden
	} else if core.IsCode(err, core.ErrCodeInvalidInput) {
		status = http.StatusBadRequest
	} else if core.IsCode(err, core.ErrCodeUnsupported) {
		status = http.StatusNotImplemented
	}
	writeJSONError(w, status, err)
}

func writeJSONError(w http.ResponseWriter, status int, err error) {
	if appErr, ok := err.(*core.AppError); ok {
		writeJSON(w, status, appErr)
		return
	}
	writeJSON(w, status, &core.AppError{
		Code:    core.ErrCodeBackendError,
		Message: core.RedactString(err.Error()),
	})
}
