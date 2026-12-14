package rtorrent

import (
	"context"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestRTorrentXMLRPCMulticallAndStats(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		bodyBytes, _ := io.ReadAll(r.Body)
		body := string(bodyBytes)
		w.Header().Set("Content-Type", "text/xml")
		switch {
		case strings.Contains(body, "system.client_version"):
			_, _ = w.Write([]byte(`<?xml version="1.0"?><methodResponse><params><param><value><string>0.9.8</string></value></param></params></methodResponse>`))
		case strings.Contains(body, "throttle.global_down.rate"):
			_, _ = w.Write([]byte(`<?xml version="1.0"?><methodResponse><params><param><value><i8>4096</i8></value></param></params></methodResponse>`))
		case strings.Contains(body, "throttle.global_up.rate"):
			_, _ = w.Write([]byte(`<?xml version="1.0"?><methodResponse><params><param><value><i8>81920</i8></value></param></params></methodResponse>`))
		case strings.Contains(body, "d.multicall2"):
			_, _ = w.Write([]byte(`<?xml version="1.0"?><methodResponse><params><param><value><array><data><value><array><data>
<value><string>DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD</string></value>
<value><string>Archive.BDMV.2025</string></value>
<value><i8>50000000000</i8></value>
<value><i8>50000000000</i8></value>
<value><i8>150000000000</i8></value>
<value><i8>0</i8></value>
<value><i8>81920</i8></value>
<value><i8>3000</i8></value>
<value><i8>1</i8></value>
<value><i8>1</i8></value>
<value><i8>1</i8></value>
<value><string>/srv/pt/bd</string></value>
<value><string>bdmv</string></value>
<value><string></string></value>
</data></array></value></data></array></value></param></params></methodResponse>`))
		default:
			_, _ = w.Write([]byte(`<?xml version="1.0"?><methodResponse><params><param><value><i8>0</i8></value></param></params></methodResponse>`))
		}
	}))
	defer ts.Close()

	cl, err := New(Options{Profile: "box-rt", BaseURL: ts.URL})
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	stats, err := cl.Ping(ctx)
	if err != nil || stats.UploadSpeed != 81920 {
		t.Fatalf("Ping failed: %v %+v", err, stats)
	}
	items, err := cl.ListTorrents(ctx, core.ListFilter{Category: "bdmv"})
	if err != nil || len(items) != 1 || items[0].Ratio != 3.0 || !items[0].Private {
		t.Fatalf("ListTorrents failed: %v %+v", err, items)
	}
}
