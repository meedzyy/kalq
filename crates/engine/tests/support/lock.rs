//! Shared assertions for both the engine and CLI project catalogs.
use kalq_engine::{quote_lit, Engine};
use std::path::Path;

pub fn assert_path_load_blocked(engine: &Engine, path: &Path) {
    assert_extension_blocked(
        engine,
        &format!("LOAD {}", quote_lit(path.to_str().unwrap())),
    );
}

pub fn assert_extension_blocked(engine: &Engine, stmt: &str) {
    let error = engine.exec(stmt).unwrap_err().to_string();
    assert!(
        error.contains("Permission Error")
            && (error.contains("disabled") || error.contains("Cannot access")),
        "expected a configuration refusal for `{stmt}`, got {error}"
    );
}
