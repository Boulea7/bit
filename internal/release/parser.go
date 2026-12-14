package release

import (
	"fmt"
	"regexp"
	"strconv"
	"strings"

	"github.com/Boulea7/bit/internal/core"
)

var (
	yearRe     = regexp.MustCompile(`\b(19\d{2}|20[0-3]\d)\b`)
	seRe       = regexp.MustCompile(`(?i)\bS(\d{1,2})(?:E(\d{1,3}))?\b`)
	epOnlyRe   = regexp.MustCompile(`(?i)\b(?:EP|E)(\d{1,3})\b`)
	groupRe    = regexp.MustCompile(`-([A-Za-z0-9@]{2,20})(?:\.[a-z0-9]{2,4})?$`)
	bracketGrp = regexp.MustCompile(`^\[([^\]]{2,24})\]`)
	channelsRe = regexp.MustCompile(`(?:^|[^0-9])(7\.1|5\.1|2\.0|1\.0)(?:\b|$)`)
)

// ScorePreferences guides release ranking for automated Agent selection.
type ScorePreferences struct {
	PreferResolution string
	PreferSource     string
	PreferCodec      string
	FreeleechBonus   bool
	MinSeeders       int
}

// Parse extracts structured media release metadata from a torrent title.
func Parse(title string) *core.ReleaseInfo {
	info := &core.ReleaseInfo{}
	upper := strings.ToUpper(title)
	norm := strings.NewReplacer(".", " ", "_", " ", "-", " ", "[", " ", "]", " ", "(", " ", ")", " ").Replace(upper)

	// Year
	if m := yearRe.FindStringSubmatch(title); len(m) == 2 {
		info.Year, _ = strconv.Atoi(m[1])
	}

	// Season / Episode
	if m := seRe.FindStringSubmatch(title); len(m) >= 2 {
		info.Season, _ = strconv.Atoi(m[1])
		if m[2] != "" {
			info.Episode, _ = strconv.Atoi(m[2])
		} else {
			info.Complete = true
		}
	} else if m := epOnlyRe.FindStringSubmatch(title); len(m) == 2 {
		info.Episode, _ = strconv.Atoi(m[1])
	}
	if strings.Contains(norm, " COMPLETE ") || strings.HasSuffix(norm, " COMPLETE") {
		info.Complete = true
	}

	// Resolution
	switch {
	case strings.Contains(norm, "2160P") || strings.Contains(norm, " 4K ") || strings.Contains(norm, "UHD"):
		info.Resolution = "2160p"
	case strings.Contains(norm, "1080P"):
		info.Resolution = "1080p"
	case strings.Contains(norm, "1080I"):
		info.Resolution = "1080i"
	case strings.Contains(norm, "720P"):
		info.Resolution = "720p"
	case strings.Contains(norm, "576P"):
		info.Resolution = "576p"
	case strings.Contains(norm, "480P"):
		info.Resolution = "480p"
	}

	// Source (ordered from highest fidelity to lowest)
	switch {
	case strings.Contains(norm, "BDMV"):
		info.Source = "BDMV"
		info.IsBDMV = true
	case strings.Contains(norm, "BDISO") || strings.Contains(norm, "BD ISO") || strings.HasSuffix(upper, ".ISO"):
		info.Source = "BD-ISO"
		info.IsBDISO = true
	case strings.Contains(norm, "REMUX"):
		info.Source = "REMUX"
		info.IsRemux = true
	case strings.Contains(norm, "BLU RAY") || strings.Contains(norm, "BLURAY") || strings.Contains(norm, "BDRIP"):
		info.Source = "BluRay"
	case strings.Contains(norm, "WEB DL") || strings.Contains(norm, "WEBDL"):
		info.Source = "WEB-DL"
	case strings.Contains(norm, "WEBRIP"):
		info.Source = "WEBRip"
	case strings.Contains(norm, "HDTV"):
		info.Source = "HDTV"
	case strings.Contains(norm, "DVDRIP") || strings.Contains(norm, "DVD"):
		info.Source = "DVD"
	}

	// Video codec
	switch {
	case strings.Contains(norm, "AV1"):
		info.VideoCodec = "AV1"
	case strings.Contains(norm, "HEVC") || strings.Contains(norm, "X265") || strings.Contains(norm, "H265") || strings.Contains(norm, "H 265"):
		info.VideoCodec = "HEVC"
	case strings.Contains(norm, "AVC") || strings.Contains(norm, "X264") || strings.Contains(norm, "H264") || strings.Contains(norm, "H 264"):
		info.VideoCodec = "AVC"
	case strings.Contains(norm, "VC 1") || strings.Contains(norm, "VC1"):
		info.VideoCodec = "VC-1"
	case strings.Contains(norm, "MPEG 2") || strings.Contains(norm, "MPEG2"):
		info.VideoCodec = "MPEG-2"
	}

	// HDR formats
	if strings.Contains(norm, "DOVI") || strings.Contains(norm, "DOLBY VISION") || strings.Contains(norm, " DV ") {
		info.HDR = append(info.HDR, "DoVi")
	}
	if strings.Contains(upper, "HDR10+") {
		info.HDR = append(info.HDR, "HDR10+")
	} else if strings.Contains(norm, "HDR10") || strings.Contains(norm, " HDR ") {
		info.HDR = append(info.HDR, "HDR10")
	}
	if strings.Contains(norm, " HLG ") {
		info.HDR = append(info.HDR, "HLG")
	}

	// Audio codec
	switch {
	case strings.Contains(norm, "TRUEHD") && strings.Contains(norm, "ATMOS"):
		info.Audio = "TrueHD Atmos"
	case strings.Contains(norm, "TRUEHD"):
		info.Audio = "TrueHD"
	case strings.Contains(norm, "DTS X") || strings.Contains(upper, "DTS:X"):
		info.Audio = "DTS:X"
	case strings.Contains(norm, "DTS HD MA") || strings.Contains(norm, "DTSHD MA") || strings.Contains(norm, "DTS-HD"):
		info.Audio = "DTS-HD MA"
	case strings.Contains(norm, "ATMOS") && (strings.Contains(norm, "DDP") || strings.Contains(norm, "DD+") || strings.Contains(norm, "EAC3")):
		info.Audio = "DDP Atmos"
	case strings.Contains(norm, "FLAC"):
		info.Audio = "FLAC"
	case strings.Contains(norm, "LPCM") || strings.Contains(norm, "PCM"):
		info.Audio = "LPCM"
	case strings.Contains(norm, "DDP") || strings.Contains(norm, "EAC3") || strings.Contains(upper, "DD+"):
		info.Audio = "DDP"
	case strings.Contains(norm, "DTS"):
		info.Audio = "DTS"
	case strings.Contains(norm, "AC3") || strings.Contains(norm, "DD5 1") || strings.Contains(norm, " DD "):
		info.Audio = "AC3"
	case strings.Contains(norm, "AAC"):
		info.Audio = "AAC"
	}
	if m := channelsRe.FindStringSubmatch(title); len(m) == 2 {
		info.Channels = m[1]
	}

	// Editions
	for _, ed := range []struct {
		token string
		label string
	}{
		{"DIY", "DIY"},
		{"IMAX", "IMAX"},
		{"EXTENDED", "Extended"},
		{"DIRECTORS CUT", "Director's Cut"},
		{"PROPER", "PROPER"},
		{"REPACK", "REPACK"},
		{"HYBRID", "Hybrid"},
	} {
		if strings.Contains(norm, ed.token) {
			info.Editions = append(info.Editions, ed.label)
		}
	}

	// Release group
	trimmed := strings.TrimSpace(title)
	if m := groupRe.FindStringSubmatch(trimmed); len(m) == 2 {
		candidate := m[1]
		if !strings.EqualFold(candidate, "DL") && !strings.EqualFold(candidate, "MA") && !strings.EqualFold(candidate, "RAY") {
			info.Group = candidate
		}
	} else if m := bracketGrp.FindStringSubmatch(trimmed); len(m) == 2 {
		info.Group = m[1]
	}

	info.CleanTitle = extractCleanTitle(title)
	return info
}

