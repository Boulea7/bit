package core

import (
	"errors"
	"fmt"
)

// ErrorCode provides stable machine-readable error identifiers for CLI and MCP consumers.
type ErrorCode string

const (
	ErrCodeUnsupported          ErrorCode = "UNSUPPORTED_OPERATION"
	ErrCodeNotFound             ErrorCode = "NOT_FOUND"
	ErrCodePTBlocked            ErrorCode = "PT_WHITELIST_BLOCKED"
	ErrCodeAuthFailed           ErrorCode = "AUTH_FAILED"
	ErrCodeConfirmationRequired ErrorCode = "CONFIRMATION_REQUIRED"
	ErrCodeInvalidInput         ErrorCode = "INVALID_INPUT"
	ErrCodeDaemonUnreachable    ErrorCode = "DAEMON_UNREACHABLE"
	ErrCodeBackendError         ErrorCode = "BACKEND_ERROR"
)

// AppError wraps domain errors with structured codes and actionable remediation hints for agents.
type AppError struct {
	Code    ErrorCode      `json:"code"`
	Message string         `json:"message"`
	Hint    string         `json:"hint,omitempty"`
	Details map[string]any `json:"details,omitempty"`
	Cause   error          `json:"-"`
}

func (e *AppError) Error() string {
	if e == nil {
		return ""
	}
	if e.Hint != "" {
		return fmt.Sprintf("[%s] %s (hint: %s)", e.Code, e.Message, e.Hint)
	}
	return fmt.Sprintf("[%s] %s", e.Code, e.Message)
}

func (e *AppError) Unwrap() error {
	return e.Cause
}

func NewUnsupportedError(backend BackendKind, op string) *AppError {
	return &AppError{
		Code:    ErrCodeUnsupported,
		Message: fmt.Sprintf("backend %q does not support %s", backend, op),
		Hint:    "check profile capabilities with `bit profiles` or route this task to qBittorrent",
	}
}

func NewNotFoundError(kind, id string) *AppError {
	return &AppError{
		Code:    ErrCodeNotFound,
		Message: fmt.Sprintf("%s %q not found", kind, id),
	}
}

func NewPTBlockedError(profile string, kind BackendKind, suggested []string) *AppError {
	hint := "configure a PT-whitelisted backend (qbittorrent, transmission, deluge, or rtorrent) or pass --allow-private-native only for self-hosted trackers without client whitelists"
	if len(suggested) > 0 {
		hint = fmt.Sprintf("route to a configured PT-whitelisted profile: %v", suggested)
	}
	return &AppError{
		Code:    ErrCodePTBlocked,
		Message: fmt.Sprintf("blocked private torrent (BEP 27) on non-whitelisted backend %q (%s)", profile, kind),
		Hint:    hint,
		Details: map[string]any{
			"profile":            profile,
			"backend_kind":       kind,
			"suggested_profiles": suggested,
		},
	}
}

func NewConfirmationRequiredError(action string) *AppError {
	return &AppError{
		Code:    ErrCodeConfirmationRequired,
		Message: fmt.Sprintf("destructive action %q requires explicit confirmation", action),
		Hint:    "re-run with --confirm (CLI) or confirm=true (MCP), or preview first with --dry-run",
	}
}

func IsCode(err error, code ErrorCode) bool {
	var appErr *AppError
	if errors.As(err, &appErr) {
		return appErr.Code == code
	}
	return false
}
