package rss

import (
	"context"
	"encoding/json"
	"encoding/xml"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/release"
)

// MatchResult describes a single RSS item matched by an auto-download rule.
type MatchResult struct {
	Rule   string       `json:"rule"`
	Feed   string       `json:"feed"`
	Item   core.RSSItem `json:"item"`
	Added  bool         `json:"added"`
	DryRun bool         `json:"dry_run"`
	Error  string       `json:"error,omitempty"`
}

// Manager fetches RSS/Atom feeds, evaluates qBittorrent-compatible rules, and tracks deduplicated history.
type Manager struct {
	historyPath string
	httpClient  *http.Client
	seen        map[string]int64
}

// NewManager creates a local RSS rule engine backed by a JSON history file.
func NewManager(historyPath string) *Manager {
	m := &Manager{
		historyPath: historyPath,
		httpClient:  &http.Client{Timeout: 20 * time.Second},
		seen:        make(map[string]int64),
	}
	m.loadHistory()
	return m
}

// FetchFeed retrieves and parses an RSS 2.0 or Atom feed into normalized RSSItems.
func (m *Manager) FetchFeed(ctx context.Context, feed core.RSSFeed) ([]core.RSSItem, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, feed.URL, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "bit/0.1")
	resp, err := m.httpClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return nil, fmt.Errorf("rss feed %s returned HTTP %d", feed.Name, resp.StatusCode)
	}
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 10<<20))
	if err != nil {
		return nil, err
	}
	return ParseFeedBytes(feed.Name, raw)
}

// ParseFeedBytes parses raw RSS 2.0 or Atom XML bytes.
func ParseFeedBytes(feedName string, raw []byte) ([]core.RSSItem, error) {
	// Try RSS 2.0 first.
	var rssDoc struct {
		Channel struct {
			Items []struct {
				Title     string `xml:"title"`
				GUID      string `xml:"guid"`
				Link      string `xml:"link"`
				PubDate   string `xml:"pubDate"`
				Category  string `xml:"category"`
				Enclosure struct {
					URL    string `xml:"url,attr"`
					Length int64  `xml:"length,attr"`
				} `xml:"enclosure"`
			} `xml:"item"`
		} `xml:"channel"`
	}
	if err := xml.Unmarshal(raw, &rssDoc); err == nil && len(rssDoc.Channel.Items) > 0 {
		items := make([]core.RSSItem, 0, len(rssDoc.Channel.Items))
		for _, it := range rssDoc.Channel.Items {
			id := strings.TrimSpace(it.GUID)
			if id == "" {
				id = strings.TrimSpace(it.Link)
			}
			if id == "" {
				id = strings.TrimSpace(it.Title)
			}
			item := core.RSSItem{
				Feed:     feedName,
				ID:       id,
				Title:    strings.TrimSpace(it.Title),
				Link:     strings.TrimSpace(it.Link),
				Size:     it.Enclosure.Length,
				Category: strings.TrimSpace(it.Category),
			}
			src := strings.TrimSpace(it.Enclosure.URL)
			if src == "" {
				src = item.Link
			}
			if strings.HasPrefix(strings.ToLower(src), "magnet:?") {
				item.MagnetURI = src
			} else {
				item.TorrentURL = src
			}
			for _, layout := range []string{time.RFC1123Z, time.RFC1123, time.RFC3339} {
				if ts, pErr := time.Parse(layout, strings.TrimSpace(it.PubDate)); pErr == nil {
					item.PublishedAt = ts
					break
				}
			}
			items = append(items, item)
		}
		return items, nil
	}

	// Fallback to Atom feed.
	var atomDoc struct {
		Entries []struct {
			ID      string `xml:"id"`
			Title   string `xml:"title"`
			Updated string `xml:"updated"`
			Links   []struct {
				Href string `xml:"href,attr"`
				Rel  string `xml:"rel,attr"`
			} `xml:"link"`
		} `xml:"entry"`
	}
	if err := xml.Unmarshal(raw, &atomDoc); err != nil {
		return nil, err
	}
	items := make([]core.RSSItem, 0, len(atomDoc.Entries))
	for _, e := range atomDoc.Entries {
		link := ""
		for _, l := range e.Links {
			if l.Rel == "enclosure" || link == "" {
				link = l.Href
			}
		}
		item := core.RSSItem{
			Feed:  feedName,
			ID:    strings.TrimSpace(e.ID),
			Title: strings.TrimSpace(e.Title),
			Link:  link,
		}
		if strings.HasPrefix(strings.ToLower(link), "magnet:?") {
			item.MagnetURI = link
		} else {
			item.TorrentURL = link
		}
		if ts, err := time.Parse(time.RFC3339, strings.TrimSpace(e.Updated)); err == nil {
			item.PublishedAt = ts
		}
		items = append(items, item)
	}
	return items, nil
}

