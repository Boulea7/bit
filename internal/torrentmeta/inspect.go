package torrentmeta

import (
	"crypto/sha1"
	"crypto/sha256"
	"encoding/base32"
	"encoding/hex"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"strings"

	"github.com/Boulea7/bit/internal/bencode"
	"github.com/Boulea7/bit/internal/core"
)

// InspectFile reads and parses a .torrent file from disk.
func InspectFile(filePath string) (*core.TorrentMeta, error) {
	data, err := os.ReadFile(filePath)
	if err != nil {
		return nil, err
	}
	return InspectBytes(data)
}

// InspectBytes parses raw .torrent metainfo bytes into a structured TorrentMeta.
func InspectBytes(data []byte) (*core.TorrentMeta, error) {
	decoded, err := bencode.Decode(data)
	if err != nil {
		return nil, fmt.Errorf("decode torrent bencode: %w", err)
	}
	root, ok := decoded.(map[string]any)
	if !ok {
		return nil, errors.New("torrent root is not a bencode dictionary")
	}
	info, ok := root["info"].(map[string]any)
	if !ok {
		return nil, errors.New("torrent missing info dictionary")
	}
	rawInfo, err := bencode.ExtractRawInfoBytes(data)
	if err != nil {
		return nil, err
	}

	meta := &core.TorrentMeta{
		Name:         asString(info["name"]),
		Private:      asInt64(info["private"]) == 1,
		Source:       asString(info["source"]),
		Announce:     asString(root["announce"]),
		PieceLength:  asInt64(info["piece length"]),
		Comment:      asString(root["comment"]),
		CreatedBy:    asString(root["created by"]),
		CreationDate: asInt64(root["creation date"]),
	}

	// Determine v1, v2, or hybrid format from info keys (BEP 3 / BEP 52).
	hasV1 := info["pieces"] != nil
	hasV2 := asInt64(info["meta version"]) == 2 || info["file tree"] != nil
	switch {
	case hasV1 && hasV2:
		meta.Format = "hybrid"
	case hasV2:
		meta.Format = "v2"
	default:
		meta.Format = "v1"
	}

	if hasV1 || !hasV2 {
		sum1 := sha1.Sum(rawInfo)
		meta.InfoHashV1 = hex.EncodeToString(sum1[:])
	}
	if hasV2 {
		sum2 := sha256.Sum256(rawInfo)
		meta.InfoHashV2 = hex.EncodeToString(sum2[:])
	}

	if piecesBytes, ok := info["pieces"].([]byte); ok && len(piecesBytes) > 0 {
		meta.PieceCount = len(piecesBytes) / 20
	}

	meta.AnnounceList = parseAnnounceList(root["announce-list"])
	meta.URLList = parseURLList(root["url-list"])

	// Extract files from v1 layout or v2 file tree.
	switch {
	case info["files"] != nil:
		if list, ok := info["files"].([]any); ok {
			for _, item := range list {
				fd, ok := item.(map[string]any)
				if !ok {
					continue
				}
				length := asInt64(fd["length"])
				parts := parseStringList(fd["path"])
				if len(parts) == 0 {
					continue
				}
				// Skip BEP 47 padding files in logical file listing.
				if strings.HasPrefix(parts[len(parts)-1], "_____padding_file_") {
					continue
				}
				rel := path.Join(parts...)
				meta.Files = append(meta.Files, core.MetaFile{Path: rel, Length: length})
				meta.TotalSize += length
			}
		}
	case info["length"] != nil:
		length := asInt64(info["length"])
		meta.Files = []core.MetaFile{{Path: meta.Name, Length: length}}
		meta.TotalSize = length
	case info["file tree"] != nil:
		if tree, ok := info["file tree"].(map[string]any); ok {
			walkFileTree(tree, nil, &meta.Files, &meta.TotalSize)
		}
	}
	meta.FileCount = len(meta.Files)

	if meta.PieceCount == 0 && meta.PieceLength > 0 && meta.TotalSize > 0 {
		meta.PieceCount = int((meta.TotalSize + meta.PieceLength - 1) / meta.PieceLength)
	}

	meta.IsBDMV, meta.IsBDISO = detectBluRay(meta.Name, meta.Files)
	meta.ContainsPasskey = hasPasskeyInMeta(meta)
	meta.MagnetURI = BuildMagnet(meta)
	return meta, nil
}

// ParseMagnet extracts infohash, display name, and trackers from a magnet URI.
func ParseMagnet(raw string) (*core.TorrentMeta, error) {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil {
		return nil, fmt.Errorf("parse magnet URI: %w", err)
	}
	if !strings.EqualFold(u.Scheme, "magnet") {
		return nil, errors.New("URI is not a magnet link")
	}

	q := u.Query()
	meta := &core.TorrentMeta{
		Format: "magnet",
		Name:   q.Get("dn"),
	}
	for _, xt := range q["xt"] {
		lower := strings.ToLower(xt)
		switch {
		case strings.HasPrefix(lower, "urn:btih:"):
			hash := strings.TrimPrefix(lower, "urn:btih:")
			if len(hash) == 32 {
				decoded, decErr := base32.StdEncoding.WithPadding(base32.NoPadding).DecodeString(strings.ToUpper(hash))
				if decErr == nil && len(decoded) == 20 {
					hash = hex.EncodeToString(decoded)
				}
			}
			meta.InfoHashV1 = hash
		case strings.HasPrefix(lower, "urn:btmh:1220"):
			meta.InfoHashV2 = strings.TrimPrefix(lower, "urn:btmh:1220")
		}
	}
	if meta.InfoHashV1 == "" && meta.InfoHashV2 == "" {
		return nil, errors.New("magnet URI missing valid btih or btmh infohash")
	}

	trackers := q["tr"]
	if len(trackers) > 0 {
		meta.Announce = trackers[0]
		for _, tr := range trackers {
			meta.AnnounceList = append(meta.AnnounceList, []string{tr})
		}
	}
	meta.URLList = q["ws"]
	meta.ContainsPasskey = hasPasskeyInMeta(meta)
	meta.MagnetURI = raw
	return meta, nil
}

