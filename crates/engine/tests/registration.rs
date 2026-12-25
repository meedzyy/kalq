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

/// A table whose file is gone is named when the project opens and again when a query uses it;
/// DuckDB's own "does not exist" would hide the real reason.
#[test]
fn a_query_on_an_unloaded_table_says_why_it_could_not_be_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    let file = project.dir.join("data/gdp_race.csv");
    std::fs::write(&file, "x\n1\n").unwrap();
    project
        .add_table(TableDef {
            name: "gdp_race".into(),
            source: Source {
                path: Some("data/gdp_race.csv".into()),
                ..Default::default()
            },
            format: Format::Csv,
            options: Default::default(),
            schema: None,
        })
        .unwrap();
    std::fs::rename(&file, dir.path().join("moved.csv")).unwrap();
    let (engine, failures) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    assert_eq!(failures.len(), 1, "{failures:?}");
    for sql in [
        "SELECT x FROM gdp_race",
        "SELECT * FROM (SELECT x FROM gdp_race) q",
    ] {
        for text in [
            engine.query(sql).unwrap_err().to_string(),
            engine.query_checked(sql).unwrap_err().to_string(),
        ] {
            assert!(
                text.contains("table 'gdp_race' could not be loaded when the project was opened"),
                "{text}"
            );
            assert!(!text.contains("does not exist!"), "{text}");
        }
    }
    // A table that was never in the project keeps DuckDB's own message.
    let other = engine
        .query("SELECT x FROM never_there")
        .unwrap_err()
        .to_string();
    assert!(other.contains("does not exist"), "{other}");
}

fn csv_table(name: &str, path: &str) -> TableDef {
    TableDef {
        name: name.into(),
        source: Source {
            path: Some(path.into()),
            ..Default::default()
        },
        format: Format::Csv,
        options: Default::default(),
        schema: None,
    }
}

/// A project table is one file. A table file that is not there is reported with its name and the
/// two likely reasons, on every system; `*` and `?` additionally mean "several were meant" (on
/// Windows they cannot be in a name; on Mac and Linux a name may hold them, so both are said).
/// A bracket alone is an ordinary character (`a[1].csv`). Files and folders whose real names hold
/// brackets work (the project's own folder: see the next test).
#[test]
fn a_missing_table_file_is_named_and_patterns_are_not_called_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Reports 2026");
    let mut project = Project::init(&root).unwrap();
    std::fs::write(root.join("data/a[1].csv"), "x\n5\n").unwrap();
    std::fs::write(root.join("data/a1.csv"), "x\n7\n").unwrap();
    std::fs::create_dir(root.join("data/[q]")).unwrap();
    std::fs::write(root.join("data/[q]/b.csv"), "x\n6\n").unwrap();
    std::fs::create_dir(root.join("data/part-1")).unwrap();
    std::fs::write(root.join("data/part-1/f.csv"), "x\n1\n").unwrap();
    // Files that were there and have been moved away.
    std::fs::write(root.join("data/moved[2].csv"), "x\n2\n").unwrap();
    std::fs::write(root.join("data/moved-plain.csv"), "x\n3\n").unwrap();
    project.tables = vec![
        csv_table("Br", "data/a[1].csv"),
        csv_table("InBr", "data/[q]/b.csv"),
        csv_table("Parts", "data/part-*/f.csv"),
        csv_table("Deep", "data/**/b.csv"),
        csv_table("Q", "data/a?.csv"),
        csv_table("Class", "data/a[0-9].csv"),
        csv_table("MovedBr", "data/moved[2].csv"),
        csv_table("MovedPlain", "data/moved-plain.csv"),
    ];
    std::fs::rename(root.join("data/moved[2].csv"), dir.path().join("away1.csv")).unwrap();
    std::fs::rename(
        root.join("data/moved-plain.csv"),
        dir.path().join("away2.csv"),
    )
    .unwrap();
    let (engine, failures) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    let failed: Vec<&str> = failures.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        failed,
        ["Parts", "Deep", "Q", "Class", "MovedBr", "MovedPlain"],
        "{failures:?}"
    );
    let text_of = |name: &str| {
        failures
            .iter()
            .find(|f| f.name == name)
            .unwrap()
            .error
            .to_string()
    };
    for name in ["Parts", "Deep", "Q"] {
        let text = text_of(name);
        let many = if cfg!(windows) {
            text.starts_with("Kalq opens one file per table;")
                && text.ends_with("stands for several. Add them one by one.")
        } else {
            text.starts_with("Kalq can't find the file '")
                && text.ends_with("if several files were meant, add them one by one.")
        };
        assert!(many, "{name}: {text}");
    }
    // A bracket alone, moved away, or no special character at all: not found, with the name,
    // and never "stands for several" and never "io error".
    for (name, shown) in [
        ("Class", "a[0-9].csv"),
        ("MovedBr", "moved[2].csv"),
        ("MovedPlain", "moved-plain.csv"),
    ] {
        let text = text_of(name);
        assert!(
            text.starts_with("Kalq can't find the file '")
                && text.contains(shown)
                && text.ends_with("Was it moved or renamed? One table is one file."),
            "{name}: {text}"
        );
        assert!(
            !text.contains("stands for several") && !text.contains("io error"),
            "{text}"
        );
    }
    // The file called a[1].csv reads as itself, not also as a1.csv.
    let sum = |sql: &str| engine.query(sql).unwrap().rows[0][0].clone();
    assert_eq!(sum("SELECT sum(x) FROM Br"), serde_json::json!(5));
    assert_eq!(sum("SELECT sum(x) FROM InBr"), serde_json::json!(6));
    // A query on a table that could not be loaded says why, in the same words.
    let said = engine
        .query("SELECT * FROM MovedBr")
        .expect_err("must fail")
        .to_string();
    assert!(
        said.contains("Kalq can't find the file") && said.contains("moved[2].csv"),
        "{said}"
    );
}

