#![cfg(test)]
use super::*;
use kalq_core::{ChartDef, Format, FormulaDef, Project, Source, Syntax, TableDef};
use kalq_engine::Engine;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

fn td(name: &str, path: &str, format: Format, schema: Option<&str>) -> TableDef {
    TableDef {
        name: name.into(),
        source: Source {
            path: Some(path.into()),
            ..Default::default()
        },
        format,
        options: Default::default(),
        schema: schema.map(Into::into),
    }
}

fn sample_project(dir: &Path) -> Project {
    fs::write(
        dir.join("orders.csv"),
        "Region,Amount,Day\nEU,10.5,2024-01-02\nUS,20,2024-01-03\nEU,,2024-01-04\n",
    )
    .unwrap();
    let mut p = Project::new("demo", dir);
    p.tables = vec![td("Orders", "orders.csv", Format::Csv, None)];
    p
}

fn engine(dir: &Path) -> Engine {
    Engine::open(&sample_project(dir)).unwrap()
}

const Q: &str = r#"SELECT * FROM Orders ORDER BY "Region", "Amount""#;

// ------------------------------------------------------------------ export

#[test]
fn export_csv() {
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.csv");
    assert_eq!(export(&e, Q, ExportFormat::Csv, &out).unwrap(), 3);
    let s = fs::read_to_string(&out).unwrap();
    assert!(s.starts_with("Region,Amount,Day\n"));
    assert!(s.contains("EU,10.5,2024-01-02"));
}

#[test]
fn export_tsv() {
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.tsv");
    export(&e, Q, ExportFormat::Tsv, &out).unwrap();
    assert!(fs::read_to_string(&out)
        .unwrap()
        .starts_with("Region\tAmount\tDay\n"));
}

#[test]
fn export_parquet_zstd() {
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.parquet");
    assert_eq!(export(&e, Q, ExportFormat::Parquet, &out).unwrap(), 3);
    let r = e
        .query(&format!(
            "SELECT DISTINCT compression FROM parquet_metadata('{}')",
            out.display()
        ))
        .unwrap();
    assert_eq!(r.rows[0][0], serde_json::json!("ZSTD"));
    let c = e
        .query(&format!(
            "SELECT COUNT(*) FROM read_parquet('{}')",
            out.display()
        ))
        .unwrap();
    assert_eq!(c.rows[0][0], serde_json::json!(3));
}

#[test]
fn export_json_array() {
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.json");
    export(&e, Q, ExportFormat::Json, &out).unwrap();
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 3);
    assert_eq!(v[0]["Region"], "EU");
}

#[test]
fn export_ndjson() {
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.ndjson");
    export(&e, Q, ExportFormat::Ndjson, &out).unwrap();
    let s = fs::read_to_string(&out).unwrap();
    let lines: Vec<_> = s.lines().collect();
    assert_eq!(lines.len(), 3);
    for l in lines {
        serde_json::from_str::<serde_json::Value>(l).unwrap();
    }
}

#[test]
fn export_creates_parent_dirs_and_trailing_semicolon() {
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("a/b/o.csv");
    export(&e, "SELECT 1 AS x;  ", ExportFormat::Csv, &out).unwrap();
    assert!(out.exists());
}

#[test]
fn export_bad_sql_errors_and_no_panic() {
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    assert!(export(
        &e,
        "SELECT nope",
        ExportFormat::Csv,
        &d.path().join("x.csv")
    )
    .is_err());
    assert!(export(
        &e,
        "SELECT nope",
        ExportFormat::Xlsx,
        &d.path().join("x.xlsx")
    )
    .is_err());
    assert!(export(
        &e,
        "SELECT nope",
        ExportFormat::Arrow,
        &d.path().join("x.arrow")
    )
    .is_err());
}

#[test]
fn export_format_from_extension() {
    assert_eq!(
        ExportFormat::from_extension("XLSX"),
        Some(ExportFormat::Xlsx)
    );
    assert_eq!(
        ExportFormat::from_extension("jsonl"),
        Some(ExportFormat::Ndjson)
    );
    assert_eq!(ExportFormat::from_extension("zip"), None);
}

fn read_xlsx(path: &Path) -> calamine::Range<calamine::Data> {
    use calamine::{open_workbook, Reader, Xlsx};
    let mut wb: Xlsx<_> = open_workbook(path).unwrap();
    wb.worksheet_range("Sheet1").unwrap()
}

#[test]
fn export_xlsx_typed_cells() {
    use calamine::Data;
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.xlsx");
    let sql = r#"SELECT "Region", "Amount", "Day", ("Amount" > 15) AS big, 7::INTEGER AS n FROM Orders ORDER BY "Region", "Amount""#;
    assert_eq!(export(&e, sql, ExportFormat::Xlsx, &out).unwrap(), 3);
    let r = read_xlsx(&out);
    assert_eq!(r.height(), 4);
    assert_eq!(r.get((0, 0)), Some(&Data::String("Region".into())));
    assert_eq!(r.get((1, 0)), Some(&Data::String("EU".into())));
    assert_eq!(r.get((1, 1)), Some(&Data::Float(10.5)));
    // NULL amount sorts last within EU -> empty cell
    assert!(matches!(r.get((2, 1)), None | Some(Data::Empty)));
    assert!(matches!(r.get((1, 2)), Some(Data::DateTime(_))));
    assert_eq!(r.get((1, 3)), Some(&Data::Bool(false)));
    assert!(matches!(
        r.get((1, 4)),
        Some(Data::Int(7)) | Some(Data::Float(_))
    ));
}

