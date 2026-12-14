package core

import (
	"strings"
	"testing"
)

func TestRedactURL(t *testing.T) {
	tests := []struct {
		name      string
		input     string
		forbidden string
		wantHas   string
	}{
		{
			name:      "query passkey",
			input:     "https://tracker.example.org/announce.php?passkey=0123456789abcdef0123456789abcdef&ipv6=1",
			forbidden: "0123456789abcdef",
			wantHas:   "passkey=REDACTED",
		},
		{
			name:      "path passkey",
			input:     "https://tracker.example.org/0123456789abcdef0123456789abcdef/announce",
			forbidden: "0123456789abcdef",
			wantHas:   "/REDACTED/announce",
		},
		{
			name:      "basic auth credentials",
			input:     "http://alice:supersecret@127.0.0.1:8080/api",
			forbidden: "supersecret",
			wantHas:   "REDACTED",
		},
		{
			name:      "torznab apikey",
			input:     "http://prowlarr.local:9696/1/api?t=search&apikey=mySecretKey123&q=debian",
			forbidden: "mySecretKey123",
			wantHas:   "apikey=REDACTED",
		},
	}

	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			if !ContainsSecretURL(tc.input) {
				t.Fatalf("expected ContainsSecretURL=true for %s", tc.input)
			}
			got := RedactURL(tc.input)
			if strings.Contains(got, tc.forbidden) {
				t.Fatalf("redacted URL still contains secret %q: %s", tc.forbidden, got)
			}
			if !strings.Contains(got, tc.wantHas) {
				t.Fatalf("expected %q in redacted URL, got %s", tc.wantHas, got)
			}
		})
	}
}

func TestRedactMagnetAndString(t *testing.T) {
	mag := "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sample&tr=https%3A%2F%2Fpt.example.org%2Fannounce%3Fpasskey%3Ddeadbeef0123456789abcdef01234567"
	got := RedactMagnet(mag)
	if strings.Contains(got, "deadbeef") {
		t.Fatalf("passkey leaked in magnet: %s", got)
	}
	if !strings.Contains(got, "REDACTED") {
		t.Fatalf("expected REDACTED marker in magnet: %s", got)
	}

	msg := "tracker failed at https://pt.example.org/announce.php?torrent_pass=abc1234567890abcdef1234567890abc with timeout"
	gotMsg := RedactString(msg)
	if strings.Contains(gotMsg, "abc1234567890") {
		t.Fatalf("passkey leaked in message: %s", gotMsg)
	}
}
