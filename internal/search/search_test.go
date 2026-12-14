package search

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/Boulea7/bit/internal/config"
)

func TestAggregatorTorznabAndTorrentCSVDedupeAndRank(t *testing.T) {
	torznabSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/xml")
		_, _ = w.Write([]byte(`<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Dune.2024.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.7.1.Atmos-FraMeSToR</title>
      <link>https://pt.example.org/download?id=1&amp;passkey=0123456789abcdef0123456789abcdef</link>
      <size>68000000000</size>
      <torznab:attr name="seeders" value="85"/>
      <torznab:attr name="peers" value="95"/>
      <torznab:attr name="infohash" value="1111111111111111111111111111111111111111"/>
      <torznab:attr name="downloadvolumefactor" value="0"/>
    </item>
  </channel>
</rss>`))
	}))
	defer torznabSrv.Close()

	csvSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(map[string]any{
			"torrents": []map[string]any{
				{
					"infohash":   "1111111111111111111111111111111111111111",
					"name":       "Dune.2024.2160p.UHD.BluRay.REMUX.HEVC-DUP",
					"size_bytes": 68000000000,
					"seeders":    5,
					"leechers":   2,
				},
				{
					"infohash":   "2222222222222222222222222222222222222222",
					"name":       "Dune.2024.720p.WEBRip.x264-LOW",
					"size_bytes": 1200000000,
					"seeders":    12,
					"leechers":   4,
				},
			},
		})
	}))
	defer csvSrv.Close()

	agg := NewAggregator([]config.IndexerConfig{
		{Name: "pt-torznab", Type: "torznab", URL: torznabSrv.URL, APIKey: "secretkey", Enabled: true, Private: true},
		{Name: "pub-csv", Type: "torrentcsv", URL: csvSrv.URL, Enabled: true},
	})

	resp, err := agg.Search(context.Background(), QueryOptions{
		Query:            "Dune 2024",
		PreferResolution: "2160p",
		PreferSource:     "REMUX",
		FreeleechBonus:   true,
		RedactSecrets:    true,
	})
	if err != nil {
		t.Fatalf("Search failed: %v", err)
	}
	if resp.Total != 2 {
		t.Fatalf("expected 2 deduplicated hits, got %d", resp.Total)
	}
	top := resp.Results[0]
	if top.InfoHash != "1111111111111111111111111111111111111111" || !top.Freeleech || top.Seeders != 85 {
		t.Fatalf("expected freeleech high-seeder REMUX at top, got %+v", top)
	}
	if strings.Contains(top.DownloadURL, "0123456789abcdef") {
		t.Fatalf("passkey leaked in redacted search result: %s", top.DownloadURL)
	}
}
