package torrentmeta

import (
	"bytes"
	"crypto/sha1"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/bencode"
	"github.com/Boulea7/bit/internal/core"
)

// CreateOptions configures .torrent file generation.
type CreateOptions struct {
	InputPath   string
	Name        string
	Trackers    []string
	WebSeeds    []string
	Private     bool
	Source      string
	Comment     string
	CreatedBy   string
	PieceLength int64
	IncludeJunk bool
}

var defaultJunkNames = map[string]bool{
	".ds_store":       true,
	"thumbs.db":       true,
	"desktop.ini":     true,
	".spotlight-v100": true,
	".trashes":        true,
}

// RecommendedPieceLength selects a PT/BD-compliant power-of-two piece size for totalBytes.
func RecommendedPieceLength(totalBytes int64, isBDMV bool) int64 {
	const (
		KiB = 1024
		MiB = 1024 * KiB
		GiB = 1024 * MiB
	)
	if isBDMV {
		if totalBytes >= 64*GiB {
			return 32 * MiB
		}
		if totalBytes >= 16*GiB {
			return 16 * MiB
		}
	}
	switch {
	case totalBytes <= 64*MiB:
		return 64 * KiB
	case totalBytes <= 256*MiB:
		return 256 * KiB
	case totalBytes <= 512*MiB:
		return 512 * KiB
	case totalBytes <= 1*GiB:
		return 1 * MiB
	case totalBytes <= 2*GiB:
		return 2 * MiB
	case totalBytes <= 8*GiB:
		return 4 * MiB
	case totalBytes <= 16*GiB:
		return 8 * MiB
	case totalBytes <= 64*GiB:
		return 16 * MiB
	default:
		return 32 * MiB
	}
}

