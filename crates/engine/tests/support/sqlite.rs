//! Test expectations come from the release manifest, independently of the resolver.
use kalq_engine::{Engine, EngineConfig};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct Fixture {
    pub version: String,
    pub platform: String,
    pub pinned: bool,
    #[allow(dead_code)] // Only subprocess tests need the release staging target.
    pub rust_target: String,
}

impl Fixture {
    pub fn current() -> Self {
        let probe = Engine::open_memory().unwrap();
        let scalar = |sql| {
            probe.query(sql).unwrap().rows[0][0]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let version = scalar("PRAGMA version");
        let platform = scalar("PRAGMA platform");
        let manifest: Value =
            serde_json::from_str(include_str!("../../duckdb-extensions.json")).unwrap();
        assert_eq!(manifest["duckdb_version"], version);
        let pin = manifest["platforms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["platform"] == platform);
        let pinned = match pin.map(|p| p["status"].as_str().unwrap()) {
            Some("pinned") => true,
            Some("unavailable") => false,
            None => panic!("missing test expectation for DuckDB platform {platform}"),
            Some(other) => panic!("unexpected manifest status: {other}"),
        };
        Self {
            version,
            platform,
            pinned,
            rust_target: pin.unwrap()["rust_target"].as_str().unwrap().to_owned(),
        }
    }

    pub fn path(&self, root: &Path) -> PathBuf {
        root.join(&self.version)
            .join(&self.platform)
            .join("sqlite_scanner.duckdb_extension")
    }

    pub fn config(&self) -> EngineConfig {
        let root = std::env::var_os("KALQ_DUCKDB_EXT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_exe()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .join("duckdb-extensions")
            });
        if self.pinned {
            let path = self.path(&root);
            assert!(path.is_file(), "missing signed fixture: {} (stage it beside the test binary or set KALQ_DUCKDB_EXT_DIR)", path.display());
        }
        EngineConfig {
            sqlite_extension_dir: Some(root),
            ..Default::default()
        }
    }

    pub fn assert_unavailable(&self, error: impl std::fmt::Display) {
        assert!(!self.pinned);
        let error = error.to_string();
        assert!(
            error.contains("SQLite import is unavailable on this platform")
                && error.contains(&self.platform),
            "{error}"
        );
    }
}