// BuildMagnet builds a canonical magnet URI from TorrentMeta (with redacted trackers if private).
func BuildMagnet(meta *core.TorrentMeta) string {
	if meta == nil || (meta.InfoHashV1 == "" && meta.InfoHashV2 == "") {
		return ""
	}
	parts := make([]string, 0, 4)
	if meta.InfoHashV1 != "" {
		parts = append(parts, "xt=urn:btih:"+meta.InfoHashV1)
	}
	if meta.InfoHashV2 != "" {
		parts = append(parts, "xt=urn:btmh:1220"+meta.InfoHashV2)
	}
	if meta.Name != "" {
		parts = append(parts, "dn="+url.QueryEscape(meta.Name))
	}
	// Never embed private tracker URLs (which carry passkeys) into generated magnet URIs.
	if !meta.Private {
		seen := make(map[string]bool)
		addTR := func(tr string) {
			if tr == "" || seen[tr] || core.ContainsSecretURL(tr) {
				return
			}
			seen[tr] = true
			parts = append(parts, "tr="+url.QueryEscape(tr))
		}
		addTR(meta.Announce)
		for _, tier := range meta.AnnounceList {
			for _, tr := range tier {
				addTR(tr)
			}
		}
	}
	return "magnet:?" + strings.Join(parts, "&")
}

// RedactMeta returns a shallow copy of meta with all tracker URLs and magnet trackers redacted.
func RedactMeta(meta *core.TorrentMeta) *core.TorrentMeta {
	if meta == nil {
		return nil
	}
	cp := *meta
	cp.Announce = core.RedactURL(meta.Announce)
	if len(meta.AnnounceList) > 0 {
		cp.AnnounceList = make([][]string, len(meta.AnnounceList))
		for i, tier := range meta.AnnounceList {
			cp.AnnounceList[i] = make([]string, len(tier))
			for j, tr := range tier {
				cp.AnnounceList[i][j] = core.RedactURL(tr)
			}
		}
	}
	cp.MagnetURI = core.RedactMagnet(meta.MagnetURI)
	return &cp
}

// InspectSource inspects a magnet URI or local .torrent file path.
func InspectSource(source string) (*core.TorrentMeta, error) {
	trimmed := strings.TrimSpace(source)
	if strings.HasPrefix(strings.ToLower(trimmed), "magnet:?") {
		return ParseMagnet(trimmed)
	}
	if _, err := os.Stat(trimmed); err == nil {
		return InspectFile(trimmed)
	}
	return nil, fmt.Errorf("cannot inspect source %q: expected magnet URI or existing .torrent file", core.RedactURL(source))
}

func walkFileTree(node map[string]any, prefix []string, files *[]core.MetaFile, total *int64) {
	for k, v := range node {
		sub, ok := v.(map[string]any)
		if !ok {
			continue
		}
		if k == "" {
			length := asInt64(sub["length"])
			*files = append(*files, core.MetaFile{
				Path:   path.Join(prefix...),
				Length: length,
			})
			*total += length
			continue
		}
		walkFileTree(sub, append(append([]string{}, prefix...), k), files, total)
	}
}

func detectBluRay(name string, files []core.MetaFile) (isBDMV bool, isBDISO bool) {
	lowerName := strings.ToLower(name)
	if strings.Contains(lowerName, "bdmv") {
		isBDMV = true
	}
	for _, f := range files {
		clean := strings.ToLower(filepath.ToSlash(f.Path))
		if strings.HasPrefix(clean, "bdmv/") || strings.Contains(clean, "/bdmv/") || strings.HasSuffix(clean, "index.bdmv") {
			isBDMV = true
		}
		if strings.HasSuffix(clean, ".iso") && (f.Length >= 10<<30 || strings.Contains(clean, "bd") || strings.Contains(clean, "bluray") || strings.Contains(clean, "uhd")) {
			isBDISO = true
		}
	}
	return isBDMV, isBDISO
}

func hasPasskeyInMeta(meta *core.TorrentMeta) bool {
	if core.ContainsSecretURL(meta.Announce) {
		return true
	}
	for _, tier := range meta.AnnounceList {
		for _, tr := range tier {
			if core.ContainsSecretURL(tr) {
				return true
			}
		}
	}
	return false
}

func parseAnnounceList(v any) [][]string {
	tiers, ok := v.([]any)
	if !ok {
		return nil
	}
	out := make([][]string, 0, len(tiers))
	for _, tierVal := range tiers {
		items := parseStringList(tierVal)
		if len(items) > 0 {
			out = append(out, items)
		}
	}
	return out
}

func parseURLList(v any) []string {
	switch val := v.(type) {
	case []byte:
		if len(val) > 0 {
			return []string{string(val)}
		}
	case []any:
		return parseStringList(val)
	}
	return nil
}

func parseStringList(v any) []string {
	items, ok := v.([]any)
	if !ok {
		return nil
	}
	out := make([]string, 0, len(items))
	for _, item := range items {
		if s := asString(item); s != "" {
			out = append(out, s)
		}
	}
	return out
}

func asString(v any) string {
	switch val := v.(type) {
	case []byte:
		return string(val)
	case string:
		return val
	default:
		return ""
	}
}

func asInt64(v any) int64 {
	switch val := v.(type) {
	case int64:
		return val
	case int:
		return int64(val)
	default:
		return 0
	}
}
