//! kalq-io: exports, import helpers and reproducible bundles.
#![forbid(unsafe_code)]

mod bundle;
mod export;
mod import;
#[cfg(test)]
mod tests;

pub use bundle::{
    export_bundle, export_bundle_with_overwrite, verify_bundle, BundleExtras, FileEntry, Manifest,
    VerifyReport,
};
pub use export::{export, ExportFormat};
pub use import::{
    import_file, import_file_with, import_file_with_format, sniff_format, stage_file, ImportMode,
};
pub use kalq_core::{Error, Result};

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}
