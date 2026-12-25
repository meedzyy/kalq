//! kalq-cli: the `kalq` command line plus the shared operations layer (`ops`) used by the MCP
//! server and the future desktop GUI.
#![forbid(unsafe_code)]

pub mod catalog;
pub mod cli;
pub mod error;
pub mod ops;
pub mod render;
pub mod udf;

pub use error::{OpError, Result};
pub use ops::Ctx;

/// Stable machine envelope: `{"ok":true,"data":...}` / `{"ok":false,"error":{...}}`.
pub fn envelope_ok(data: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({"ok": true, "data": data})
}

pub fn envelope_err(e: &OpError) -> serde_json::Value {
    serde_json::json!({"ok": false, "error": e})
}
