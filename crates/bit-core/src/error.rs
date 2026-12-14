use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Stable machine-readable error codes shared across CLI, REST API, Web UI, and MCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    UnsupportedOperation,
    NotFound,
    PtWhitelistBlocked,
    AuthFailed,
    ConfirmationRequired,
    InvalidInput,
    DaemonUnreachable,
    BackendError,
    InternalError,
}

#[derive(Debug, Error)]
#[error("[{code:?}] {message}")]
pub struct BitError {
    pub code: ErrorCode,
    pub message: String,
    pub hint: Option<String>,
    pub details: Option<serde_json::Value>,
}

pub type Result<T> = std::result::Result<T, BitError>;

impl BitError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
            details: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn unsupported(backend: &str, op: &str) -> Self {
        Self::new(
            ErrorCode::UnsupportedOperation,
            format!("backend \"{backend}\" does not support {op}"),
        )
        .with_hint("check profile capabilities with `bit profiles` or route to qBittorrent")
    }

    pub fn not_found(kind: &str, id: &str) -> Self {
        Self::new(ErrorCode::NotFound, format!("{kind} \"{id}\" not found"))
    }

    pub fn pt_blocked(profile: &str, kind: &str, suggested: &[String]) -> Self {
        let hint = if suggested.is_empty() {
            "configure a PT-whitelisted backend (qbittorrent, transmission, deluge, rtorrent) or pass --allow-private-native only for self-hosted trackers without whitelists".to_string()
        } else {
            format!("route to a configured PT-whitelisted profile: {suggested:?}")
        };
        Self::new(
            ErrorCode::PtWhitelistBlocked,
            format!(
                "blocked private torrent (BEP 27) on non-whitelisted backend \"{profile}\" ({kind})"
            ),
        )
        .with_hint(hint)
        .with_details(serde_json::json!({
            "profile": profile,
            "backend_kind": kind,
            "suggested_profiles": suggested,
        }))
    }

    pub fn confirmation_required(action: &str) -> Self {
        Self::new(
            ErrorCode::ConfirmationRequired,
            format!("destructive action \"{action}\" requires explicit confirmation"),
        )
        .with_hint(
            "re-run with --confirm (CLI) or confirm=true (MCP/API), or preview with --dry-run",
        )
    }

    pub fn auth_failed(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::AuthFailed, msg)
    }

    pub fn invalid_input(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, msg)
    }

    pub fn daemon_unreachable(url: &str, cause: impl std::fmt::Display) -> Self {
        Self::new(
            ErrorCode::DaemonUnreachable,
            format!("cannot reach bit server at {url}: {cause}"),
        )
        .with_hint("start the local daemon with `bit serve` or target an external profile with `-p <name>`")
    }

    pub fn backend(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::BackendError, msg)
    }

    pub fn exit_code(&self) -> i32 {
        match self.code {
            ErrorCode::NotFound => 3,
            ErrorCode::PtWhitelistBlocked => 4,
            ErrorCode::ConfirmationRequired => 5,
            ErrorCode::AuthFailed => 6,
            ErrorCode::DaemonUnreachable => 7,
            _ => 1,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ok": false,
            "code": self.code,
            "message": crate::redact::redact_string(&self.message),
            "hint": self.hint,
            "details": self.details,
        })
    }
}

impl From<std::io::Error> for BitError {
    fn from(err: std::io::Error) -> Self {
        Self::new(ErrorCode::InternalError, err.to_string())
    }
}

impl From<serde_json::Error> for BitError {
    fn from(err: serde_json::Error) -> Self {
        Self::new(ErrorCode::InvalidInput, err.to_string())
    }
}
