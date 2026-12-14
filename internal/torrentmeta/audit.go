package torrentmeta

import (
	"io/fs"
	"os"
	"path/filepath"
	"strings"

	"github.com/Boulea7/bit/internal/core"
)

// AuditTorrentFile evaluates a .torrent file against PT and Blu-ray (BDMV/BD ISO) compliance rules.
func AuditTorrentFile(path string) (*core.AuditReport, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	return AuditTorrentBytes(path, data)
}

// AuditTorrentBytes evaluates raw .torrent bytes against PT and BD compliance rules.
func AuditTorrentBytes(target string, data []byte) (*core.AuditReport, error) {
	meta, err := InspectBytes(data)
	if err != nil {
		return nil, err
	}
	recPiece := RecommendedPieceLength(meta.TotalSize, meta.IsBDMV)
	report := &core.AuditReport{
		Target:                target,
		Passed:                true,
		PTReady:               meta.Private,
		BDCompliant:           true,
		RecommendedPieceBytes: recPiece,
		Meta:                  RedactMeta(meta),
		Issues:                make([]core.AuditIssue, 0),
	}

	addIssue := func(severity, code, msg, hint string) {
		report.Issues = append(report.Issues, core.AuditIssue{
			Severity: severity,
			Code:     code,
			Message:  msg,
			Hint:     hint,
		})
		if severity == "error" {
			report.Passed = false
		}
	}

	if !meta.Private {
		addIssue(
			"warning",
			"NOT_PRIVATE",
			"BEP 27 private flag is not set (private != 1)",
			"Private trackers require private=1 to disable DHT/PEX/LSD; re-create with `bit meta create --private` for PT uploads",
		)
	}

	if meta.Format == "v2" {
		addIssue(
			"warning",
			"BT_V2_ONLY",
			"Torrent uses BitTorrent v2-only format (BEP 52)",
			"Many NexusPHP/Gazelle private trackers still reject v2-only torrents; prefer v1 for broad PT compatibility",
		)
	}

	if meta.ContainsPasskey {
		addIssue(
			"warning",
			"EMBEDDED_PASSKEY",
			"Announce URL embeds a passkey or secret token",
			"Never redistribute this .torrent file publicly; `bit` automatically redacts passkeys in CLI/MCP outputs",
		)
	}

	if meta.Announce != "" && strings.HasPrefix(strings.ToLower(meta.Announce), "http://") {
		addIssue(
			"info",
			"PLAINTEXT_HTTP_TRACKER",
			"Primary tracker uses unencrypted HTTP instead of HTTPS",
			"Prefer HTTPS announce URLs when offered by the tracker to protect passkeys in transit",
		)
	}

	if meta.PieceCount > 3000 {
		addIssue(
			"warning",
			"HIGH_PIECE_COUNT",
			"Piece count exceeds 3000, creating a bloated .torrent file and slow hash checks",
			"Use a larger piece size (for example 16 MiB for BD25/BD50 or 32 MiB for UHD BD66/BD100)",
		)
	}
	if meta.TotalSize >= (16<<30) && meta.PieceLength > 0 && meta.PieceLength < (8<<20) {
		addIssue(
			"warning",
			"SMALL_PIECE_FOR_LARGE_RELEASE",
			"Large release (>16 GiB) uses pieces smaller than 8 MiB",
			"PT/BD release rules typically expect 16 MiB or 32 MiB pieces for full discs and remuxes",
		)
	}

	// Check for junk or incomplete temp files.
	for _, f := range meta.Files {
		base := filepath.Base(f.Path)
		if isJunkFilename(base) {
			addIssue(
				"error",
				"JUNK_FILE_INCLUDED",
				"Release includes disallowed OS/temp junk file: "+f.Path,
				"Remove OS metadata or incomplete files before creating the torrent",
			)
		}
	}

	if meta.IsBDMV {
		auditBDMVPaths(meta.Files, &report.BDCompliant, addIssue)
	}

	if report.PTReady && !report.Passed {
		report.PTReady = false
	}
	return report, nil
}

