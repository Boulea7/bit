package cli

import (
	"encoding/json"
	"fmt"
	"strings"
	"text/tabwriter"

	"github.com/Boulea7/bit/internal/core"
)

func (a *App) wantsStructured() bool {
	return a.Flags.JSON || a.Flags.JSONL
}

func (a *App) emitStructured(v any) error {
	projected, err := applyFieldProjection(v, a.Flags.Fields)
	if err != nil {
		return err
	}
	if a.Flags.JSONL {
		if slice, ok := projected.([]any); ok {
			enc := json.NewEncoder(a.Out)
			for _, item := range slice {
				if err := enc.Encode(item); err != nil {
					return err
				}
			}
			return nil
		}
		return json.NewEncoder(a.Out).Encode(projected)
	}
	enc := json.NewEncoder(a.Out)
	enc.SetIndent("", "  ")
	return enc.Encode(projected)
}

func (a *App) emitStructuredError(err error) error {
	payload := map[string]any{
		"ok":    false,
		"error": core.RedactString(err.Error()),
	}
	if appErr, ok := err.(*core.AppError); ok {
		payload["code"] = appErr.Code
		payload["message"] = core.RedactString(appErr.Message)
		if appErr.Hint != "" {
			payload["hint"] = appErr.Hint
		}
		if len(appErr.Details) > 0 {
			payload["details"] = appErr.Details
		}
	}
	enc := json.NewEncoder(a.Out)
	if !a.Flags.JSONL {
		enc.SetIndent("", "  ")
	}
	return enc.Encode(payload)
}

func applyFieldProjection(v any, fieldsCSV string) (any, error) {
	if strings.TrimSpace(fieldsCSV) == "" {
		return v, nil
	}
	keep := make(map[string]bool)
	for _, f := range strings.Split(fieldsCSV, ",") {
		if s := strings.TrimSpace(f); s != "" {
			keep[s] = true
		}
	}
	if len(keep) == 0 {
		return v, nil
	}
	raw, err := json.Marshal(v)
	if err != nil {
		return nil, err
	}
	var generic any
	if err := json.Unmarshal(raw, &generic); err != nil {
		return nil, err
	}
	return filterValueFields(generic, keep), nil
}

func filterValueFields(v any, keep map[string]bool) any {
	switch val := v.(type) {
	case map[string]any:
		out := make(map[string]any, len(keep))
		for k, item := range val {
			if keep[k] {
				out[k] = item
			}
		}
		return out
	case []any:
		out := make([]any, len(val))
		for i, item := range val {
			out[i] = filterValueFields(item, keep)
		}
		return out
	default:
		return v
	}
}

func (a *App) printTable(headers []string, rows [][]string) {
	tw := tabwriter.NewWriter(a.Out, 0, 2, 2, ' ', 0)
	fmt.Fprintln(tw, strings.Join(headers, "\t"))
	for _, row := range rows {
		fmt.Fprintln(tw, strings.Join(row, "\t"))
	}
	_ = tw.Flush()
}

func formatBytes(b int64) string {
	if b < 0 {
		return "-"
	}
	const unit = 1024
	if b < unit {
		return fmt.Sprintf("%d B", b)
	}
	div, exp := int64(unit), 0
	for n := b / unit; n >= unit; n /= unit {
		div *= unit
		exp++
	}
	return fmt.Sprintf("%.2f %ciB", float64(b)/float64(div), "KMGTPE"[exp])
}

func formatSpeed(bps int64) string {
	if bps <= 0 {
		return "0 B/s"
	}
	return formatBytes(bps) + "/s"
}

func shortHash(h string) string {
	if len(h) > 10 {
		return h[:10]
	}
	return h
}

func truncate(s string, max int) string {
	r := []rune(s)
	if len(r) <= max {
		return s
	}
	if max <= 3 {
		return string(r[:max])
	}
	return string(r[:max-3]) + "..."
}
