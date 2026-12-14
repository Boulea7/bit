package search

import (
	"context"
	"net/http"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/release"
)

// QueryOptions controls multi-indexer search, filtering, and Agent-oriented ranking.
type QueryOptions struct {
	Query            string
	Category         string
	Indexers         []string
	PreferResolution string
	PreferSource     string
	PreferCodec      string
	FreeleechOnly    bool
	FreeleechBonus   bool
	MinSeeders       int
	MinSizeBytes     int64
	MaxSizeBytes     int64
	Limit            int
	RedactSecrets    bool
}

// SearchResponse bundles ranked results along with per-indexer errors for transparency.
type SearchResponse struct {
	Query   string              `json:"query"`
	Total   int                 `json:"total"`
	Results []core.SearchResult `json:"results"`
	Errors  map[string]string   `json:"errors,omitempty"`
}

// Aggregator queries configured indexers and optional remote backend search plugins concurrently.
type Aggregator struct {
	indexers       []config.IndexerConfig
	remoteBackends []core.RemoteSearchBackend
	httpClient     *http.Client
}

// NewAggregator creates a parallel multi-source search aggregator.
func NewAggregator(indexers []config.IndexerConfig, remoteBackends ...core.RemoteSearchBackend) *Aggregator {
	return &Aggregator{
		indexers:       indexers,
		remoteBackends: remoteBackends,
		httpClient:     &http.Client{Timeout: 15 * time.Second},
	}
}

// Search runs all enabled sources concurrently, deduplicates by infohash, parses media metadata, and ranks hits.
func (a *Aggregator) Search(ctx context.Context, opts QueryOptions) (*SearchResponse, error) {
	if strings.TrimSpace(opts.Query) == "" {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "search query is required"}
	}
	if opts.Limit <= 0 {
		opts.Limit = 25
	}

	filterIdx := make(map[string]bool, len(opts.Indexers))
	for _, name := range opts.Indexers {
		filterIdx[strings.ToLower(strings.TrimSpace(name))] = true
	}

	var (
		mu      sync.Mutex
		wg      sync.WaitGroup
		rawHits []core.SearchResult
		errs    = make(map[string]string)
	)

	for _, idx := range a.indexers {
		if !idx.Enabled {
			continue
		}
		if len(filterIdx) > 0 && !filterIdx[strings.ToLower(idx.Name)] {
			continue
		}
		idxCopy := idx
		wg.Add(1)
		go func() {
			defer wg.Done()
			var hits []core.SearchResult
			var err error
			switch strings.ToLower(idxCopy.Type) {
			case "torznab", "newznab", "jackett":
				hits, err = searchTorznab(ctx, a.httpClient, idxCopy, opts.Query, opts.Category)
			case "prowlarr":
				hits, err = searchProwlarr(ctx, a.httpClient, idxCopy, opts.Query)
			case "torrentcsv":
				hits, err = searchTorrentCSV(ctx, a.httpClient, idxCopy, opts.Query, opts.Limit)
			case "bitmagnet":
				hits, err = searchBitmagnet(ctx, a.httpClient, idxCopy, opts.Query, opts.Limit)
			case "nyaa":
				hits, err = searchNyaaRSS(ctx, a.httpClient, idxCopy, opts.Query)
			default:
				return
			}
			mu.Lock()
			defer mu.Unlock()
			if err != nil {
				errs[idxCopy.Name] = core.RedactString(err.Error())
				return
			}
			rawHits = append(rawHits, hits...)
		}()
	}

	for _, rb := range a.remoteBackends {
		if rb == nil {
			continue
		}
		backend := rb
		wg.Add(1)
		go func() {
			defer wg.Done()
			hits, err := backend.SearchRemote(ctx, opts.Query, opts.Category, opts.Limit)
			mu.Lock()
			defer mu.Unlock()
			if err != nil {
				errs["remote-search"] = core.RedactString(err.Error())
				return
			}
			rawHits = append(rawHits, hits...)
		}()
	}

	wg.Wait()

	// Deduplicate by lowercase InfoHash when available; keep higher-seeder or freeleech hit.
	byHash := make(map[string]core.SearchResult)
	noHash := make([]core.SearchResult, 0)
	for _, h := range rawHits {
		if h.InfoHash == "" {
			noHash = append(noHash, h)
			continue
		}
		key := strings.ToLower(h.InfoHash)
		existing, ok := byHash[key]
		if !ok || h.Seeders > existing.Seeders || (h.Freeleech && !existing.Freeleech) {
			byHash[key] = h
		}
	}

	merged := make([]core.SearchResult, 0, len(byHash)+len(noHash))
	for _, h := range byHash {
		merged = append(merged, h)
	}
	merged = append(merged, noHash...)

	prefs := release.ScorePreferences{
		PreferResolution: opts.PreferResolution,
		PreferSource:     opts.PreferSource,
		PreferCodec:      opts.PreferCodec,
		FreeleechBonus:   opts.FreeleechBonus,
		MinSeeders:       opts.MinSeeders,
	}

	filtered := make([]core.SearchResult, 0, len(merged))
	for i := range merged {
		h := merged[i]
		h.Release = release.Parse(h.Title)
		if opts.MinSeeders > 0 && h.Seeders < opts.MinSeeders {
			continue
		}
		if opts.FreeleechOnly && !h.Freeleech {
			continue
		}
		if opts.MinSizeBytes > 0 && h.Size > 0 && h.Size < opts.MinSizeBytes {
			continue
		}
		if opts.MaxSizeBytes > 0 && h.Size > opts.MaxSizeBytes {
			continue
		}
		h.Score, h.ScoreReasons = release.Score(&h, prefs)
		if opts.RedactSecrets {
			h.MagnetURI = core.RedactMagnet(h.MagnetURI)
			h.DownloadURL = core.RedactURL(h.DownloadURL)
			h.DetailsURL = core.RedactURL(h.DetailsURL)
		}
		filtered = append(filtered, h)
	}

	sort.Slice(filtered, func(i, j int) bool {
		if filtered[i].Score != filtered[j].Score {
			return filtered[i].Score > filtered[j].Score
		}
		return filtered[i].Seeders > filtered[j].Seeders
	})

	total := len(filtered)
	if len(filtered) > opts.Limit {
		filtered = filtered[:opts.Limit]
	}

	resp := &SearchResponse{
		Query:   opts.Query,
		Total:   total,
		Results: filtered,
	}
	if len(errs) > 0 {
		resp.Errors = errs
	}
	return resp, nil
}