// AuditDirectory inspects a local release folder before creating a torrent.
func AuditDirectory(dir string) (*core.AuditReport, error) {
	files := make([]core.MetaFile, 0)
	var total int64
	err := filepath.WalkDir(dir, func(p string, d fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if d.IsDir() {
			return nil
		}
		info, statErr := d.Info()
		if statErr != nil {
			return statErr
		}
		rel, _ := filepath.Rel(dir, p)
		files = append(files, core.MetaFile{
			Path:   filepath.ToSlash(rel),
			Length: info.Size(),
		})
		total += info.Size()
		return nil
	})
	if err != nil {
		return nil, err
	}

	name := filepath.Base(filepath.Clean(dir))
	isBDMV, isBDISO := detectBluRay(name, files)
	recPiece := RecommendedPieceLength(total, isBDMV)
	report := &core.AuditReport{
		Target:                dir,
		Passed:                true,
		PTReady:               true,
		BDCompliant:           true,
		RecommendedPieceBytes: recPiece,
		Meta: &core.TorrentMeta{
			Format:    "directory",
			Name:      name,
			TotalSize: total,
			FileCount: len(files),
			Files:     files,
			IsBDMV:    isBDMV,
			IsBDISO:   isBDISO,
		},
		Issues: make([]core.AuditIssue, 0),
	}

	addIssue := func(severity, code, msg, hint string) {
		report.Issues = append(report.Issues, core.AuditIssue{
			Severity: severity,
			Code:     code,
			Message:  msg,
			Hint:     hint,
		})
		if severity == "error" {
			report.Passed = false
			report.PTReady = false
		}
	}

	for _, f := range files {
		if isJunkFilename(filepath.Base(f.Path)) {
			addIssue(
				"error",
				"JUNK_FILE_INCLUDED",
				"Directory contains disallowed OS/temp junk file: "+f.Path,
				"Delete junk files or use `bit meta create` which strips them automatically",
			)
		}
	}
	if isBDMV {
		auditBDMVPaths(files, &report.BDCompliant, addIssue)
	}
	return report, nil
}

func auditBDMVPaths(files []core.MetaFile, bdCompliant *bool, addIssue func(severity, code, msg, hint string)) {
	var hasIndex, hasMovieObj, hasStream, hasCert, hasArchive bool
	for _, f := range files {
		lower := strings.ToLower(filepath.ToSlash(f.Path))
		if strings.HasSuffix(lower, "/bdmv/index.bdmv") || lower == "bdmv/index.bdmv" {
			hasIndex = true
		}
		if strings.HasSuffix(lower, "/bdmv/movieobject.bdmv") || lower == "bdmv/movieobject.bdmv" {
			hasMovieObj = true
		}
		if (strings.Contains(lower, "bdmv/stream/") || strings.HasPrefix(lower, "bdmv/stream/")) && strings.HasSuffix(lower, ".m2ts") {
			hasStream = true
		}
		if strings.Contains(lower, "certificate/") || strings.HasPrefix(lower, "certificate/") {
			hasCert = true
		}
		if strings.HasSuffix(lower, ".rar") || strings.HasSuffix(lower, ".zip") || strings.HasSuffix(lower, ".7z") {
			hasArchive = true
		}
	}

	if !hasIndex || !hasMovieObj || !hasStream {
		*bdCompliant = false
		addIssue(
			"error",
			"BDMV_STRUCTURE_INCOMPLETE",
			"BDMV release is missing required index.bdmv, MovieObject.bdmv, or STREAM/*.m2ts files",
			"Ensure the complete untouched BDMV folder structure is preserved",
		)
	}
	if !hasCert {
		addIssue(
			"warning",
			"BDMV_MISSING_CERTIFICATE",
			"BDMV release has no CERTIFICATE directory",
			"Many PT/BD trackers require preserving the CERTIFICATE folder alongside BDMV",
		)
	}
	if hasArchive {
		*bdCompliant = false
		addIssue(
			"error",
			"BDMV_ARCHIVED",
			"BDMV release contains RAR/ZIP/7z archives",
			"Private Blu-ray trackers forbid packing BDMV folders in compressed archives",
		)
	}
}