/// Every cell of the export of the three sample orders, with the expected values written out by
/// hand (they are what the earlier, lower-versioned libraries gave for the same query: the same
/// expectations as `export_xlsx_typed_cells`, now for every body cell). This checks this build
/// against those hand-written values. It does not read a file written by the older version; that
/// comparison is `export_xlsx_old_file_reads_like_new_file`.
#[test]
fn export_xlsx_every_cell_has_the_expected_value() {
    use calamine::Data;
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("g.xlsx");
    let sql = r#"SELECT "Region", "Amount", "Day", ("Amount" > 15) AS big, 7::INTEGER AS n FROM Orders ORDER BY "Region", "Amount""#;
    export(&e, sql, ExportFormat::Xlsx, &out).unwrap();
    let r = read_xlsx(&out);
    assert_eq!((r.height(), r.width()), (4, 5));
    let text = |row: usize, col: usize| match r.get((row, col)) {
        Some(Data::String(s)) => s.clone(),
        o => panic!("row {row} column {col}: expected text, got {o:?}"),
    };
    let number = |row: usize, col: usize| match r.get((row, col)) {
        Some(Data::Float(x)) => *x,
        Some(Data::Int(x)) => *x as f64,
        o => panic!("row {row} column {col}: expected a number, got {o:?}"),
    };
    let date = |row: usize, col: usize| match r.get((row, col)) {
        Some(Data::DateTime(x)) => x.as_f64(),
        o => panic!("row {row} column {col}: expected a date, got {o:?}"),
    };
    let empty = |row: usize, col: usize| {
        assert!(
            matches!(r.get((row, col)), None | Some(Data::Empty)),
            "row {row} column {col}: expected an empty cell, got {:?}",
            r.get((row, col))
        );
    };
    // Header row.
    for (c, h) in ["Region", "Amount", "Day", "big", "n"].iter().enumerate() {
        assert_eq!(text(0, c), *h);
    }
    // EU, 10.5, 2024-01-02, false, 7
    assert_eq!(text(1, 0), "EU");
    assert_eq!(number(1, 1), 10.5);
    assert_eq!(date(1, 2), 45293.0);
    assert_eq!(r.get((1, 3)), Some(&Data::Bool(false)));
    assert_eq!(number(1, 4), 7.0);
    // EU, no amount (sorts last), 2024-01-04, no comparison result, 7
    assert_eq!(text(2, 0), "EU");
    empty(2, 1);
    assert_eq!(date(2, 2), 45295.0);
    empty(2, 3);
    assert_eq!(number(2, 4), 7.0);
    // US, 20, 2024-01-03, true, 7
    assert_eq!(text(3, 0), "US");
    assert_eq!(number(3, 1), 20.0);
    assert_eq!(date(3, 2), 45294.0);
    assert_eq!(r.get((3, 3)), Some(&Data::Bool(true)));
    assert_eq!(number(3, 4), 7.0);
}

/// The invented table that the manual workflow `old-export` (kept outside this repository)
/// writes with the older version. Keep it identical to the file that workflow creates.
const OLD_EXPORT_CSV: &str = "\
Name,Day,Price,Note,Ok\n\
Zoë Müller,2024-01-31,12.50,short,true\n\
Åsa Öberg,2024-02-29,-0.05,,false\n\
long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text long text,2023-12-31,1234567.891,\"semi;colon, comma\",true\n\
Straße,2025-01-01,0,,false\n\
";

/// Compares a file written by the older version (rust_xlsxwriter 0.82: built from the older
/// commit by the manual workflow, which exports `OLD_EXPORT_CSV` with `kalq export Cases`) with
/// what this build writes for the same table. Ignored, so that it shows as ignored and not as
/// passed, until the file exists at `crates/io/tests/fixtures/export-old.xlsx`.
#[test]
#[ignore = "needs crates/io/tests/fixtures/export-old.xlsx, an Excel file written by the older version"]
fn export_xlsx_old_file_reads_like_new_file() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/export-old.xlsx");
    assert!(fixture.exists(), "{} is missing", fixture.display());
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("cases.csv"), OLD_EXPORT_CSV).unwrap();
    let mut p = Project::new("cases", d.path());
    p.tables = vec![td("Cases", "cases.csv", Format::Csv, None)];
    let e = Engine::open(&p).unwrap();
    let out = d.path().join("new.xlsx");
    export(&e, "SELECT * FROM Cases", ExportFormat::Xlsx, &out).unwrap();
    let (old, new) = (read_xlsx(&fixture), read_xlsx(&out));
    assert_eq!((old.height(), old.width()), (new.height(), new.width()));
    assert_eq!((old.height(), old.width()), (5, 5));
    for (r, (a, b)) in old.rows().zip(new.rows()).enumerate() {
        for (c, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            assert_eq!(x, y, "cell row {r} column {c}");
        }
    }
}