// Score computes a deterministic quality + health score and transparent reasons for an Agent.
func Score(res *core.SearchResult, prefs ScorePreferences) (float64, []string) {
	if res == nil {
		return 0, nil
	}
	rel := res.Release
	if rel == nil {
		rel = Parse(res.Title)
		res.Release = rel
	}

	score := 0.0
	reasons := make([]string, 0, 6)

	// Swarm health
	switch {
	case res.Seeders >= 50:
		score += 30
		reasons = append(reasons, fmt.Sprintf("strong swarm (%d seeders)", res.Seeders))
	case res.Seeders >= 10:
		score += 22
		reasons = append(reasons, fmt.Sprintf("healthy swarm (%d seeders)", res.Seeders))
	case res.Seeders >= 3:
		score += 12
	case res.Seeders >= 1:
		score += 5
	default:
		score -= 25
		reasons = append(reasons, "zero seeders")
	}

	// Resolution score
	switch rel.Resolution {
	case "2160p":
		score += 24
	case "1080p":
		score += 18
	case "720p":
		score += 10
	}
	if prefs.PreferResolution != "" && strings.EqualFold(rel.Resolution, prefs.PreferResolution) {
		score += 20
		reasons = append(reasons, "matches preferred resolution "+rel.Resolution)
	}

	// Source fidelity score
	switch rel.Source {
	case "BDMV", "BD-ISO":
		score += 22
	case "REMUX":
		score += 20
	case "BluRay":
		score += 16
	case "WEB-DL":
		score += 14
	case "WEBRip":
		score += 8
	}
	if prefs.PreferSource != "" && strings.EqualFold(rel.Source, prefs.PreferSource) {
		score += 20
		reasons = append(reasons, "matches preferred source "+rel.Source)
	}

	if prefs.PreferCodec != "" && strings.EqualFold(rel.VideoCodec, prefs.PreferCodec) {
		score += 10
		reasons = append(reasons, "matches preferred codec "+rel.VideoCodec)
	}

	if len(rel.HDR) > 0 {
		score += 6
		reasons = append(reasons, "HDR:"+strings.Join(rel.HDR, "/"))
	}
	if strings.Contains(rel.Audio, "Atmos") || strings.Contains(rel.Audio, "TrueHD") || strings.Contains(rel.Audio, "DTS-HD") {
		score += 6
	}

	if res.Freeleech {
		bonus := 10.0
		if prefs.FreeleechBonus {
			bonus = 20.0
		}
		score += bonus
		reasons = append(reasons, "freeleech")
	}
	if res.Private {
		score += 5
	}

	return score, reasons
}

func extractCleanTitle(title string) string {
	clean := strings.NewReplacer(".", " ", "_", " ").Replace(title)
	if idx := yearRe.FindStringIndex(clean); idx != nil && idx[0] > 0 {
		return strings.TrimSpace(clean[:idx[0]])
	}
	if idx := seRe.FindStringIndex(clean); idx != nil && idx[0] > 0 {
		return strings.TrimSpace(clean[:idx[0]])
	}
	return strings.TrimSpace(clean)
}