/// The project's own folder, or one above it, holds a bracket. The lock compares paths as plain
/// text, and the reader needs the bracket escaped, so the two never agree. The lock is not widened
/// for it: the table is refused with one sentence that names the folder and the way out.
#[test]
fn a_project_folder_with_a_bracket_is_refused_with_the_way_out() {
    let dir = tempfile::tempdir().unwrap();
    for (path, named) in [
        ("Reports [2026]", "Reports [2026]"),
        ("Old [1]/Reports", "Old [1]"),
    ] {
        let root = dir.path().join(path);
        let mut project = Project::init(&root).unwrap();
        std::fs::write(root.join("data/a.csv"), "x\n5\n").unwrap();
        // What the reader would take the unescaped name for: it must not be read instead.
        let twin = dir.path().join("Reports 2").join("data");
        std::fs::create_dir_all(&twin).unwrap();
        std::fs::write(twin.join("a.csv"), "x\n9\n").unwrap();
        project.tables = vec![
            csv_table("A", "data/a.csv"),
            csv_table("Moved", "data/moved.csv"),
        ];
        let (engine, failures) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
        assert_eq!(failures.len(), 2, "{failures:?}");
        let text = failures[0].error.to_string();
        assert!(
            text.starts_with("Kalq can't open this table because")
                && text.contains(&format!("'{named}'"))
                && text.ends_with("Rename the folder and open the project again."),
            "{text}"
        );
        // A file that is not there is still called missing.
        let text = failures[1].error.to_string();
        assert!(text.starts_with("Kalq can't find the file"), "{text}");
        assert!(engine.query("SELECT * FROM A").is_err());
    }
}

/// Mac and Linux only: a file whose own name holds `*` or `?` can exist. Present, it is read as
/// that one file; moved away, the sentence says both things.
#[cfg(unix)]
#[test]
fn a_file_with_a_star_in_its_name_is_one_file_and_missing_says_both() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/b*.csv"), "x\n8\n").unwrap();
    std::fs::write(project.dir.join("data/c*.csv"), "x\n9\n").unwrap();
    project.tables = vec![
        csv_table("Star", "data/b*.csv"),
        csv_table("Gone", "data/c*.csv"),
    ];
    std::fs::rename(project.dir.join("data/c*.csv"), dir.path().join("away.csv")).unwrap();
    let (engine, failures) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    assert_eq!(failures.len(), 1, "{failures:?}");
    let text = failures[0].error.to_string();
    assert!(
        text.contains("Kalq can't find the file")
            && text.contains("c*.csv")
            && text.contains("add them one by one"),
        "{text}"
    );
    assert_eq!(
        engine.query("SELECT sum(x) FROM Star").unwrap().rows[0][0],
        serde_json::json!(8)
    );
}

