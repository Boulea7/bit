package search

import (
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
	"github.com/Boulea7/bit/internal/torrentmeta"
)

type torznabRSS struct {
	Channel struct {
		Items []torznabItem `xml:"item"`
	} `xml:"channel"`
}

type torznabItem struct {
	Title     string `xml:"title"`
	GUID      string `xml:"guid"`
	Link      string `xml:"link"`
	Comments  string `xml:"comments"`
	PubDate   string `xml:"pubDate"`
	Size      int64  `xml:"size"`
	Category  string `xml:"category"`
	Enclosure struct {
		URL    string `xml:"url,attr"`
		Length int64  `xml:"length,attr"`
		Type   string `xml:"type,attr"`
	} `xml:"enclosure"`
	Attrs []struct {
		Name  string `xml:"name,attr"`
		Value string `xml:"value,attr"`
	} `xml:"attr"`
}

// searchTorznab queries a Torznab / Newznab endpoint (Prowlarr or Jackett compatible).
func searchTorznab(ctx context.Context, client *http.Client, idx config.IndexerConfig, query, category string) ([]core.SearchResult, error) {
	u, err := url.Parse(idx.URL)
	if err != nil {
		return nil, err
	}
	q := u.Query()
	q.Set("t", "search")
	q.Set("q", query)
	if category != "" && !strings.EqualFold(category, "all") {
		q.Set("cat", category)
	}
	if idx.APIKey != "" {
		q.Set("apikey", idx.APIKey)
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
		return nil, fmt.Errorf("torznab %s returned HTTP %d", idx.Name, resp.StatusCode)
	}
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 10<<20))
	if err != nil {
		return nil, err
	}

	var feed torznabRSS
	if err := xml.Unmarshal(raw, &feed); err != nil {
		return nil, fmt.Errorf("parse torznab XML from %s: %w", idx.Name, err)
	}

	out := make([]core.SearchResult, 0, len(feed.Channel.Items))
	for _, item := range feed.Channel.Items {
		res := core.SearchResult{
			Title:          strings.TrimSpace(item.Title),
			Indexer:        idx.Name,
			SourceType:     "torznab",
			DetailsURL:     core.RedactURL(firstNonEmpty(item.Comments, item.GUID)),
			Size:           item.Size,
			Category:       item.Category,
			Private:        idx.Private,
			DownloadFactor: 1.0,
			UploadFactor:   1.0,
		}
		if res.Size == 0 {
			res.Size = item.Enclosure.Length
		}
		link := firstNonEmpty(item.Enclosure.URL, item.Link)
		if strings.HasPrefix(strings.ToLower(link), "magnet:?") {
			res.MagnetURI = link
		} else {
			res.DownloadURL = link
		}
		if t, err := parseRSSDate(item.PubDate); err == nil {
			res.PublishedAt = &t
		}

		for _, a := range item.Attrs {
			switch strings.ToLower(a.Name) {
			case "seeders":
				res.Seeders, _ = strconv.Atoi(a.Value)
			case "peers":
				peers, _ := strconv.Atoi(a.Value)
				if peers > res.Seeders {
					res.Leechers = peers - res.Seeders
				}
			case "leechers":
				res.Leechers, _ = strconv.Atoi(a.Value)
			case "infohash":
				res.InfoHash = strings.ToLower(strings.TrimSpace(a.Value))
			case "magneturl":
				if a.Value != "" {
					res.MagnetURI = a.Value
				}
			case "size":
				if sz, err := strconv.ParseInt(a.Value, 10, 64); err == nil && sz > 0 {
					res.Size = sz
				}
			case "downloadvolumefactor":
				if f, err := strconv.ParseFloat(a.Value, 64); err == nil {
					res.DownloadFactor = f
					if f == 0 {
						res.Freeleech = true
					}
				}
			case "uploadvolumefactor":
				if f, err := strconv.ParseFloat(a.Value, 64); err == nil {
					res.UploadFactor = f
				}
			}
		}

		if res.InfoHash == "" && res.MagnetURI != "" {
			if m, err := torrentmeta.ParseMagnet(res.MagnetURI); err == nil {
				res.InfoHash = m.InfoHashV1
			}
		}
		out = append(out, res)
	}
	return out, nil
}

// searchProwlarr queries Prowlarr's native /api/v1/search JSON endpoint.
func searchProwlarr(ctx context.Context, client *http.Client, idx config.IndexerConfig, query string) ([]core.SearchResult, error) {
	base := strings.TrimRight(idx.URL, "/")
	if !strings.HasSuffix(base, "/api/v1/search") {
		base += "/api/v1/search"
	}
	u, err := url.Parse(base)
	if err != nil {
		return nil, err
	}
	q := u.Query()
	q.Set("query", query)
	q.Set("type", "search")
	u.RawQuery = q.Encode()

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u.String(), nil)
	if err != nil {
		return nil, err
	}
	if idx.APIKey != "" {
		req.Header.Set("X-Api-Key", idx.APIKey)
	}
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return nil, fmt.Errorf("prowlarr %s returned HTTP %d", idx.Name, resp.StatusCode)
	}

	var items []struct {
		Title        string   `json:"title"`
		Indexer      string   `json:"indexer"`
		InfoHash     string   `json:"infoHash"`
		MagnetURL    string   `json:"magnetUrl"`
		DownloadURL  string   `json:"downloadUrl"`
		InfoURL      string   `json:"infoUrl"`
		Size         int64    `json:"size"`
		Seeders      int      `json:"seeders"`
		Leechers     int      `json:"leechers"`
		PublishDate  string   `json:"publishDate"`
		IndexerFlags []string `json:"indexerFlags"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 10<<20)).Decode(&items); err != nil {
		return nil, err
	}

	out := make([]core.SearchResult, 0, len(items))
	for _, it := range items {
		free := false
		for _, fl := range it.IndexerFlags {
			if strings.Contains(strings.ToLower(fl), "freeleech") {
				free = true
				break
			}
		}
		indexerName := it.Indexer
		if indexerName == "" {
			indexerName = idx.Name
		}
		res := core.SearchResult{
			Title:       it.Title,
			Indexer:     indexerName,
			SourceType:  "prowlarr",
			InfoHash:    strings.ToLower(it.InfoHash),
			MagnetURI:   it.MagnetURL,
			DownloadURL: it.DownloadURL,
			DetailsURL:  core.RedactURL(it.InfoURL),
			Size:        it.Size,
			Seeders:     it.Seeders,
			Leechers:    it.Leechers,
			Freeleech:   free,
			Private:     idx.Private,
		}
		if t, err := time.Parse(time.RFC3339, it.PublishDate); err == nil {
			res.PublishedAt = &t
		}
		out = append(out, res)
	}
	return out, nil
}

func firstNonEmpty(vals ...string) string {
	for _, v := range vals {
		if s := strings.TrimSpace(v); s != "" {
			return s
		}
	}
	return ""
}

func parseRSSDate(raw string) (time.Time, error) {
	raw = strings.TrimSpace(raw)
	for _, layout := range []string{time.RFC1123Z, time.RFC1123, time.RFC3339, time.RFC822Z, time.RFC822} {
		if t, err := time.Parse(layout, raw); err == nil {
			return t, nil
		}
	}
	return time.Time{}, fmt.Errorf("unrecognized date %q", raw)
}
