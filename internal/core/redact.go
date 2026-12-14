package core

import (
	"net/url"
	"regexp"
	"strings"
)

var (
	sensitiveQueryKeys = map[string]bool{
		"passkey":      true,
		"authkey":      true,
		"torrent_pass": true,
		"apikey":       true,
		"api_key":      true,
		"token":        true,
		"secret":       true,
		"key":          true,
		"pid":          true,
		"sign":         true,
		"signature":    true,
		"auth":         true,
		"sid":          true,
		"cookie":       true,
	}

	// Matches long hex or base32-like path segments commonly used as PT passkeys in tracker announce URLs.
	pathPasskeyRe = regexp.MustCompile(`(?i)(/[a-f0-9]{24,64})(/|$)`)
	inlineKVRe    = regexp.MustCompile(`(?i)((?:passkey|authkey|torrent_pass|apikey|api_key|token|secret)=)([^&\s"']+)`)
	urlInTextRe   = regexp.MustCompile(`https?://[^\s"'<>]+`)
)

// ContainsSecretURL reports whether a URL appears to contain embedded credentials or a PT passkey.
func ContainsSecretURL(raw string) bool {
	if raw == "" {
		return false
	}
	u, err := url.Parse(raw)
	if err != nil {
		return inlineKVRe.MatchString(raw) || pathPasskeyRe.MatchString(raw)
	}
	if u.User != nil {
		return true
	}
	for k := range u.Query() {
		if sensitiveQueryKeys[strings.ToLower(k)] {
			return true
		}
	}
	return pathPasskeyRe.MatchString(u.Path)
}

// RedactURL masks credentials, API keys, and PT passkeys inside a tracker or indexer URL.
func RedactURL(raw string) string {
	if raw == "" {
		return ""
	}
	u, err := url.Parse(raw)
	if err != nil {
		return RedactString(raw)
	}
	if u.User != nil {
		u.User = url.UserPassword(u.User.Username(), "REDACTED")
	}
	if u.RawQuery != "" {
		q := u.Query()
		changed := false
		for k := range q {
			if sensitiveQueryKeys[strings.ToLower(k)] {
				q.Set(k, "REDACTED")
				changed = true
			}
		}
		if changed {
			u.RawQuery = q.Encode()
		}
	}
	if pathPasskeyRe.MatchString(u.Path) {
		u.Path = pathPasskeyRe.ReplaceAllString(u.Path, "/REDACTED$2")
	}
	return u.String()
}

// RedactString masks URLs and key=value secrets inside arbitrary log lines or error messages.
func RedactString(s string) string {
	if s == "" {
		return ""
	}
	out := urlInTextRe.ReplaceAllStringFunc(s, func(match string) string {
		return RedactURL(match)
	})
	out = inlineKVRe.ReplaceAllString(out, "${1}REDACTED")
	return out
}

// RedactTrackers returns a copy of trackers with all announce URLs and error messages redacted.
func RedactTrackers(in []Tracker) []Tracker {
	if len(in) == 0 {
		return in
	}
	out := make([]Tracker, len(in))
	for i, t := range in {
		t.URL = RedactURL(t.URL)
		t.Message = RedactString(t.Message)
		out[i] = t
	}
	return out
}

// RedactTorrent returns a copy of t with tracker URLs, magnet trackers, and error strings redacted.
func RedactTorrent(t Torrent) Torrent {
	t.Tracker = RedactURL(t.Tracker)
	t.Error = RedactString(t.Error)
	if t.MagnetURI != "" {
		t.MagnetURI = RedactMagnet(t.MagnetURI)
	}
	return t
}

// RedactMagnet masks passkeys embedded inside magnet `tr=` tracker query parameters.
func RedactMagnet(raw string) string {
	u, err := url.Parse(raw)
	if err != nil || !strings.EqualFold(u.Scheme, "magnet") {
		return RedactString(raw)
	}
	q := u.Query()
	trs := q["tr"]
	if len(trs) == 0 {
		return raw
	}
	changed := false
	for i, tr := range trs {
		redacted := RedactURL(tr)
		if redacted != tr {
			trs[i] = redacted
			changed = true
		}
	}
	if !changed {
		return raw
	}
	q["tr"] = trs
	u.RawQuery = q.Encode()
	return u.String()
}