// MatchRule checks whether an RSSItem satisfies a rule's filters.
func MatchRule(rule core.RSSRule, item core.RSSItem) bool {
	if !rule.Enabled {
		return false
	}
	if len(rule.Feeds) > 0 {
		matchedFeed := false
		for _, f := range rule.Feeds {
			if strings.EqualFold(f, item.Feed) || f == "*" {
				matchedFeed = true
				break
			}
		}
		if !matchedFeed {
			return false
		}
	}

	title := item.Title
	if rule.MustContain != "" {
		if rule.UseRegex {
			re, err := regexp.Compile("(?i)" + rule.MustContain)
			if err != nil || !re.MatchString(title) {
				return false
			}
		} else if !containsAllTokens(title, rule.MustContain) {
			return false
		}
	}
	if rule.MustNotContain != "" {
		if rule.UseRegex {
			re, err := regexp.Compile("(?i)" + rule.MustNotContain)
			if err == nil && re.MatchString(title) {
				return false
			}
		} else if containsAnyToken(title, rule.MustNotContain) {
			return false
		}
	}

	if rule.MinSizeBytes > 0 && item.Size > 0 && item.Size < rule.MinSizeBytes {
		return false
	}
	if rule.MaxSizeBytes > 0 && item.Size > rule.MaxSizeBytes {
		return false
	}
	if rule.FreeleechOnly {
		lower := strings.ToLower(title + " " + item.Category)
		if !strings.Contains(lower, "free") && !strings.Contains(lower, "[free]") {
			return false
		}
	}
	if rule.EpisodeFilter != "" {
		if !matchEpisodeFilter(rule.EpisodeFilter, title) {
			return false
		}
	}
	return true
}

// RunRules fetches feeds, evaluates enabled rules, and optionally invokes enqueue for matched unseen items.
func (m *Manager) RunRules(
	ctx context.Context,
	feeds []core.RSSFeed,
	rules []core.RSSRule,
	dryRun bool,
	enqueue func(ctx context.Context, rule core.RSSRule, item core.RSSItem) error,
) ([]MatchResult, error) {
	results := make([]MatchResult, 0)
	for _, feed := range feeds {
		if !feed.Enabled {
			continue
		}
		items, err := m.FetchFeed(ctx, feed)
		if err != nil {
			return results, err
		}
		for _, item := range items {
			for _, rule := range rules {
				if !MatchRule(rule, item) {
					continue
				}
				histKey := rule.Name + "::" + item.ID
				if _, already := m.seen[histKey]; already {
					continue
				}
				res := MatchResult{
					Rule:   rule.Name,
					Feed:   feed.Name,
					Item:   redactItem(item),
					DryRun: dryRun,
				}
				if !dryRun && enqueue != nil {
					if err := enqueue(ctx, rule, item); err != nil {
						res.Error = core.RedactString(err.Error())
					} else {
						res.Added = true
						m.seen[histKey] = time.Now().Unix()
					}
				}
				results = append(results, res)
			}
		}
	}
	if !dryRun {
		m.saveHistory()
	}
	return results, nil
}

func redactItem(it core.RSSItem) core.RSSItem {
	it.Link = core.RedactURL(it.Link)
	it.TorrentURL = core.RedactURL(it.TorrentURL)
	it.MagnetURI = core.RedactMagnet(it.MagnetURI)
	return it
}

func containsAllTokens(haystack, expr string) bool {
	lower := strings.ToLower(haystack)
	for _, tok := range strings.Fields(expr) {
		if !strings.Contains(lower, strings.ToLower(tok)) {
			return false
		}
	}
	return true
}

func containsAnyToken(haystack, expr string) bool {
	lower := strings.ToLower(haystack)
	for _, tok := range strings.Fields(expr) {
		if strings.Contains(lower, strings.ToLower(tok)) {
			return true
		}
	}
	return false
}

// matchEpisodeFilter supports qBittorrent-style episode specs such as "S02E01-10" or "2x1-10".
func matchEpisodeFilter(filter, title string) bool {
	rel := release.Parse(title)
	if rel.Season == 0 && rel.Episode == 0 {
		return false
	}
	re := regexp.MustCompile(`(?i)(?:S(\d+)E(\d+)(?:-(\d+))?|(\d+)x(\d+)(?:-(\d+))?)`)
	m := re.FindStringSubmatch(strings.TrimSpace(filter))
	if len(m) == 0 {
		return true
	}
	var season, epMin, epMax int
	if m[1] != "" {
		season, _ = strconv.Atoi(m[1])
		epMin, _ = strconv.Atoi(m[2])
		epMax = epMin
		if m[3] != "" {
			epMax, _ = strconv.Atoi(m[3])
		}
	} else {
		season, _ = strconv.Atoi(m[4])
		epMin, _ = strconv.Atoi(m[5])
		epMax = epMin
		if m[6] != "" {
			epMax, _ = strconv.Atoi(m[6])
		}
	}
	return rel.Season == season && rel.Episode >= epMin && rel.Episode <= epMax
}

func (m *Manager) loadHistory() {
	if m.historyPath == "" {
		return
	}
	raw, err := os.ReadFile(m.historyPath)
	if err != nil {
		return
	}
	_ = json.Unmarshal(raw, &m.seen)
}

func (m *Manager) saveHistory() {
	if m.historyPath == "" {
		return
	}
	_ = os.MkdirAll(filepath.Dir(m.historyPath), 0o755)
	b, err := json.MarshalIndent(m.seen, "", "  ")
	if err != nil {
		return
	}
	_ = os.WriteFile(m.historyPath, b, 0o600)
}
