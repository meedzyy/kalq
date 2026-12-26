//! The obsolete `.queries.yaml`: taken over once, and never lost when it can't be read.
use kalq_cli::ops::{self, Ctx};
use kalq_engine::EngineConfig;

const QUERY: &str = "- name: big\n  source: t\n  steps: []\n";

fn open_with(text: &str) -> (tempfile::TempDir, Ctx) {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("old queries")).unwrap();
    std::fs::write(dir.path().join(".queries.yaml"), text).unwrap();
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    (dir, ctx)
}

#[test]
fn an_unreadable_file_stays_and_is_reported() {
    for text in [
        "queries: [broken",
        "queries: 5",
        "queries:\n  - nonsense: 1\n",
    ] {
        let (dir, ctx) = open_with(text);
        let kept = std::fs::read_to_string(dir.path().join(".queries.yaml")).unwrap();
        assert_eq!(kept, text);
        assert!(
            ctx.warnings.iter().any(|w| w.contains(".queries.yaml")),
            "{text}: {:?}",
            ctx.warnings
        );
    }
}

#[test]
fn a_readable_file_is_taken_over_and_kept_under_another_name() {
    let indented = format!("queries:\n{QUERY}");
    for text in [QUERY, indented.as_str()] {
        let (dir, ctx) = open_with(text);
        assert_eq!(ctx.project.queries.len(), 1, "{:?}", ctx.warnings);
        assert!(!dir.path().join(".queries.yaml").exists());
        let kept = std::fs::read_to_string(dir.path().join(".queries.yaml.old")).unwrap();
        assert_eq!(kept, text);
    }
}
