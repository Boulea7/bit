package cli

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/torrentmeta"
	"github.com/spf13/cobra"
)

func (a *App) addMetaCommands(root *cobra.Command) {
	metaCmd := &cobra.Command{
		Use:   "meta",
		Short: "Inspect, create, and PT/BD-audit .torrent files and magnet URIs offline",
	}

	metaCmd.AddCommand(&cobra.Command{
		Use:   "inspect <torrent-file-or-magnet>",
		Short: "Inspect metadata of a .torrent file or magnet link (passkeys redacted)",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			m, err := torrentmeta.InspectSource(args[0])
			if err != nil {
				return err
			}
			redacted := torrentmeta.RedactMeta(m)
			if a.wantsStructured() {
				return a.emitStructured(redacted)
			}
			fmt.Fprintf(a.Out, "Name:       %s\nFormat:     %s\nHash v1:    %s\nHash v2:    %s\nPrivate:    %v\nSource:     %s\nTotal Size: %s (%d files)\nPieces:     %d x %s\nBDMV/ISO:   BDMV=%v BD-ISO=%v\nTracker:    %s\n",
				redacted.Name, redacted.Format, redacted.InfoHashV1, redacted.InfoHashV2, redacted.Private,
				redacted.Source, formatBytes(redacted.TotalSize), redacted.FileCount, redacted.PieceCount,
				formatBytes(redacted.PieceLength), redacted.IsBDMV, redacted.IsBDISO, redacted.Announce)
			return nil
		},
	})

	var (
		outPath, sourceTag, comment, createdBy string
		trackers, webSeeds                     []string
		privateFlag, includeJunk               bool
		pieceSize                              int64
	)
	createCmd := &cobra.Command{
		Use:   "create <file-or-directory>",
		Short: "Create a PT/BD-compliant .torrent file with automatic piece-size selection",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			raw, meta, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{
				InputPath:   args[0],
				Trackers:    trackers,
				WebSeeds:    webSeeds,
				Private:     privateFlag,
				Source:      sourceTag,
				Comment:     comment,
				CreatedBy:   createdBy,
				PieceLength: pieceSize,
				IncludeJunk: includeJunk,
			})
			if err != nil {
				return err
			}
			if outPath == "" {
				outPath = filepath.Base(filepath.Clean(args[0])) + ".torrent"
			}
			if err := os.MkdirAll(filepath.Dir(outPath), 0o755); err != nil {
				return err
			}
			if err := os.WriteFile(outPath, raw, 0o600); err != nil {
				return err
			}
			redacted := torrentmeta.RedactMeta(meta)
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"output_path": outPath, "meta": redacted})
			}
			fmt.Fprintf(a.Out, "Created %s\nInfoHash: %s | Size: %s | Pieces: %d x %s | Private: %v\n",
				outPath, redacted.InfoHashV1, formatBytes(redacted.TotalSize), redacted.PieceCount, formatBytes(redacted.PieceLength), redacted.Private)
			return nil
		},
	}
	createCmd.Flags().StringVarP(&outPath, "output", "o", "", "Output .torrent path")
	createCmd.Flags().StringSliceVarP(&trackers, "tracker", "t", nil, "Tracker announce URL(s)")
	createCmd.Flags().StringSliceVar(&webSeeds, "webseed", nil, "WebSeed HTTP URL(s)")
	createCmd.Flags().BoolVar(&privateFlag, "private", false, "Set BEP 27 private=1 flag")
	createCmd.Flags().StringVar(&sourceTag, "source", "", "Set info.source tag (for cross-seed uniqueness)")
	createCmd.Flags().StringVar(&comment, "comment", "", "Torrent comment")
	createCmd.Flags().StringVar(&createdBy, "created-by", "bit/0.1", "Created-by string")
	createCmd.Flags().Int64Var(&pieceSize, "piece-size", 0, "Explicit piece size in bytes (0 = auto PT/BD ladder)")
	createCmd.Flags().BoolVar(&includeJunk, "include-junk", false, "Keep .DS_Store / Thumbs.db files")
	metaCmd.AddCommand(createCmd)

	metaCmd.AddCommand(&cobra.Command{
		Use:   "audit <torrent-file-or-directory>",
		Short: "Run PT & Blu-ray (BDMV/BD ISO) compliance checks",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			st, err := os.Stat(args[0])
			if err != nil {
				return err
			}
			var report *core.AuditReport
			if st.IsDir() {
				report, err = torrentmeta.AuditDirectory(args[0])
			} else {
				report, err = torrentmeta.AuditTorrentFile(args[0])
			}
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(report)
			}
			fmt.Fprintf(a.Out, "Audit Target: %s\nPassed: %v | PT Ready: %v | BD Compliant: %v | Recommended Piece: %s\n",
				report.Target, report.Passed, report.PTReady, report.BDCompliant, formatBytes(report.RecommendedPieceBytes))
			for _, iss := range report.Issues {
				fmt.Fprintf(a.Out, "  [%s] %s: %s\n", strings.ToUpper(iss.Severity), iss.Code, iss.Message)
				if iss.Hint != "" {
					fmt.Fprintf(a.Out, "      hint: %s\n", iss.Hint)
				}
			}
			return nil
		},
	})

	root.AddCommand(metaCmd)
}
