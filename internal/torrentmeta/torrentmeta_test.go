package torrentmeta

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestCreateInspectAndAuditBDMV(t *testing.T) {
	root := t.TempDir()
	bdmv := filepath.Join(root, "Movie.2025.2160p.UHD.Blu-ray.HEVC.TrueHD.7.1-GROUP")
	mustWrite := func(rel string, body []byte) {
		t.Helper()
		full := filepath.Join(bdmv, rel)
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(full, body, 0o644); err != nil {
			t.Fatal(err)
		}
	}

	mustWrite("BDMV/index.bdmv", []byte("INDX0200"))
	mustWrite("BDMV/MovieObject.bdmv", []byte("MOBJ0200"))
	mustWrite("BDMV/STREAM/00001.m2ts", make([]byte, 40000))
	mustWrite("CERTIFICATE/id.bdmv", []byte("BDID"))
	mustWrite(".DS_Store", []byte("junk"))

	// Directory audit flags .DS_Store.
	dirReport, err := AuditDirectory(bdmv)
	if err != nil {
		t.Fatalf("AuditDirectory failed: %v", err)
	}
	if dirReport.Passed {
		t.Fatalf("expected directory audit to fail due to .DS_Store")
	}

	// CreateTorrent strips junk files by default and creates a PT-ready torrent.
	raw, meta, err := CreateTorrent(CreateOptions{
		InputPath: bdmv,
		Trackers:  []string{"https://pt.example.org/announce.php?passkey=0123456789abcdef0123456789abcdef"},
		Private:   true,
		Source:    "EXAMPLE-PT",
	})
	if err != nil {
		t.Fatalf("CreateTorrent failed: %v", err)
	}
	if !meta.Private || !meta.IsBDMV || meta.Source != "EXAMPLE-PT" {
		t.Fatalf("unexpected metadata: %+v", meta)
	}
	if len(meta.InfoHashV1) != 40 {
		t.Fatalf("expected 40-char v1 hash, got %q", meta.InfoHashV1)
	}
	if !meta.ContainsPasskey {
		t.Fatalf("expected ContainsPasskey=true")
	}
	if strings.Contains(meta.MagnetURI, "0123456789abcdef") {
		t.Fatalf("magnet leaked passkey: %s", meta.MagnetURI)
	}

	report, err := AuditTorrentBytes("test.torrent", raw)
	if err != nil {
		t.Fatalf("AuditTorrentBytes failed: %v", err)
	}
	if !report.Passed || !report.PTReady || !report.BDCompliant {
		t.Fatalf("expected compliant PT/BD report, got %+v", report)
	}
	if strings.Contains(report.Meta.Announce, "0123456789abcdef") {
		t.Fatalf("audit report leaked passkey in Meta.Announce: %s", report.Meta.Announce)
	}
}

func TestParseMagnetBase32AndHex(t *testing.T) {
	hexHash := "0123456789abcdef0123456789abcdef01234567"
	m, err := ParseMagnet("magnet:?xt=urn:btih:" + hexHash + "&dn=Ubuntu+24.04&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337")
	if err != nil {
		t.Fatalf("ParseMagnet failed: %v", err)
	}
	if m.InfoHashV1 != hexHash || m.Name != "Ubuntu 24.04" || m.Announce == "" {
		t.Fatalf("unexpected magnet parse: %+v", m)
	}
}