#[test]
fn export_xlsx_date_value_correct() {
    let d = tempfile::tempdir().unwrap();
    let e = Engine::open_memory().unwrap();
    let out = d.path().join("d.xlsx");
    export(
        &e,
        "SELECT DATE '2024-01-02' AS d, TIMESTAMP '2024-01-02 12:00:00' AS t",
        ExportFormat::Xlsx,
        &out,
    )
    .unwrap();
    let r = read_xlsx(&out);
    match (r.get((1, 0)), r.get((1, 1))) {
        (Some(calamine::Data::DateTime(a)), Some(calamine::Data::DateTime(b))) => {
            assert_eq!(a.as_f64(), 45293.0);
            assert!((b.as_f64() - 45293.5).abs() < 1e-9);
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn export_xlsx_strings_and_empty_result() {
    let d = tempfile::tempdir().unwrap();
    let e = Engine::open_memory().unwrap();
    let out = d.path().join("s.xlsx");
    export(&e, "SELECT 'a<b>&\"c\"' AS s", ExportFormat::Xlsx, &out).unwrap();
    assert_eq!(
        read_xlsx(&out).get((1, 0)),
        Some(&calamine::Data::String("a<b>&\"c\"".into()))
    );
    let out2 = d.path().join("empty.xlsx");
    assert_eq!(
        export(&e, "SELECT 1 AS a WHERE false", ExportFormat::Xlsx, &out2).unwrap(),
        0
    );
    assert_eq!(read_xlsx(&out2).height(), 1);
}

#[test]
fn export_xlsx_many_rows_streams() {
    let d = tempfile::tempdir().unwrap();
    let e = Engine::open_memory().unwrap();
    let out = d.path().join("m.xlsx");
    let n = export(
        &e,
        "SELECT i, i::VARCHAR s, i/3.0 f FROM range(50000) t(i)",
        ExportFormat::Xlsx,
        &out,
    )
    .unwrap();
    assert_eq!(n, 50000);
    assert_eq!(read_xlsx(&out).height(), 50001);
}

#[test]
fn export_arrow_ipc_roundtrip() {
    use arrow_ipc::reader::FileReader;
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.arrow");
    assert_eq!(export(&e, Q, ExportFormat::Arrow, &out).unwrap(), 3);
    let r = FileReader::try_new(fs::File::open(&out).unwrap(), None).unwrap();
    assert_eq!(r.schema().fields().len(), 3);
    let n: usize = r.map(|b| b.unwrap().num_rows()).sum();
    assert_eq!(n, 3);
}

#[test]
fn export_arrow_empty_has_schema() {
    use arrow_ipc::reader::FileReader;
    let d = tempfile::tempdir().unwrap();
    let e = Engine::open_memory().unwrap();
    let out = d.path().join("e.arrow");
    assert_eq!(
        export(&e, "SELECT 1 AS a WHERE false", ExportFormat::Arrow, &out).unwrap(),
        0
    );
    let r = FileReader::try_new(fs::File::open(&out).unwrap(), None).unwrap();
    assert_eq!(r.schema().field(0).name(), "a");
}

#[test]
fn export_arrow_then_engine_import() {
    // exported arrow file is readable by the engine's arrow importer
    let d = tempfile::tempdir().unwrap();
    let e = engine(d.path());
    let out = d.path().join("o.arrow");
    export(
        &e,
        r#"SELECT "Region", "Amount", "Day" FROM Orders"#,
        ExportFormat::Arrow,
        &out,
    )
    .unwrap();
    let mut p = Project::new("x", d.path());
    p.tables = vec![td("A", "o.arrow", Format::Arrow, None)];
    let e2 = Engine::open(&p).unwrap();
    assert_eq!(
        e2.query("SELECT COUNT(*) FROM A").unwrap().rows[0][0],
        serde_json::json!(3)
    );
}

// ------------------------------------------------------------------ sniff / import

fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn sniff_by_extension() {
    let d = tempfile::tempdir().unwrap();
    for (n, f) in [
        ("a.csv", Format::Csv),
        ("a.TSV", Format::Tsv),
        ("a.parquet", Format::Parquet),
        ("a.json", Format::Json),
        ("a.jsonl", Format::Ndjson),
        ("a.xlsx", Format::Xlsx),
        ("a.arrow", Format::Arrow),
        ("a.sqlite", Format::Sqlite),
    ] {
        let p = write(d.path(), n, b"x");
        assert_eq!(sniff_format(&p).unwrap(), f, "{n}");
    }
}

#[test]
fn sniff_by_content() {
    let d = tempfile::tempdir().unwrap();
    let cases: Vec<(&str, &[u8], Format)> = vec![
        ("p", b"PAR1\x00\x00", Format::Parquet),
        ("x", b"PK\x03\x04junk", Format::Xlsx),
        ("a", b"ARROW1\0\0", Format::Arrow),
        ("s", b"SQLite format 3\0rest", Format::Sqlite),
        ("j", b"  [{\"a\":1}]", Format::Json),
        ("o", b"{\"a\":1}", Format::Json),
        ("n", b"{\"a\":1}\n{\"a\":2}\n", Format::Ndjson),
        ("c", b"a,b,c\n1,2,3\n", Format::Csv),
        ("t", b"a\tb\tc\n1\t2\t3\n", Format::Tsv),
        ("bom", b"\xef\xbb\xbfa,b\n1,2\n", Format::Csv),
    ];
    for (n, b, f) in cases {
        let p = write(d.path(), n, b);
        assert_eq!(sniff_format(&p).unwrap(), f, "{n}");
    }
}

#[test]
fn sniff_txt_and_db_use_content() {
    let d = tempfile::tempdir().unwrap();
    let p = write(d.path(), "a.txt", b"a\tb\n1\t2\n");
    assert_eq!(sniff_format(&p).unwrap(), Format::Tsv);
    let p = write(d.path(), "b.db", b"SQLite format 3\0zz");
    assert_eq!(sniff_format(&p).unwrap(), Format::Sqlite);
}

#[test]
fn sniff_empty_unknown_errors() {
    let d = tempfile::tempdir().unwrap();
    let p = write(d.path(), "noext", b"");
    assert!(sniff_format(&p).is_err());
}

#[test]
fn import_copies_and_updates_project() {
    let d = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let f = write(src.path(), "sales.csv", b"a,b\n1,2\n");
    let mut p = Project::init(d.path().join("proj")).unwrap();
    let t = import_file(&mut p, &f, "Sales").unwrap();
    assert_eq!(t.format, Format::Csv);
    assert_eq!(t.source.path.as_deref(), Some("data/sales.csv"));
    assert!(d.path().join("proj/data/sales.csv").exists());
    let q = Project::load(d.path().join("proj")).unwrap();
    assert_eq!(q.tables.len(), 1);
    let e = Engine::open(&q).unwrap();
    assert_eq!(
        e.query("SELECT SUM(b) FROM Sales").unwrap().rows[0][0],
        serde_json::json!(2)
    );
}

#[test]
fn import_link_keeps_original() {
    let d = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let f = write(src.path(), "x.csv", b"a\n1\n");
    let mut p = Project::init(d.path()).unwrap();
    let t = import_file_with(&mut p, &f, "X", ImportMode::Link).unwrap();
    assert!(Path::new(t.source.path.as_ref().unwrap()).is_absolute());
    assert!(!d.path().join("data/x.csv").exists());
    let e = Engine::open(&p).unwrap();
    assert_eq!(
        e.query("SELECT COUNT(*) FROM X").unwrap().rows[0][0],
        serde_json::json!(1)
    );
}

#[test]
fn import_duplicate_name_rejected_without_copy() {
    let d = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let f1 = write(src.path(), "a.csv", b"a\n1\n");
    let f2 = write(src.path(), "b.csv", b"a\n2\n");
    let mut p = Project::init(d.path()).unwrap();
    import_file(&mut p, &f1, "T").unwrap();
    assert!(import_file(&mut p, &f2, "t").is_err());
    assert!(!d.path().join("data/b.csv").exists());
    assert_eq!(p.tables.len(), 1);
}

#[test]
fn import_same_filename_different_content_gets_suffix() {
    let d = tempfile::tempdir().unwrap();
    let s1 = tempfile::tempdir().unwrap();
    let s2 = tempfile::tempdir().unwrap();
    let f1 = write(s1.path(), "a.csv", b"a\n1\n");
    let f2 = write(s2.path(), "a.csv", b"a\n2\n");
    let mut p = Project::init(d.path()).unwrap();
    import_file(&mut p, &f1, "One").unwrap();
    let t = import_file(&mut p, &f2, "Two").unwrap();
    assert_eq!(t.source.path.as_deref(), Some("data/a-1.csv"));
    assert_eq!(fs::read(d.path().join("data/a.csv")).unwrap(), b"a\n1\n");
}

#[test]
fn import_missing_file_errors() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Project::init(d.path()).unwrap();
    assert!(matches!(
        import_file(&mut p, Path::new("/no/such.csv"), "x"),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn import_unknown_format_errors() {
    let d = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let f = write(src.path(), "noext", b"");
    let mut p = Project::init(d.path()).unwrap();
    assert!(import_file(&mut p, &f, "x").is_err());
    assert!(p.tables.is_empty());
}

// ------------------------------------------------------------------ bundle

fn bundle_project(dir: &Path) -> (Project, BundleExtras) {
    let mut p = sample_project(dir);
    fs::write(dir.join("b.csv"), "k\n1\n2\n").unwrap();
    p.tables
        .push(td("Extra", "b.csv", Format::Csv, Some("b.csv")));
    fs::create_dir_all(dir.join("charts")).unwrap();
    fs::write(dir.join("charts/c1.yaml"), "mark: bar\n").unwrap();
    p.charts.push(ChartDef {
        name: "c1".into(),
        spec_path: "charts/c1.yaml".into(),
    });
    p.formulas.push(FormulaDef {
        name: "total".into(),
        table: Some("Orders".into()),
        expr: "=SUM(Orders[Amount])".into(),
        syntax: Syntax::Excel,
    });
    p.save().unwrap();
    (
        p,
        BundleExtras {
            html_pages: vec![("Report 1".into(), "<html>hi</html>".into())],
        },
    )
}

fn names(zip_path: &Path) -> Vec<String> {
    let mut ar = zip::ZipArchive::new(fs::File::open(zip_path).unwrap()).unwrap();
    (0..ar.len())
        .map(|i| ar.by_index(i).unwrap().name().unwrap().to_string())
        .collect()
}

#[test]
fn bundle_contents_and_manifest() {
    let d = tempfile::tempdir().unwrap();
    let (p, x) = bundle_project(d.path());
    let out = d.path().join("out/b.zip");
    let m = export_bundle(&p, &out, &x).unwrap();
    let n = names(&out);
    for want in [
        "project.yaml",
        "manifest.json",
        "data/Orders.parquet",
        "data/b.csv/Extra.parquet",
        "charts/c1.yaml",
        "pages/Report_1.html",
    ] {
        assert!(n.contains(&want.to_string()), "missing {want}: {n:?}");
    }
    assert_eq!(m.tool, "kalq");
    assert!(m.created_at.ends_with('Z'));
    let orders = m
        .files
        .iter()
        .find(|f| f.path == "data/Orders.parquet")
        .unwrap();
    assert_eq!(orders.rows, Some(3));
    assert_eq!(orders.sha256.len(), 64);
    assert_eq!(
        m.run_order,
        [
            "table:Orders",
            "table:Extra",
            "formula:total",
            "chart:c1",
            "page:Report 1"
        ]
    );
}

#[test]
fn bundle_verify_ok_and_roundtrip() {
    let d = tempfile::tempdir().unwrap();
    let (p, x) = bundle_project(d.path());
    let out = d.path().join("b.zip");
    export_bundle(&p, &out, &x).unwrap();
    let rep = verify_bundle(&out).unwrap();
    assert!(rep.is_ok(), "{rep:?}");
    assert_eq!(rep.checked, 5);

    // extract and re-open the bundled project
    let ex = d.path().join("extracted");
    zip::ZipArchive::new(fs::File::open(&out).unwrap())
        .unwrap()
        .extract(&ex)
        .unwrap();
    let q = Project::load(&ex).unwrap();
    assert_eq!(q.tables.len(), 2);
    assert_eq!(q.formulas, p.formulas);
    assert!(q.tables.iter().all(|t| t.format == Format::Parquet));
    let e = Engine::open(&q).unwrap();
    assert_eq!(
        e.query(r#"SELECT SUM("Amount") FROM Orders"#).unwrap().rows[0][0],
        serde_json::json!(30.5)
    );
    assert_eq!(
        e.query(r#"SELECT COUNT(*) FROM "b.csv"."Extra""#)
            .unwrap()
            .rows[0][0],
        serde_json::json!(2)
    );
}

fn rewrite_zip(src: &Path, dst: &Path, f: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) {
    let mut ar = zip::ZipArchive::new(fs::File::open(src).unwrap()).unwrap();
    let mut w = zip::ZipWriter::new(fs::File::create(dst).unwrap());
    for i in 0..ar.len() {
        let mut e = ar.by_index(i).unwrap();
        let name = e.name().unwrap().to_string();
        let mut b = vec![];
        e.read_to_end(&mut b).unwrap();
        if let Some(b) = f(&name, b) {
            w.start_file(&name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(&b).unwrap();
        }
    }
    w.finish().unwrap();
}

#[test]
fn bundle_verify_detects_tampering() {
    let d = tempfile::tempdir().unwrap();
    let (p, x) = bundle_project(d.path());
    let out = d.path().join("b.zip");
    export_bundle(&p, &out, &x).unwrap();
    let bad = d.path().join("bad.zip");
    rewrite_zip(&out, &bad, |n, mut b| {
        if n == "pages/Report_1.html" {
            b.extend_from_slice(b"<script>evil()</script>");
        }
        Some(b)
    });
    let rep = verify_bundle(&bad).unwrap();
    assert!(!rep.is_ok());
    assert_eq!(rep.mismatched, ["pages/Report_1.html"]);
}

#[test]
fn bundle_verify_detects_missing_and_unlisted() {
    let d = tempfile::tempdir().unwrap();
    let (p, x) = bundle_project(d.path());
    let out = d.path().join("b.zip");
    export_bundle(&p, &out, &x).unwrap();
    let bad = d.path().join("bad.zip");
    rewrite_zip(&out, &bad, |n, b| (n != "charts/c1.yaml").then_some(b));
    let rep = verify_bundle(&bad).unwrap();
    assert_eq!(rep.missing, ["charts/c1.yaml"]);

    let extra = d.path().join("extra.zip");
    {
        let mut ar = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
        let mut w = zip::ZipWriter::new(fs::File::create(&extra).unwrap());
        for i in 0..ar.len() {
            let e = ar.by_index(i).unwrap();
            w.raw_copy_file(e).unwrap();
        }
        w.start_file("sneaky.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap();
    }
    let rep = verify_bundle(&extra).unwrap();
    assert_eq!(rep.unlisted, ["sneaky.txt"]);
}

#[test]
fn bundle_verify_without_manifest_errors() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("z.zip");
    let mut w = zip::ZipWriter::new(fs::File::create(&p).unwrap());
    w.start_file("a.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    w.write_all(b"x").unwrap();
    w.finish().unwrap();
    assert!(verify_bundle(&p).is_err());
}

#[test]
fn bundle_missing_chart_spec_errors() {
    let d = tempfile::tempdir().unwrap();
    let (mut p, x) = bundle_project(d.path());
    p.charts[0].spec_path = "charts/nope.yaml".into();
    assert!(matches!(
        export_bundle(&p, &d.path().join("b.zip"), &x),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn bundle_external_chart_spec_is_relocated() {
    let d = tempfile::tempdir().unwrap();
    let ext = tempfile::tempdir().unwrap();
    let (mut p, x) = bundle_project(d.path());
    let spec = write(ext.path(), "ext.yaml", b"mark: line\n");
    p.charts[0].spec_path = spec.to_string_lossy().into_owned();
    let out = d.path().join("b.zip");
    export_bundle(&p, &out, &x).unwrap();
    assert!(names(&out).contains(&"charts/ext.yaml".to_string()));
    assert!(verify_bundle(&out).unwrap().is_ok());
}

#[test]
fn bundle_empty_project() {
    let d = tempfile::tempdir().unwrap();
    let p = Project::init(d.path().join("e")).unwrap();
    let out = d.path().join("e.zip");
    let m = export_bundle(&p, &out, &BundleExtras::default()).unwrap();
    assert_eq!(m.files.len(), 1);
    assert!(verify_bundle(&out).unwrap().is_ok());
}

#[test]
fn bundle_leaves_no_scratch_dirs() {
    let d = tempfile::tempdir().unwrap();
    let (p, x) = bundle_project(d.path());
    let outdir = d.path().join("o");
    export_bundle(&p, &outdir.join("b.zip"), &x).unwrap();
    assert_eq!(fs::read_dir(&outdir).unwrap().count(), 1);
}

#[test]
fn bundle_hash_matches_independent_sha256() {
    use sha2::{Digest, Sha256};
    let d = tempfile::tempdir().unwrap();
    let (p, x) = bundle_project(d.path());
    let out = d.path().join("b.zip");
    let m = export_bundle(&p, &out, &x).unwrap();
    let mut ar = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
    let mut b = vec![];
    ar.by_name("pages/Report_1.html")
        .unwrap()
        .read_to_end(&mut b)
        .unwrap();
    let want = hex(&Sha256::digest(&b));
    assert_eq!(
        m.files
            .iter()
            .find(|f| f.path == "pages/Report_1.html")
            .unwrap()
            .sha256,
        want
    );
}

#[test]
fn bundle_name_collision_after_sanitising() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "x\n1\n").unwrap();
    let mut p = Project::new("c", d.path());
    p.tables = vec![
        td("a b", "a.csv", Format::Csv, None),
        td("a_b", "a.csv", Format::Csv, None),
    ];
    let out = d.path().join("b.zip");
    export_bundle(&p, &out, &BundleExtras::default()).unwrap();
    assert!(verify_bundle(&out).unwrap().is_ok());
    assert_eq!(
        names(&out)
            .iter()
            .filter(|n| n.starts_with("data/"))
            .count(),
        2
    );
}

#[test]
fn import_dedupes_identical_and_renames_different_large_files() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Project::new("dedupe", d.path());
    let src1 = d.path().join("big.csv");
    let src2 = d.path().join("other").join("big.csv");
    fs::create_dir_all(src2.parent().unwrap()).unwrap();
    // > 128 KiB so streaming chunk loop runs multiple iterations
    let body = "a,b\n".to_string() + &"1,2\n".repeat(40_000);
    fs::write(&src1, &body).unwrap();
    fs::write(&src2, &body).unwrap();
    let t1 = import_file(&mut p, &src1, "T1").unwrap();
    let t2 = import_file(&mut p, &src2, "T2").unwrap();
    assert_eq!(t1.source.path, t2.source.path);
    fs::write(&src2, format!("{body}9,9\n")).unwrap();
    let t3 = import_file(&mut p, &src2, "T3").unwrap();
    assert_ne!(t1.source.path, t3.source.path);
}

/// Type text from a remote source (struct field names, enum labels) is parsed and rebuilt before
/// it reaches `CREATE TABLE __kalq_bundle`; hostile text is refused, never executed.
#[test]
fn bundle_table_sql_refuses_hostile_remote_types() {
    use serde_json::json;
    for hostile in [
        "INTEGER); INSTALL httpfs; --",
        "INTEGER); CREATE TABLE pwned AS SELECT 1; --",
        "STRUCT(a INTEGER); INSTALL httpfs; --",
        "ENUM('x'); INSTALL httpfs; --",
        "STRUCT(\"a\" INTEGER), b VARCHAR); LOAD httpfs; --",
        "VARCHAR -- trailing",
    ] {
        let rows = vec![
            vec![json!("ok"), json!("INTEGER")],
            vec![json!("c"), json!(hostile)],
        ];
        let err = bundle::bundle_table_sql(&rows)
            .expect_err(hostile)
            .to_string();
        assert!(err.contains("unsupported column type"), "{hostile}: {err}");
    }
    // A hostile column name stays one quoted identifier.
    let rows = vec![vec![
        json!("a\" INT); INSTALL httpfs; --"),
        json!("INTEGER"),
    ]];
    let sql = bundle::bundle_table_sql(&rows).unwrap();
    assert_eq!(
        sql,
        "CREATE TABLE __kalq_bundle (\"a\"\" INT); INSTALL httpfs; --\" INTEGER)"
    );
}

/// What DuckDB itself prints for hostile struct field names and enum labels round-trips: the
/// rebuilt `CREATE TABLE` makes a table of the same types, and nothing else is created.
#[test]
fn bundle_table_sql_round_trips_duckdb_types_with_hostile_names() {
    let src = Engine::open_memory().unwrap();
    src.exec("CREATE TYPE e AS ENUM ('it''s', 'x''); INSTALL httpfs; --')")
        .unwrap();
    src.exec(
        "CREATE TABLE t AS SELECT \
         {'a\"); INSTALL httpfs; --': 1, 'b c': [1,2]} AS s, \
         'it''s'::e AS en, MAP {'k': 1} AS m, [1,2]::INTEGER[] AS l, 1.5::DECIMAL(18,3) AS d, \
         now()::TIMESTAMPTZ AS tz",
    )
    .unwrap();
    let described = src.query("DESCRIBE SELECT * FROM t").unwrap();
    let sql = bundle::bundle_table_sql(&described.rows).unwrap();
    let dst = Engine::open_memory().unwrap();
    // The enum type must exist for DuckDB to accept ENUM(...) inline; ENUM(...) is inline-valid.
    dst.exec(&sql).unwrap();
    let again = dst.query("DESCRIBE SELECT * FROM __kalq_bundle").unwrap();
    let pair = |r: &Vec<serde_json::Value>| (r[0].clone(), r[1].clone());
    assert_eq!(
        described.rows.iter().map(pair).collect::<Vec<_>>(),
        again.rows.iter().map(pair).collect::<Vec<_>>()
    );
    let created = dst
        .query("SELECT count(*) FROM duckdb_tables() WHERE table_name <> '__kalq_bundle'")
        .unwrap();
    assert_eq!(created.rows[0][0], serde_json::json!(0));
}

/// a hostile `project.yaml` table with `url:` set to a local path used to take
/// the network branch of the bundle, where no containment applies, and Arrow IPC (and the XLSX
/// fallback) opened that path with Kalq's own file opener. Each of these tables is refused by the
/// network policy, and nothing outside the project reaches the bundle.
#[test]
fn bundle_refuses_a_local_path_posing_as_a_url() {
    use kalq_core::Source;
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("private.arrow");
    fs::write(
        &secret,
        b"ARROW1 not really, but a file outside the project",
    )
    .unwrap();
    let xlsx = outside.path().join("private.xlsx");
    fs::write(&xlsx, b"PK not really").unwrap();
    for (format, url) in [
        (Format::Arrow, secret.to_str().unwrap().to_string()),
        (Format::Xlsx, xlsx.to_str().unwrap().to_string()),
        (Format::Csv, secret.to_str().unwrap().to_string()),
        (Format::Csv, format!("file://{}", secret.display())),
        (Format::Arrow, "https://example.com/a.arrow".to_string()),
        (Format::Csv, String::new()),
        (Format::Sqlite, "https://example.com/a.sqlite".to_string()),
    ] {
        let d = tempfile::tempdir().unwrap();
        let (mut p, x) = bundle_project(d.path());
        p.tables.push(TableDef {
            name: "leak".into(),
            source: Source {
                url: Some(url.clone()),
                ..Default::default()
            },
            format,
            options: Default::default(),
            schema: None,
        });
        let out = d.path().join("b.zip");
        let err = export_bundle(&p, &out, &x)
            .expect_err(&format!("{format:?} {url}"))
            .to_string();
        if !cfg!(feature = "db-connect")
            && matches!(format, Format::Sqlite | Format::Postgres | Format::Mysql)
        {
            assert_eq!(err, kalq_core::DATABASE_UNAVAILABLE);
        } else {
            assert!(
                err.contains("network access is refused") || err.contains("cannot be bundled"),
                "{format:?} {url}: {err}"
            );
        }
        assert!(
            !out.exists() || !names(&out).iter().any(|n| n.contains("leak")),
            "a leaked table reached the bundle"
        );
    }
}

/// An upper-case scheme is a URL (the network branch decides, not a local read), and a database
/// table needs a real connection string.
#[test]
fn bundle_treats_scheme_case_insensitively_and_checks_database_strings() {
    use kalq_core::Source;
    assert!(kalq_engine::is_url("HTTPS://example.com/a.csv"));
    assert!(kalq_engine::remote::is_remote(&TableDef {
        name: "t".into(),
        source: Source {
            url: Some("HTTPS://example.com/a.csv".into()),
            ..Default::default()
        },
        format: Format::Csv,
        options: Default::default(),
        schema: None,
    }));
    let d = tempfile::tempdir().unwrap();
    let (mut p, x) = bundle_project(d.path());
    p.tables.push(TableDef {
        name: "pg".into(),
        source: Source {
            db: Some("/etc/passwd".into()),
            ..Default::default()
        },
        format: Format::Postgres,
        options: Default::default(),
        schema: None,
    });
    let err = export_bundle(&p, &d.path().join("b.zip"), &x)
        .unwrap_err()
        .to_string();
    if !cfg!(feature = "db-connect") {
        assert_eq!(err, kalq_core::DATABASE_UNAVAILABLE);
    } else {
        assert!(err.contains("network access is refused"), "{err}");
    }
}

#[test]
fn bundle_table_sql_refuses_a_table_without_columns() {
    assert!(bundle::bundle_table_sql(&[]).is_err());
}

/// Windows: a table linked (import with Link) to an absolute path outside the project is saved
/// in `project.yaml` with the ordinary path of the file, never the `\\?\` form (DuckDB reads the
/// `?` as a pattern, so the project could not be opened again). The text of the saved file is
/// read back and the reloaded project must hold the same path. Before the fix the saved text
/// held `\\?\C:\...`.
#[cfg(windows)]
#[test]
fn linked_import_saves_an_ordinary_windows_path() {
    let d = tempfile::tempdir().unwrap();
    let outside = d.path().join("Kalq k\u{fc}che").join("peer.csv");
    fs::create_dir_all(outside.parent().unwrap()).unwrap();
    fs::write(&outside, "x\n1\n").unwrap();
    let mut project = Project::init(d.path().join("proj")).unwrap();
    let t = import_file_with(&mut project, &outside, "Peer", ImportMode::Link).unwrap();
    let saved_path = t.source.path.clone().unwrap();
    assert!(!saved_path.contains('?'), "{saved_path}");
    assert!(Path::new(&saved_path).is_absolute(), "{saved_path}");
    project.save().unwrap();
    let text = fs::read_to_string(project.dir.join("project.yaml")).unwrap();
    assert!(!text.contains("\\?\\") && !text.contains('?'), "{text}");
    assert!(text.contains("peer.csv"), "{text}");
    // The saved project loads again with the same path.
    let again = Project::load(&project.dir).unwrap();
    assert_eq!(
        again.tables[0].source.path.as_deref(),
        Some(saved_path.as_str())
    );
}

/// Excel rounds whole numbers beyond 2^53: they are written as text, all others as numbers.
#[test]
fn export_xlsx_long_numbers_keep_every_digit() {
    let e = Engine::open_memory().unwrap();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("long.xlsx");
    export(
        &e,
        "SELECT 9007199254740993::BIGINT AS a, 12::BIGINT AS b, 10000000000000000001::HUGEINT AS c, 1.5::DECIMAL(9,2) AS d",
        ExportFormat::Xlsx,
        &p,
    )
    .unwrap();
    let r = read_xlsx(&p);
    assert_eq!(
        r.get((1, 0)),
        Some(&calamine::Data::String("9007199254740993".into()))
    );
    assert_eq!(r.get((1, 1)), Some(&calamine::Data::Float(12.0)));
    assert_eq!(
        r.get((1, 2)),
        Some(&calamine::Data::String("10000000000000000001".into()))
    );
    assert_eq!(r.get((1, 3)), Some(&calamine::Data::Float(1.5)));
}

#[test]
fn export_parquet_long_numbers_keep_every_digit() {
    let e = Engine::open_memory().unwrap();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("long.parquet");
    export(
        &e,
        "SELECT 10000000000000000000::HUGEINT + i AS a FROM range(2) t(i)",
        ExportFormat::Parquet,
        &p,
    )
    .unwrap();
    let r = e
        .query(&format!(
            "SELECT COUNT(DISTINCT a) FROM read_parquet('{}')",
            p.display()
        ))
        .unwrap();
    assert_eq!(r.rows[0][0], serde_json::json!(2));
}

/// Two equal headings: only the long column is touched.
#[test]
fn export_parquet_with_two_equal_headings_keeps_both() {
    let e = Engine::open_memory().unwrap();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("two.parquet");
    export(
        &e,
        "SELECT 0.5 AS v, 9223372036854775809::HUGEINT AS v",
        ExportFormat::Parquet,
        &p,
    )
    .unwrap();
    let r = e
        .query(&format!("SELECT * FROM read_parquet('{}')", p.display()))
        .unwrap();
    assert_eq!(
        r.rows[0],
        vec![
            serde_json::json!(0.5),
            serde_json::json!(9223372036854775809_u64)
        ]
    );
}
