package search

import (
	"bytes"
	"context"
	"encoding/json"
	"encoding/xml"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
)

// searchTorrentCSV queries a TorrentCSV-compatible JSON search API.
func searchTorrentCSV(ctx context.Context, client *http.Client, idx config.IndexerConfig, query string, limit int) ([]core.SearchResult, error) {
	base := idx.URL
	if base == "" {
		base = "https://torrents-csv.com/service/search"
	}
	u, err := url.Parse(base)
	if err != nil {
		return nil, err
	}
	q := u.Query()
	q.Set("q", query)
	if limit > 0 {
		q.Set("size", strconv.Itoa(limit))
	}
	u.RawQuery = q.Encode()

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u.String(), nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "bit/0.1")
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return nil, fmt.Errorf("torrentcsv %s returned HTTP %d", idx.Name, resp.StatusCode)
	}

	var payload struct {
		Torrents []struct {
			Infohash  string `json:"infohash"`
			Name      string `json:"name"`
			SizeBytes int64  `json:"size_bytes"`
			Seeders   int    `json:"seeders"`
			Leechers  int    `json:"leechers"`
			Created   int64  `json:"created_unix"`
		} `json:"torrents"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 5<<20)).Decode(&payload); err != nil {
		return nil, err
	}

	out := make([]core.SearchResult, 0, len(payload.Torrents))
	for _, it := range payload.Torrents {
		h := strings.ToLower(strings.TrimSpace(it.Infohash))
		if h == "" {
			continue
		}
		res := core.SearchResult{
			Title:      it.Name,
			Indexer:    idx.Name,
			SourceType: "torrentcsv",
			InfoHash:   h,
			MagnetURI:  fmt.Sprintf("magnet:?xt=urn:btih:%s&dn=%s", h, url.QueryEscape(it.Name)),
			Size:       it.SizeBytes,
			Seeders:    it.Seeders,
			Leechers:   it.Leechers,
		}
		if it.Created > 0 {
			ts := time.Unix(it.Created, 0).UTC()
			res.PublishedAt = &ts
		}
		out = append(out, res)
	}
	return out, nil
}

// searchBitmagnet queries a self-hosted Bitmagnet DHT indexer GraphQL endpoint.
func searchBitmagnet(ctx context.Context, client *http.Client, idx config.IndexerConfig, query string, limit int) ([]core.SearchResult, error) {
	if limit <= 0 {
		limit = 25
	}
	gql := map[string]any{
		"query": `query Search($q: String!, $limit: Int!) {
			torrentContent {
				search(queryString: $q, limit: $limit) {
					items {
						infoHash
						title
						seeders
						leechers
						publishedAt
						torrent { name size magnetUri }
					}
				}
			}
		}`,
		"variables": map[string]any{"q": query, "limit": limit},
	}
	body, _ := json.Marshal(gql)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, idx.URL, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return nil, fmt.Errorf("bitmagnet %s returned HTTP %d", idx.Name, resp.StatusCode)
	}

	var decoded struct {
		Data struct {
			TorrentContent struct {
				Search struct {
					Items []struct {
						InfoHash    string `json:"infoHash"`
						Title       string `json:"title"`
						Seeders     int    `json:"seeders"`
						Leechers    int    `json:"leechers"`
						PublishedAt string `json:"publishedAt"`
						Torrent     struct {
							Name      string `json:"name"`
							Size      int64  `json:"size"`
							MagnetURI string `json:"magnetUri"`
						} `json:"torrent"`
					} `json:"items"`
				} `json:"search"`
			} `json:"torrentContent"`
		} `json:"data"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 5<<20)).Decode(&decoded); err != nil {
		return nil, err
	}
	out := make([]core.SearchResult, 0, len(decoded.Data.TorrentContent.Search.Items))
	for _, it := range decoded.Data.TorrentContent.Search.Items {
		title := it.Torrent.Name
		if title == "" {
			title = it.Title
		}
		res := core.SearchResult{
			Title:      title,
			Indexer:    idx.Name,
			SourceType: "bitmagnet",
			InfoHash:   strings.ToLower(it.InfoHash),
			MagnetURI:  it.Torrent.MagnetURI,
			Size:       it.Torrent.Size,
			Seeders:    it.Seeders,
			Leechers:   it.Leechers,
		}
		if t, err := time.Parse(time.RFC3339, it.PublishedAt); err == nil {
			res.PublishedAt = &t
		}
		out = append(out, res)
	}
	return out, nil
}

// searchNyaaRSS queries Nyaa-compatible RSS feeds (popular for anime and Japanese BDMV releases).
func searchNyaaRSS(ctx context.Context, client *http.Client, idx config.IndexerConfig, query string) ([]core.SearchResult, error) {
	base := idx.URL
	if base == "" {
		base = "https://nyaa.si/"
	}
	u, err := url.Parse(base)
	if err != nil {
		return nil, err
	}
	q := u.Query()
	q.Set("page", "rss")
	q.Set("q", query)
	u.RawQuery = q.Encode()

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u.String(), nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "bit/0.1")
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return nil, fmt.Errorf("nyaa %s returned HTTP %d", idx.Name, resp.StatusCode)
	}
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 5<<20))
	if err != nil {
		return nil, err
	}

	var feed struct {
		Channel struct {
			Items []struct {
				Title    string `xml:"title"`
				Link     string `xml:"link"`
				GUID     string `xml:"guid"`
				PubDate  string `xml:"pubDate"`
				Seeders  int    `xml:"seeders"`
				Leechers int    `xml:"leechers"`
				InfoHash string `xml:"infoHash"`
				SizeStr  string `xml:"size"`
				Category string `xml:"category"`
			} `xml:"item"`
		} `xml:"channel"`
	}
	if err := xml.Unmarshal(raw, &feed); err != nil {
		return nil, err
	}

	out := make([]core.SearchResult, 0, len(feed.Channel.Items))
	for _, it := range feed.Channel.Items {
		h := strings.ToLower(strings.TrimSpace(it.InfoHash))
		mag := ""
		if h != "" {
			mag = fmt.Sprintf("magnet:?xt=urn:btih:%s&dn=%s", h, url.QueryEscape(it.Title))
		}
		res := core.SearchResult{
			Title:       it.Title,
			Indexer:     idx.Name,
			SourceType:  "nyaa",
			InfoHash:    h,
			MagnetURI:   mag,
			DownloadURL: it.Link,
			DetailsURL:  it.GUID,
			Size:        parseHumanSize(it.SizeStr),
			Seeders:     it.Seeders,
			Leechers:    it.Leechers,
			Category:    it.Category,
		}
		if t, err := parseRSSDate(it.PubDate); err == nil {
			res.PublishedAt = &t
		}
		out = append(out, res)
	}
	return out, nil
}

func parseHumanSize(s string) int64 {
	fields := strings.Fields(strings.TrimSpace(s))
	if len(fields) != 2 {
		return 0
	}
	v, err := strconv.ParseFloat(fields[0], 64)
	if err != nil {
		return 0
	}
	switch strings.ToUpper(fields[1]) {
	case "B":
		return int64(v)
	case "KIB", "KB":
		return int64(v * 1024)
	case "MIB", "MB":
		return int64(v * 1024 * 1024)
	case "GIB", "GB":
		return int64(v * 1024 * 1024 * 1024)
	case "TIB", "TB":
		return int64(v * 1024 * 1024 * 1024 * 1024)
	default:
		return 0
	}
}