fn schema_table(name: &str, schema: Option<&str>, path: &str) -> TableDef {
    TableDef {
        schema: schema.map(Into::into),
        ..csv_table(name, path)
    }
}

/// The list of tables that could not be loaded is kept right: a table that loads later, or is
/// dropped, is not reported any more, and the namespace counts.
#[test]
fn the_unloaded_list_follows_added_and_dropped_tables_and_namespaces() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/there.csv"), "x\n1\n").unwrap();
    // `s.t` fails (file missing); `other.t` exists; `u` (default namespace) fails.
    project.tables = vec![
        schema_table("t", Some("s"), "data/missing-s.csv"),
        schema_table("t", Some("other"), "data/there.csv"),
        schema_table("u", None, "data/missing-u.csv"),
    ];
    let (engine, failures) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    assert_eq!(failures.len(), 2, "{failures:?}");
    let say = |sql: &str| engine.query(sql).expect_err("must fail").to_string();

    // The failed `s.t` is explained for `s.t`, and only for it.
    assert!(say("SELECT * FROM s.t").contains("table 't' could not be loaded"));
    let never = say("SELECT * FROM other.t2");
    assert!(
        never.contains("does not exist") && !never.contains("could not be loaded"),
        "{never}"
    );
    // A failed `u` in the default namespace does not explain a missing `other.u`.
    assert!(say("SELECT * FROM u").contains("table 'u' could not be loaded"));
    let elsewhere = say("SELECT * FROM other.u");
    assert!(!elsewhere.contains("could not be loaded"), "{elsewhere}");

    // Added successfully later: the file is there now, the table registers, then it is dropped
    // from the catalog; the old failure must not come back.
    std::fs::write(project.dir.join("data/missing-u.csv"), "x\n2\n").unwrap();
    engine
        .register_table(&project, &schema_table("u", None, "data/missing-u.csv"))
        .unwrap();
    assert_eq!(
        engine.query("SELECT sum(x) FROM u").unwrap().rows[0][0],
        serde_json::json!(2)
    );
    engine.exec("DROP VIEW u").unwrap();
    let after = say("SELECT * FROM u");
    assert!(
        after.contains("does not exist") && !after.contains("could not be loaded"),
        "{after}"
    );

    // Dropped by the caller: the failure is forgotten.
    engine.forget_unloaded(Some("s"), "T");
    let forgotten = say("SELECT * FROM s.t");
    assert!(!forgotten.contains("could not be loaded"), "{forgotten}");
}

/// Registering a table runs the check of the way to its file (`register::check_way`). The check
/// is on for Windows only, so the test switches it on; with `register` no longer calling it, the
/// table would fail with the plain "inside the project" refusal instead of our link sentence.
/// The project is also reached through another spelling (a link to its folder) to show that the
/// way is checked then too.
#[cfg(unix)]
#[test]
fn registering_a_table_checks_the_way_to_its_file() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let real = base.join("a/b/c/proj");
    let project = Project::init(&real).unwrap();
    let outside = base.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("peer.csv"), "x\n2\n").unwrap();
    std::fs::write(real.join("data/ok.csv"), "x\n1\n").unwrap();
    let (engine, failures) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    // A link made after opening, to a folder outside, and the project spelled through a link.
    symlink(&outside, real.join("data/out")).unwrap();
    let spelled = base.join("L");
    symlink(&real, &spelled).unwrap();
    let mut through = Project::load(&real).unwrap();
    through.dir = spelled;
    let leaving = csv_table("Leaving", "data/out/peer.csv");
    let fine = csv_table("Fine", "data/ok.csv");
    engine.set_link_checks(true);
    let said = engine
        .register_table(&through, &leaving)
        .expect_err("a table behind a link that leads out must not load")
        .to_string();
    assert!(
        said.contains("holds a link") && said.contains("outside the project"),
        "{said}"
    );
    assert!(
        !said.starts_with("invalid project:") && !said.starts_with("io error:"),
        "{said}"
    );
    // The same table with the checks off (the Mac and Linux default): refused later, by the
    // general rule, with another sentence. This is what shows the call is made.
    engine.set_link_checks(false);
    let general = engine
        .register_table(&through, &leaving)
        .expect_err("still refused")
        .to_string();
    assert!(!general.contains("holds a link"), "{general}");
    // A table whose way holds no link loads with the checks on.
    engine.set_link_checks(true);
    engine.register_table(&through, &fine).unwrap();
}
