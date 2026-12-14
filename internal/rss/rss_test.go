package rss

import (
	"context"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestRSSRuleMatchingAndDeduplication(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/xml")
		_, _ = w.Write([]byte(`<?xml version="1.0"?>
<rss version="2.0"><channel>
  <item>
    <title>Severance.S02E05.2160p.WEB-DL.H265-FLUX [Free]</title>
    <guid>ep-5</guid>
    <enclosure url="https://pt.example.org/dl/5?passkey=0123456789abcdef0123456789abcdef" length="4000000000"/>
  </item>
  <item>
    <title>Severance.S02E05.720p.CAM-BAD</title>
    <guid>ep-5-cam</guid>
    <enclosure url="https://pt.example.org/dl/6" length="500000000"/>
  </item>
</channel></rss>`))
	}))
	defer ts.Close()

	mgr := NewManager(filepath.Join(t.TempDir(), "rss_history.json"))
	feeds := []core.RSSFeed{{Name: "pt-tv", URL: ts.URL, Enabled: true}}
	rules := []core.RSSRule{{
		Name:           "severance-4k",
		Enabled:        true,
		Feeds:          []string{"pt-tv"},
		MustContain:    "Severance 2160p",
		MustNotContain: "CAM",
		EpisodeFilter:  "S02E01-10",
		FreeleechOnly:  true,
	}}

	// Dry-run finds 1 match without recording history.
	dry, err := mgr.RunRules(context.Background(), feeds, rules, true, nil)
	if err != nil || len(dry) != 1 || dry[0].Item.ID != "ep-5" {
		t.Fatalf("expected 1 dry-run match, got %+v err=%v", dry, err)
	}

	added := 0
	live, err := mgr.RunRules(context.Background(), feeds, rules, false, func(ctx context.Context, rule core.RSSRule, item core.RSSItem) error {
		added++
		return nil
	})
	if err != nil || len(live) != 1 || added != 1 {
		t.Fatalf("expected 1 live enqueue, got %+v added=%d err=%v", live, added, err)
	}

	// Second run deduplicates already-enqueued item.
	second, err := mgr.RunRules(context.Background(), feeds, rules, false, func(ctx context.Context, rule core.RSSRule, item core.RSSItem) error {
		added++
		return nil
	})
	if err != nil || len(second) != 0 || added != 1 {
		t.Fatalf("expected deduplicated second run, got %+v added=%d", second, added)
	}
}
