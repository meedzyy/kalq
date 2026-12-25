//! Registration failures name the table's namespace as well as its name.
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::{Engine, EngineConfig};

fn missing(name: &str, schema: Option<&str>) -> TableDef {
    TableDef {
        name: name.into(),
        source: Source {
            path: Some(format!("data/missing-{}.csv", schema.unwrap_or("main"))),
            ..Default::default()
        },
        format: Format::Csv,
        options: Default::default(),
        schema: schema.map(Into::into),
    }
}

#[test]
fn registration_failures_carry_namespace_and_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/ok.csv"), "x\n1\n").unwrap();
    project.add_table(missing("T", Some("old"))).unwrap();
    project
        .add_table(TableDef {
            name: "T".into(),
            source: Source {
                path: Some("data/ok.csv".into()),
                ..Default::default()
            },
            format: Format::Csv,
            options: Default::default(),
            schema: Some("new".into()),
        })
        .unwrap();
    let (engine, failures) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].schema.as_deref(), Some("old"));
    assert_eq!(failures[0].name, "T");
    assert!(failures[0].is_for(Some("OLD"), "t"));
    assert!(!failures[0].is_for(Some("new"), "T"));
    assert!(!failures[0].is_for(None, "T"));
    assert_eq!(
        engine
            .query("SELECT x FROM \"new\".\"T\"")
            .unwrap()
            .row_count(),
        1
    );
    // The name-only form is unchanged for existing callers.
    let (_e, errs) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].0, "T");
}