// CreateTorrent builds a canonical BEP 3 (and optional BEP 27 private) .torrent payload from a file or directory.
func CreateTorrent(opts CreateOptions) ([]byte, *core.TorrentMeta, error) {
	if opts.InputPath == "" {
		return nil, nil, errors.New("input path is required")
	}
	stat, err := os.Stat(opts.InputPath)
	if err != nil {
		return nil, nil, err
	}

	name := opts.Name
	if name == "" {
		name = filepath.Base(filepath.Clean(opts.InputPath))
	}
	createdBy := opts.CreatedBy
	if createdBy == "" {
		createdBy = "bit/0.1"
	}

	type inputFile struct {
		absPath  string
		relParts []string
		length   int64
	}

	var files []inputFile
	var totalSize int64
	isDir := stat.IsDir()

	if !isDir {
		files = append(files, inputFile{
			absPath: opts.InputPath,
			length:  stat.Size(),
		})
		totalSize = stat.Size()
	} else {
		err := filepath.WalkDir(opts.InputPath, func(p string, d fs.DirEntry, walkErr error) error {
			if walkErr != nil {
				return walkErr
			}
			if d.IsDir() {
				if !opts.IncludeJunk && strings.HasPrefix(d.Name(), ".AppleDouble") {
					return filepath.SkipDir
				}
				return nil
			}
			if !opts.IncludeJunk && isJunkFilename(d.Name()) {
				return nil
			}
			info, statErr := d.Info()
			if statErr != nil {
				return statErr
			}
			if !info.Mode().IsRegular() {
				return nil
			}
			rel, relErr := filepath.Rel(opts.InputPath, p)
			if relErr != nil {
				return relErr
			}
			parts := strings.Split(filepath.ToSlash(rel), "/")
			files = append(files, inputFile{
				absPath:  p,
				relParts: parts,
				length:   info.Size(),
			})
			totalSize += info.Size()
			return nil
		})
		if err != nil {
			return nil, nil, err
		}
		if len(files) == 0 {
			return nil, nil, errors.New("input directory contains no regular files")
		}
		sort.Slice(files, func(i, j int) bool {
			return strings.Join(files[i].relParts, "/") < strings.Join(files[j].relParts, "/")
		})
	}

	metaFiles := make([]core.MetaFile, 0, len(files))
	for _, f := range files {
		rel := name
		if len(f.relParts) > 0 {
			rel = strings.Join(f.relParts, "/")
		}
		metaFiles = append(metaFiles, core.MetaFile{Path: rel, Length: f.length})
	}
	isBDMV, _ := detectBluRay(name, metaFiles)

	pieceLen := opts.PieceLength
	if pieceLen <= 0 {
		pieceLen = RecommendedPieceLength(totalSize, isBDMV)
	}
	if pieceLen < 16384 || (pieceLen&(pieceLen-1)) != 0 {
		return nil, nil, fmt.Errorf("piece length %d must be a power of two >= 16384", pieceLen)
	}

	// Stream pieces across concatenated files so large BDMV trees hash with O(pieceLen) memory.
	piecesBuf, err := hashFilesConcatenated(func() []string {
		paths := make([]string, len(files))
		for i, f := range files {
			paths[i] = f.absPath
		}
		return paths
	}(), pieceLen)
	if err != nil {
		return nil, nil, err
	}

	infoDict := map[string]any{
		"name":         name,
		"piece length": pieceLen,
		"pieces":       piecesBuf,
	}
	if opts.Private {
		infoDict["private"] = int64(1)
	}
	if opts.Source != "" {
		infoDict["source"] = opts.Source
	}

	if !isDir {
		infoDict["length"] = totalSize
	} else {
		fileList := make([]any, 0, len(files))
		for _, f := range files {
			pathAny := make([]any, len(f.relParts))
			for i, p := range f.relParts {
				pathAny[i] = p
			}
			fileList = append(fileList, map[string]any{
				"length": f.length,
				"path":   pathAny,
			})
		}
		infoDict["files"] = fileList
	}

	root := map[string]any{
		"info":          infoDict,
		"created by":    createdBy,
		"creation date": time.Now().Unix(),
	}
	if opts.Comment != "" {
		root["comment"] = opts.Comment
	}
	if len(opts.Trackers) > 0 {
		root["announce"] = opts.Trackers[0]
		if len(opts.Trackers) > 1 {
			tiers := make([]any, 0, len(opts.Trackers))
			for _, tr := range opts.Trackers {
				tiers = append(tiers, []any{tr})
			}
			root["announce-list"] = tiers
		}
	}
	if len(opts.WebSeeds) == 1 {
		root["url-list"] = opts.WebSeeds[0]
	} else if len(opts.WebSeeds) > 1 {
		ws := make([]any, len(opts.WebSeeds))
		for i, u := range opts.WebSeeds {
			ws[i] = u
		}
		root["url-list"] = ws
	}

	encoded, err := bencode.Encode(root)
	if err != nil {
		return nil, nil, err
	}
	meta, err := InspectBytes(encoded)
	if err != nil {
		return nil, nil, err
	}
	return encoded, meta, nil
}

func hashFilesConcatenated(paths []string, pieceLen int64) ([]byte, error) {
	var pieces bytes.Buffer
	h := sha1.New()
	var current int64
	buf := make([]byte, 256*1024)

	for _, p := range paths {
		f, err := os.Open(p)
		if err != nil {
			return nil, err
		}
		for {
			maxRead := int64(len(buf))
			if rem := pieceLen - current; rem < maxRead {
				maxRead = rem
			}
			n, rErr := f.Read(buf[:maxRead])
			if n > 0 {
				h.Write(buf[:n])
				current += int64(n)
				if current == pieceLen {
					pieces.Write(h.Sum(nil))
					h.Reset()
					current = 0
				}
			}
			if rErr == io.EOF {
				break
			}
			if rErr != nil {
				f.Close()
				return nil, rErr
			}
		}
		f.Close()
	}

	if current > 0 {
		pieces.Write(h.Sum(nil))
	}
	return pieces.Bytes(), nil
}

func isJunkFilename(name string) bool {
	lower := strings.ToLower(name)
	if defaultJunkNames[lower] {
		return true
	}
	if strings.HasPrefix(lower, "._") {
		return true
	}
	for _, suffix := range []string{".!qb", ".part", ".tmp", ".crdownload"} {
		if strings.HasSuffix(lower, suffix) {
			return true
		}
	}
	return false
}
