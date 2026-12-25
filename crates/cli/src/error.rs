//! Error type shared by every operation; serialises to the stable JSON error shape.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct SpanOut {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct OpError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<SpanOut>,
}

pub type Result<T> = std::result::Result<T, OpError>;

impl OpError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        OpError {
            code: code.into(),
            message: message.into(),
            span: None,
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid", message)
    }
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new("usage", message)
    }
    pub fn read_only(what: &str) -> Self {
        Self::new("read_only", format!("{what} is disabled in read-only mode"))
    }
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for OpError {}

impl From<kalq_core::Error> for OpError {
    fn from(e: kalq_core::Error) -> Self {
        use kalq_core::Error as E;
        let code = match &e {
            E::Io(_) => "io",
            E::Yaml(_) => "yaml",
            E::Json(_) => "json",
            E::Engine(_) => "engine",
            E::Invalid(_) | E::Plain(_) | E::DatabaseUnavailable => "invalid",
            E::NotFound(_) => "not_found",
            // The engine's checked-execution guard refused the SQL: a read-only refusal.
            E::Unsupported(m) if m.starts_with(kalq_engine::CHECKED_REFUSAL) => "read_only",
            E::Unsupported(_) => "unsupported",
            E::Cancelled => "cancelled",
        };
        OpError::new(code, e.to_string())
    }
}

impl From<kalq_formula::FormulaError> for OpError {
    fn from(e: kalq_formula::FormulaError) -> Self {
        OpError {
            code: "formula".into(),
            message: format!("{} {}", e.code, e.message),
            span: Some(SpanOut {
                start: e.span.start,
                end: e.span.end,
            }),
        }
    }
}

impl From<kalq_analysis::Error> for OpError {
    fn from(e: kalq_analysis::Error) -> Self {
        OpError::new("analysis", e.to_string())
    }
}

impl From<std::io::Error> for OpError {
    fn from(e: std::io::Error) -> Self {
        OpError::new("io", e.to_string())
    }
}

impl From<serde_json::Error> for OpError {
    fn from(e: serde_json::Error) -> Self {
        OpError::new("json", e.to_string())
    }
}

impl From<serde_yaml::Error> for OpError {
    fn from(e: serde_yaml::Error) -> Self {
        OpError::new("yaml", e.to_string())
    }
}
