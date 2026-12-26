#![cfg(test)]
use super::*;
use kalq_core::Format;
use kalq_core::{Source, TableDef};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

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

fn proj(dir: &Path, tables: Vec<TableDef>) -> Project {
    let mut p = Project::new("t", dir);
    p.tables = tables;
    p
}

const ORDERS: &str =
    "Region,Amount,Qty,Active\nEU,10.5,1,true\nUS,20,2,false\nEU,30,3,true\nAPAC,,4,true\n";

fn csv_engine() -> (tempfile::TempDir, Engine) {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("orders.csv"), ORDERS).unwrap();
    let p = proj(
        d.path(),
        vec![td("Orders", "orders.csv", Format::Csv, None)],
    );
    let e = Engine::open(&p).unwrap();
    (d, e)
}

fn scalar(e: &Engine, sql: &str) -> Value {
    e.query(sql).unwrap().rows[0][0].clone()
}

#[test]
fn csv_registers_as_view() {
    let (_d, e) = csv_engine();
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM Orders"), json!(4));
    let r = e
        .query("SELECT table_type FROM information_schema.tables WHERE table_name='Orders'")
        .unwrap();
    assert_eq!(r.rows[0][0], json!("VIEW"));
}

#[test]
fn csv_types_inferred() {
    let (_d, e) = csv_engine();
    let cols = e.table_columns(None, "Orders").unwrap();
    assert_eq!(cols[0], ("Region".into(), "VARCHAR".into()));
    assert_eq!(cols[1].0, "Amount");
    assert_eq!(cols[2], ("Qty".into(), "BIGINT".into()));
    assert_eq!(cols[3], ("Active".into(), "BOOLEAN".into()));
}

#[test]
fn csv_null_and_sum() {
    let (_d, e) = csv_engine();
    assert_eq!(
        scalar(&e, r#"SELECT SUM("Amount") FROM Orders"#),
        json!(60.5)
    );
    let r = e
        .query(r#"SELECT "Amount" FROM Orders ORDER BY "Qty" DESC"#)
        .unwrap();
    assert_eq!(r.rows[0][0], Value::Null);
}

#[test]
fn tsv_default_delimiter() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.tsv"), "a\tb\n1\tx\n2\ty\n").unwrap();
    let p = proj(d.path(), vec![td("A", "a.tsv", Format::Tsv, None)]);
    let e = Engine::open(&p).unwrap();
    let r = e.query("SELECT a, b FROM A ORDER BY a").unwrap();
    assert_eq!(
        r.rows,
        vec![vec![json!(1), json!("x")], vec![json!(2), json!("y")]]
    );
}

#[test]
fn csv_options_forwarded() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "1;x\n2;y\n").unwrap();
    let mut t = td("A", "a.csv", Format::Csv, None);
    t.options.insert("delim".into(), json!(";"));
    t.options.insert("header".into(), json!(false));
    t.options.insert("names".into(), json!(["id", "label"]));
    let e = Engine::open(&proj(d.path(), vec![t])).unwrap();
    assert_eq!(scalar(&e, "SELECT SUM(id) FROM A"), json!(3));
    assert_eq!(scalar(&e, "SELECT COUNT(label) FROM A"), json!(2));
}

#[test]
fn bad_option_name_rejected() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "a\n1\n").unwrap();
    let mut t = td("A", "a.csv", Format::Csv, None);
    t.options.insert("x); DROP".into(), json!(1));
    assert!(Engine::open(&proj(d.path(), vec![t])).is_err());
}

fn write_parquet(e: &Engine, sql: &str, path: &Path) {
    e.exec(&format!(
        "COPY ({sql}) TO {} (FORMAT parquet)",
        quote_lit(&path.to_string_lossy())
    ))
    .unwrap();
}

#[test]
fn parquet_register() {
    let d = tempfile::tempdir().unwrap();
    let m = Engine::open_memory().unwrap();
    write_parquet(
        &m,
        "SELECT i AS id, i*2 AS v FROM range(100) t(i)",
        &d.path().join("p.parquet"),
    );
    let e = Engine::open(&proj(
        d.path(),
        vec![td("P", "p.parquet", Format::Parquet, None)],
    ))
    .unwrap();
    assert_eq!(scalar(&e, "SELECT SUM(v) FROM P"), json!(9900));
}

#[test]
fn parquet_glob() {
    let d = tempfile::tempdir().unwrap();
    let m = Engine::open_memory().unwrap();
    for i in 0..3 {
        write_parquet(
            &m,
            &format!("SELECT {i} AS part, 1 AS one"),
            &d.path().join(format!("part{i}.parquet")),
        );
    }
    let e = Engine::open(&proj(
        d.path(),
        vec![td("P", "part*.parquet", Format::Parquet, None)],
    ))
    .unwrap();
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM P"), json!(3));
}

#[test]
fn json_array_register() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("a.json"),
        r#"[{"a":1,"b":"x"},{"a":2,"b":"y"}]"#,
    )
    .unwrap();
    let e = Engine::open(&proj(d.path(), vec![td("J", "a.json", Format::Json, None)])).unwrap();
    assert_eq!(scalar(&e, "SELECT SUM(a) FROM J"), json!(3));
}

#[test]
fn ndjson_register() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("a.ndjson"),
        "{\"a\":1}\n{\"a\":5}\n{\"a\":7}\n",
    )
    .unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("N", "a.ndjson", Format::Ndjson, None)],
    ))
    .unwrap();
    assert_eq!(scalar(&e, "SELECT SUM(a) FROM N"), json!(13));
}

fn make_xlsx(path: &Path) {
    use rust_xlsxwriter::Workbook;
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.write_string(0, 0, "Name").unwrap();
    ws.write_string(0, 1, "Score").unwrap();
    ws.write_string(0, 2, "Pass").unwrap();
    for (i, (n, s, p)) in [("a", 1.5, true), ("b", 2.5, false), ("c", 3.0, true)]
        .iter()
        .enumerate()
    {
        ws.write_string(i as u32 + 1, 0, *n).unwrap();
        ws.write_number(i as u32 + 1, 1, *s).unwrap();
        ws.write_boolean(i as u32 + 1, 2, *p).unwrap();
    }
    wb.save(path).unwrap();
}

#[test]
fn xlsx_register_either_path() {
    let d = tempfile::tempdir().unwrap();
    make_xlsx(&d.path().join("a.xlsx"));
    let e = Engine::open(&proj(d.path(), vec![td("X", "a.xlsx", Format::Xlsx, None)])).unwrap();
    assert_eq!(scalar(&e, r#"SELECT SUM("Score") FROM X"#), json!(7.0));
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM X"), json!(3));
}

#[test]
fn xlsx_calamine_fallback() {
    let d = tempfile::tempdir().unwrap();
    make_xlsx(&d.path().join("a.xlsx"));
    let e = Engine::open_memory().unwrap();
    let t = td("X", "a.xlsx", Format::Xlsx, None);
    register::load_xlsx_cells(
        &e,
        "\"main\".\"X\"",
        &d.path().join("a.xlsx").to_string_lossy(),
        &t,
    )
    .unwrap();
    assert_eq!(scalar(&e, r#"SELECT SUM("Score") FROM X"#), json!(7.0));
    let cols = e.table_columns(None, "X").unwrap();
    assert_eq!(cols[1].1, "DOUBLE");
    assert_eq!(cols[2].1, "BOOLEAN");
    assert_eq!(
        scalar(&e, r#"SELECT "Name" FROM X ORDER BY "Name" DESC LIMIT 1"#),
        json!("c")
    );
}

/// Empty rows, text below numbers and the unknown option: the same with and without internet.
#[test]
fn xlsx_keeps_rows_after_an_empty_row() {
    use rust_xlsxwriter::Workbook;
    let d = tempfile::tempdir().unwrap();
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.write_string(0, 0, "n").unwrap();
    ws.write_string(0, 1, "v").unwrap();
    ws.write_string(0, 2, "day").unwrap();
    for (row, n) in [(1, 1.0), (2, 2.0), (4, 3.0), (7, 4.0)] {
        ws.write_number(row, 0, n).unwrap();
        ws.write_number(row, 1, n).unwrap();
        ws.write_string(row, 2, "03/04/2026").unwrap();
    }
    ws.write_string(8, 1, "PASS").unwrap();
    wb.save(d.path().join("gap.xlsx")).unwrap();
    let mut t = td("X", "gap.xlsx", Format::Xlsx, None);
    let e = Engine::open(&proj(d.path(), vec![t.clone()])).unwrap();
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM X"), json!(8));
    assert_eq!(scalar(&e, "SELECT SUM(n) FROM X"), json!(10.0));
    assert_eq!(col_type(&e, "X", "day"), "DATE");
    assert_eq!(scalar(&e, "SELECT COUNT(day) FROM X"), json!(4));
    assert_eq!(scalar(&e, "SELECT COUNT(v) FROM X"), json!(5));
    assert_eq!(col_type(&e, "X", "v"), "VARCHAR");
    assert!(std::fs::read_dir(e.ext_guard.path())
        .unwrap()
        .next()
        .is_none());
    t.options.insert("range".into(), json!("A1:B2"));
    let err = Engine::open(&proj(d.path(), vec![t])).err().unwrap();
    assert!(err.to_string().contains("no option 'range'"), "{err}");
}

/// Dates, times and repeated or missing headings, read by Kalq's own reader.
#[test]
fn xlsx_fallback_reads_dates_and_messy_headings() {
    use rust_xlsxwriter::{ExcelDateTime, Format as Style, Workbook};
    let d = tempfile::tempdir().unwrap();
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    for (i, h) in [
        "day", "Amount", "Amount", "", "at", "mixed", "code", "maybe",
    ]
    .iter()
    .enumerate()
    {
        ws.write_string(0, i as u16, *h).unwrap();
    }
    let day = Style::new().set_num_format("dd/mm/yyyy");
    let at = Style::new().set_num_format("dd/mm/yyyy hh:mm");
    for (r, date, amount) in [(1, "2026-07-01", 10.0), (2, "2026-12-25", 20.0)] {
        let t = ExcelDateTime::parse_from_str(date).unwrap();
        ws.write_with_format(r, 0, &t, &day).unwrap();
        ws.write_number(r, 1, amount).unwrap();
        ws.write_number(r, 2, amount / 10.0).unwrap();
        ws.write_string(r, 3, "note").unwrap();
        let t = ExcelDateTime::parse_from_str(&format!("{date} 08:30")).unwrap();
        ws.write_with_format(r, 4, &t, &at).unwrap();
    }
    let t = ExcelDateTime::parse_from_str("2026-07-01").unwrap();
    ws.write_with_format(1, 5, &t, &day).unwrap();
    ws.write_string(2, 5, "later").unwrap();
    ws.write_number(1, 6, 100.0).unwrap();
    ws.write_string(2, 6, "A12").unwrap();
    // `=IF(…,"",…)` leaves empty text beside a number.
    ws.set_formula_result_default(""); // the library's own default is "0"
    let f = |r: &str| rust_xlsxwriter::Formula::new("=IF(A2>0,\"\",5)").set_result(r);
    ws.write_formula(1, 7, f("")).unwrap();
    ws.write_formula(2, 7, f("5")).unwrap();
    wb.add_worksheet().set_name("More").unwrap();
    let path = d.path().join("m.xlsx");
    wb.save(&path).unwrap();

    let e = Engine::open_memory().unwrap();
    let t = td("X", "m.xlsx", Format::Xlsx, None);
    register::load_xlsx_cells(&e, "\"main\".\"X\"", &path.to_string_lossy(), &t).unwrap();
    let cols: Vec<(String, String)> = e
        .table_columns(None, "X")
        .unwrap()
        .into_iter()
        .map(|c| (c.0, c.1))
        .collect();
    let want = [
        ("day", "DATE"),
        ("Amount", "DOUBLE"),
        ("Amount_1", "DOUBLE"),
        ("column3", "VARCHAR"),
        ("at", "TIMESTAMP"),
        ("mixed", "VARCHAR"),
        ("code", "VARCHAR"),
        ("maybe", "DOUBLE"),
    ];
    assert_eq!(cols, want.map(|(n, t)| (n.to_string(), t.to_string())));
    assert_eq!(
        scalar(&e, "SELECT COUNT(*) FROM X WHERE day > '2026-08-01'"),
        json!(1)
    );
    assert_eq!(
        text(
            &e,
            "SELECT concat_ws('|', CAST(max(day) AS VARCHAR), CAST(min(\"at\") AS VARCHAR), min(mixed), min(code)) FROM X"
        ),
        "2026-12-25|2026-07-01 08:30:00|2026-07-01|100"
    );
    assert_eq!(
        scalar(&e, "SELECT COUNT(*) FROM X WHERE maybe IS NULL"),
        json!(1)
    );
    let notes = e.take_warnings().join("\n");
    for part in [
        "has 2 sheets",
        "1 of its 8 cells are empty",
        "'Amount' appears more than once",
        "'mixed' mixes dates",
        "column 'maybe' has empty texts",
    ] {
        assert!(notes.contains(part), "{part}: {notes}");
    }
}

/// What reading a file through Kalq's own reader came to.
#[derive(Debug, PartialEq)]
enum Outcome {
    Rows(i64),
    Refused(String),
}

const CHILD_FILE_VAR: &str = "KALQ_TEST_READ_FILE";

/// Runs inside the child process that `read_damaged` starts (this test binary again, with this one
/// test selected by name). It reads the file named in the environment variable and prints one
/// line: `RESULT ROWS n` or `RESULT REFUSED message`. Without the variable it does nothing, so in
/// a normal test run it passes at once and checks nothing.
#[test]
fn damaged_file_child() {
    let Some(path) = std::env::var_os(CHILD_FILE_VAR) else {
        return;
    };
    let path = PathBuf::from(path);
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    let e = Engine::open_memory().unwrap();
    let t = td("X", &name, Format::Xlsx, None);
    match register::load_xlsx_cells(&e, "\"main\".\"X\"", &path.to_string_lossy(), &t) {
        Ok(()) => println!(
            "RESULT ROWS {}",
            scalar(&e, "SELECT COUNT(*) FROM X").as_i64().unwrap_or(-1)
        ),
        Err(er) => println!("RESULT REFUSED {}", er.to_string().replace('\n', " ")),
    }
}

/// Reads `bytes` as a file called `name` through Kalq's own reader, in a child process.
/// A hang (no answer in 120 s: the child is killed) and a crash (the child ends without an
/// answer: a panic, an abort, a failed allocation) are different panics of this function.
/// On Linux the child may use at most 8 GiB of address space (`ulimit -v`), so a file that makes
/// the reader ask for far more memory fails as a crash instead of taking the runner down; on
/// other systems there is no memory limit.
fn read_damaged(name: &str, bytes: &[u8]) -> Outcome {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join(name);
    fs::write(&path, bytes).unwrap();
    let exe = std::env::current_exe().unwrap();
    let test_name = format!(
        "{}::damaged_file_child",
        module_path!().split_once("::").unwrap().1
    );
    let args = [
        "--exact",
        test_name.as_str(),
        "--nocapture",
        "--test-threads=1",
    ];
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", "ulimit -v 8388608 && exec \"$0\" \"$@\""])
            .arg(&exe)
            .args(args);
        c
    };
    #[cfg(not(target_os = "linux"))]
    let mut cmd = {
        let mut c = Command::new(&exe);
        c.args(args);
        c
    };
    let mut child = cmd
        .env(CHILD_FILE_VAR, &path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{name}: HANG: no answer in 120 s, the child was killed");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (mut out, mut err) = (String::new(), String::new());
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    // The test harness prints `test NAME ... ` first and without a line end, so the answer is not
    // at the start of its line.
    let answer = out
        .lines()
        .find_map(|l| l.split_once("RESULT ").map(|(_, answer)| answer));
    match (status.success(), answer) {
        (true, Some(a)) => {
            if let Some(n) = a.strip_prefix("ROWS ") {
                Outcome::Rows(n.trim().parse().unwrap())
            } else if let Some(m) = a.strip_prefix("REFUSED ") {
                Outcome::Refused(m.to_string())
            } else {
                panic!("{name}: unreadable answer {a:?}")
            }
        }
        _ => panic!(
            "{name}: CRASH: the reader ended with {status} and no answer; stdout: {out:?}; last of stderr: {}",
            err.lines().rev().take(5).collect::<Vec<_>>().join(" | ")
        ),
    }
}

/// The file must be refused, with a short message that is not empty.
fn assert_refused(name: &str, bytes: &[u8]) {
    match read_damaged(name, bytes) {
        Outcome::Rows(rows) => panic!("{name}: a damaged file was read as {rows} rows"),
        Outcome::Refused(msg) => {
            assert!(!msg.trim().is_empty(), "{name}: empty message");
            assert!(msg.len() < 2000, "{name}: message is not plain: {msg}");
            eprintln!("{name}: refused with: {msg}");
        }
    }
}

/// Weaker than `assert_refused`: refused with a message, or read as the rows that are really
/// there. What it proves is only that the reader ends in time (no hang) and does not crash, and
/// on Linux that it stays inside 8 GiB of address space. It cannot fail on the answer itself.
fn assert_no_crash_no_hang(name: &str, bytes: &[u8]) {
    match read_damaged(name, bytes) {
        Outcome::Rows(rows) => eprintln!("{name}: read {rows} rows"),
        Outcome::Refused(msg) => {
            assert!(!msg.trim().is_empty(), "{name}: empty message");
            eprintln!("{name}: refused with: {msg}");
        }
    }
}

/// Files cut off after a quarter, half and all but the last byte.
fn assert_cuts_are_safe(name: &str, bytes: &[u8]) {
    for cut in [bytes.len() / 4, bytes.len() / 2, bytes.len() - 1] {
        assert_no_crash_no_hang(&format!("cut{cut}-{name}"), &bytes[..cut]);
    }
}

/// `zip` with the compressed and uncompressed size of the entry `entry` set to `claimed`, in the
/// central directory (what readers use) and in the entry's own header.
fn zip_with_sizes(zip: &[u8], entry: &str, claimed: u32) -> Vec<u8> {
    let mut b = zip.to_vec();
    let (mut central, mut local) = (0, 0);
    for i in 0..b.len().saturating_sub(46) {
        let (sig, name_len_at, name_at, sizes_at) = match b[i..i + 4] {
            [0x50, 0x4B, 0x01, 0x02] => ("central", 28, 46, 20),
            [0x50, 0x4B, 0x03, 0x04] => ("local", 26, 30, 18),
            _ => continue,
        };
        let n = u16::from_le_bytes([b[i + name_len_at], b[i + name_len_at + 1]]) as usize;
        if b.get(i + name_at..i + name_at + n) == Some(entry.as_bytes()) {
            b[i + sizes_at..i + sizes_at + 4].copy_from_slice(&claimed.to_le_bytes());
            b[i + sizes_at + 4..i + sizes_at + 8].copy_from_slice(&claimed.to_le_bytes());
            if sig == "central" {
                central += 1;
            } else {
                local += 1;
            }
        }
    }
    assert_eq!(
        (central, local),
        (1, 1),
        "entry {entry} not found once in each place"
    );
    b
}

const SMALL_XLS: &[u8] = include_bytes!("../tests/fixtures/small.xls");
const SMALL_ODS: &[u8] = include_bytes!("../tests/fixtures/small.ods");

#[test]
fn undamaged_xls_and_ods_still_read() {
    // The same three rows in both: guards that the damaged-file tests start from good files.
    assert_eq!(read_damaged("small.xls", SMALL_XLS), Outcome::Rows(3));
    assert_eq!(read_damaged("small.ods", SMALL_ODS), Outcome::Rows(3));
}

#[test]
fn damaged_xls_is_a_plain_message() {
    assert_refused("empty.xls", b"");
    assert_refused("text.xls", b"this is not a spreadsheet at all");
    // Only the 8-byte signature of a compound file, then only its 512-byte header.
    assert_refused("signature.xls", &SMALL_XLS[..8]);
    assert_refused("header.xls", &SMALL_XLS[..512]);
    assert_cuts_are_safe("small.xls", SMALL_XLS);
    // Oversized fields of the compound file header (offsets from the file format): number of FAT
    // sectors 0x2C, first directory sector 0x30, number of mini-FAT sectors 0x40, number of DIFAT
    // sectors 0x48. Each is set to 0x7FFFFFF0.
    for (offset, what) in [
        (0x2C, "fat-sector-count"),
        (0x30, "first-directory-sector"),
        (0x40, "minifat-sector-count"),
        (0x48, "difat-sector-count"),
    ] {
        let mut b = SMALL_XLS.to_vec();
        b[offset..offset + 4].copy_from_slice(&0x7FFF_FFF0u32.to_le_bytes());
        assert_no_crash_no_hang(&format!("{what}.xls"), &b);
    }
    // The length of the first record in the workbook stream (BOF) set to 65535.
    let mut b = SMALL_XLS.to_vec();
    let bof = b
        .windows(4)
        .position(|w| w == [0x09, 0x08, 0x10, 0x00])
        .expect("BOF record in the invented xls");
    b[bof + 2..bof + 4].copy_from_slice(&0xFFFFu16.to_le_bytes());
    assert_no_crash_no_hang("record-length.xls", &b);
}

#[test]
fn damaged_xlsb_is_a_plain_message() {
    // There is no undamaged small.xlsb as a control: LibreOffice cannot write the format, and a
    // hand-made one could not be checked here. If the fallback refused every .xlsb, these tests
    // would still pass; the xlsb checks show only that damaged input ends in a message.
    assert_refused("empty.xlsb", b"");
    assert_refused("text.xlsb", b"this is not a spreadsheet at all");
    // An .xlsx saved under the name .xlsb has no workbook.bin part.
    let d = tempfile::tempdir().unwrap();
    make_xlsx(&d.path().join("a.xlsx"));
    let xlsx = fs::read(d.path().join("a.xlsx")).unwrap();
    assert_refused("renamed.xlsb", &xlsx);
    assert_cuts_are_safe("renamed.xlsb", &xlsx);
    // A zip with the parts of an xlsb whose record stream is invented bytes. The refusal may
    // come from the zip layer or from the record reader; the test does not tell which.
    assert_refused(
        "damaged.xlsb",
        include_bytes!("../tests/fixtures/damaged.xlsb"),
    );
    // The same parts, with a record that claims about 268 million bytes and has three.
    assert_refused(
        "oversized-record.xlsb",
        include_bytes!("../tests/fixtures/oversized-record.xlsb"),
    );
}

#[test]
fn damaged_ods_is_a_plain_message() {
    assert_refused("empty.ods", b"");
    assert_refused("text.ods", b"this is not a spreadsheet at all");
    assert_cuts_are_safe("small.ods", SMALL_ODS);
    // A text cell with a space count of four billion, and a cell repeated four billion times.
    assert_no_crash_no_hang(
        "space-count.ods",
        include_bytes!("../tests/fixtures/oversized-space-count.ods"),
    );
    assert_no_crash_no_hang(
        "repeat.ods",
        include_bytes!("../tests/fixtures/oversized-repeat.ods"),
    );
    // content.xml, the part the reader opens, claims 0x7FFFFFF0 bytes in the zip headers.
    assert_no_crash_no_hang(
        "zip-sizes.ods",
        &zip_with_sizes(SMALL_ODS, "content.xml", 0x7FFF_FFF0),
    );
}

#[test]
fn arrow_ipc_register() {
    use crate::arrow::array::{Int64Array, StringArray};
    use crate::arrow::datatypes::{DataType, Field, Schema};
    use std::sync::Arc;
    let d = tempfile::tempdir().unwrap();
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("s", DataType::Utf8, true),
    ]));
    let b = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int64Array::from(vec![1, 2, 3])),
            Arc::new(StringArray::from(vec![Some("a"), None, Some("c")])),
        ],
    )
    .unwrap();
    let f = fs::File::create(d.path().join("a.arrow")).unwrap();
    let mut w = arrow_ipc::writer::FileWriter::try_new(f, &schema).unwrap();
    w.write(&b).unwrap();
    w.finish().unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("A", "a.arrow", Format::Arrow, None)],
    ))
    .unwrap();
    assert_eq!(scalar(&e, "SELECT SUM(id) FROM A"), json!(6));
    assert_eq!(scalar(&e, "SELECT COUNT(s) FROM A"), json!(2));
}

#[test]
fn namespace_cross_schema_query() {
    let d = tempfile::tempdir().unwrap();
    let m = Engine::open_memory().unwrap();
    write_parquet(
        &m,
        "SELECT 10 AS \"Amount\" UNION ALL SELECT 32",
        &d.path().join("sales.parquet"),
    );
    let p = proj(
        d.path(),
        vec![td(
            "Orders",
            "sales.parquet",
            Format::Parquet,
            Some("sales.parquet"),
        )],
    );
    let e = Engine::open(&p).unwrap();
    assert_eq!(
        scalar(&e, r#"SELECT SUM("Amount") FROM "sales.parquet"."Orders""#),
        json!(42)
    );
}

#[test]
fn same_table_name_in_two_schemas() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "x\n1\n").unwrap();
    fs::write(d.path().join("b.csv"), "x\n1\n2\n").unwrap();
    let p = proj(
        d.path(),
        vec![
            td("T", "a.csv", Format::Csv, Some("a")),
            td("T", "b.csv", Format::Csv, Some("b")),
            td("T", "a.csv", Format::Csv, None),
        ],
    );
    let e = Engine::open(&p).unwrap();
    assert_eq!(scalar(&e, r#"SELECT COUNT(*) FROM "a"."T""#), json!(1));
    assert_eq!(scalar(&e, r#"SELECT COUNT(*) FROM "b"."T""#), json!(2));
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM T"), json!(1));
    assert_eq!(e.tables().len(), 3);
}

#[test]
fn unqualified_tables_live_in_main() {
    let (_d, e) = csv_engine();
    assert!(e.table_columns(Some("main"), "Orders").is_some());
}

#[test]
fn query_columns_and_types() {
    let e = Engine::open_memory().unwrap();
    let r = e
        .query(
            "SELECT 1::INTEGER a, 2::BIGINT b, 1.5::DOUBLE c, 'x' d, true e, DATE '2024-01-02' f",
        )
        .unwrap();
    let tys: Vec<_> = r.columns.iter().map(|c| c.ty.as_str()).collect();
    assert_eq!(
        tys,
        ["INTEGER", "BIGINT", "DOUBLE", "VARCHAR", "BOOLEAN", "DATE"]
    );
    assert_eq!(r.columns[0].name, "a");
}

#[test]
fn query_json_values() {
    let e = Engine::open_memory().unwrap();
    let r = e
        .query("SELECT 1::INTEGER, 2.5::DOUBLE, 'x', false, NULL::INTEGER, DATE '2024-01-02', TIMESTAMP '2024-01-02 03:04:05'")
        .unwrap();
    assert_eq!(
        r.rows[0],
        vec![
            json!(1),
            json!(2.5),
            json!("x"),
            json!(false),
            Value::Null,
            json!("2024-01-02"),
            json!("2024-01-02T03:04:05")
        ]
    );
}

#[test]
fn nan_becomes_null() {
    let e = Engine::open_memory().unwrap();
    assert_eq!(scalar(&e, "SELECT 'NaN'::DOUBLE"), Value::Null);
}

#[test]
fn decimal_and_hugeint_are_numbers() {
    let e = Engine::open_memory().unwrap();
    assert_eq!(scalar(&e, "SELECT SUM(i) FROM range(10) t(i)"), json!(45));
    assert_eq!(scalar(&e, "SELECT 1.25::DECIMAL(10,2)"), json!(1.25));
}

#[test]
fn to_arrow_roundtrip() {
    let e = Engine::open_memory().unwrap();
    let r = e.query("SELECT i FROM range(5000) t(i)").unwrap();
    let n: usize = r.to_arrow().iter().map(|b| b.num_rows()).sum();
    assert_eq!(n, 5000);
    assert_eq!(r.row_count(), 5000);
    assert_eq!(r.arrow_schema().fields().len(), 1);
}

#[test]
fn empty_result_keeps_schema() {
    let (_d, e) = csv_engine();
    let r = e.query("SELECT * FROM Orders WHERE 1=0").unwrap();
    assert_eq!(r.rows.len(), 0);
    assert_eq!(r.columns.len(), 4);
}

#[test]
fn query_limit_works() {
    let e = Engine::open_memory().unwrap();
    assert_eq!(
        e.query_limit("SELECT * FROM range(100)", 7)
            .unwrap()
            .rows
            .len(),
        7
    );
    assert_eq!(
        e.query_limit("SELECT * FROM range(100);  ", 3)
            .unwrap()
            .rows
            .len(),
        3
    );
    assert_eq!(
        e.query_limit("SELECT * FROM range(2)", 10)
            .unwrap()
            .rows
            .len(),
        2
    );
}

#[test]
fn ddl_via_query() {
    let e = Engine::open_memory().unwrap();
    e.query("CREATE TABLE z AS SELECT 1 AS a").unwrap();
    assert_eq!(scalar(&e, "SELECT a FROM z"), json!(1));
}

#[test]
fn describe_table() {
    let (_d, e) = csv_engine();
    let info = e.describe("orders").unwrap();
    assert_eq!(info.row_count, 4);
    assert_eq!(info.columns.len(), 4);
    assert_eq!(info.columns[0].name, "Region");
    assert_eq!(info.schema, None);
}

#[test]
fn describe_namespaced_table() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "x\n1\n2\n").unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("T", "a.csv", Format::Csv, Some("ns"))],
    ))
    .unwrap();
    let info = e.describe("T").unwrap();
    assert_eq!(info.row_count, 2);
    assert_eq!(info.schema.as_deref(), Some("ns"));
}

#[test]
fn describe_unknown_not_found() {
    let (_d, e) = csv_engine();
    assert!(matches!(e.describe("nope"), Err(Error::NotFound(_))));
}

#[test]
fn explain_returns_plan() {
    let (_d, e) = csv_engine();
    let s = e.explain("SELECT COUNT(*) FROM Orders;").unwrap();
    assert!(!s.is_empty());
    assert!(s.to_uppercase().contains("AGGREGATE") || s.to_uppercase().contains("SCAN"));
}

#[test]
fn table_columns_case_insensitive() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "x\n1\n").unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("Orders", "a.csv", Format::Csv, Some("Sales.CSV"))],
    ))
    .unwrap();
    assert!(e.table_columns(Some("sales.csv"), "ORDERS").is_some());
    assert!(e.table_columns(Some("SALES.CSV"), "orders").is_some());
    assert!(e.table_columns(None, "orders").is_none());
}

#[test]
fn table_columns_missing_is_none() {
    let (_d, e) = csv_engine();
    assert!(e.table_columns(None, "Nope").is_none());
    assert!(e.table_columns(Some("zz"), "Orders").is_none());
}

#[test]
fn sql_error_carries_duckdb_message() {
    let (_d, e) = csv_engine();
    match e.query("SELECT nope FROM Orders") {
        Err(Error::Engine(m)) => assert!(m.contains("nope"), "{m}"),
        o => panic!("{o:?}"),
    }
    match e.query("SELEC 1") {
        Err(Error::Engine(m)) => assert!(m.to_lowercase().contains("syntax"), "{m}"),
        o => panic!("{o:?}"),
    }
}

#[test]
fn missing_file_strict_vs_lenient() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("ok.csv"), "a\n1\n").unwrap();
    let p = proj(
        d.path(),
        vec![
            td("Ok", "ok.csv", Format::Csv, None),
            td("Bad", "missing.csv", Format::Csv, None),
        ],
    );
    assert!(Engine::open(&p).is_err());
    let (e, errs) = Engine::open_lenient(&p, &EngineConfig::default()).unwrap();
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].name, "Bad");
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM Ok"), json!(1));
    assert_eq!(e.tables().len(), 1);
}

#[test]
fn config_threads_memory_temp() {
    let d = tempfile::tempdir().unwrap();
    let p = proj(d.path(), vec![]);
    let cfg = EngineConfig {
        threads: Some(2),
        memory_limit: Some("512MB".into()),
        temp_directory: Some(d.path().join("spill")),
        persist: false,
        preserve_insertion_order: Some(false),
        ..Default::default()
    };
    let e = Engine::open_with(&p, &cfg).unwrap();
    assert_eq!(scalar(&e, "SELECT current_setting('threads')"), json!(2));
    let m = scalar(&e, "SELECT current_setting('memory_limit')");
    assert!(
        m.as_str().unwrap().contains("MiB") || m.as_str().unwrap().contains("MB"),
        "{m}"
    );
    let t = scalar(&e, "SELECT current_setting('temp_directory')");
    assert!(t.as_str().unwrap().ends_with("spill"));
    assert!(d.path().join("spill").is_dir());
}

#[test]
fn default_temp_dir_under_cache() {
    let d = tempfile::tempdir().unwrap();
    let e = Engine::open(&proj(d.path(), vec![])).unwrap();
    let t = scalar(&e, "SELECT current_setting('temp_directory')");
    assert!(t.as_str().unwrap().contains(".cache"), "{t}");
}

#[test]
fn out_of_core_spill_with_tiny_memory() {
    let d = tempfile::tempdir().unwrap();
    let cfg = EngineConfig {
        threads: Some(2),
        memory_limit: Some("100MB".into()),
        ..Default::default()
    };
    let e = Engine::open_with(&proj(d.path(), vec![]), &cfg).unwrap();
    let r = scalar(
        &e,
        "SELECT COUNT(*) FROM (SELECT i, row_number() OVER (ORDER BY hash(i)) rn FROM range(3000000) t(i))",
    );
    assert_eq!(r, json!(3_000_000));
}

#[test]
fn persist_creates_cache_file() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "x\n1\n").unwrap();
    let p = proj(d.path(), vec![td("A", "a.csv", Format::Csv, None)]);
    let cfg = EngineConfig {
        persist: true,
        ..Default::default()
    };
    {
        let e = Engine::open_with(&p, &cfg).unwrap();
        assert_eq!(scalar(&e, "SELECT COUNT(*) FROM A"), json!(1));
    }
    assert!(d.path().join(".cache/engine.duckdb").exists());
    // reopening replaces views cleanly
    let e = Engine::open_with(&p, &cfg).unwrap();
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM A"), json!(1));
}

#[test]
fn interrupt_cancels_long_query() {
    let e = std::sync::Arc::new(Engine::open_memory().unwrap());
    let e2 = e.clone();
    let h = std::thread::spawn(move || {
        e2.query("SELECT COUNT(*) FROM range(1000000000) a, range(1000000000) b WHERE (a.range + b.range) % 7 = 3")
    });
    std::thread::sleep(std::time::Duration::from_millis(500));
    e.interrupt();
    let r = h.join().unwrap();
    assert!(r.is_err(), "query should have been interrupted");
    // engine remains usable
    assert_eq!(scalar(&e, "SELECT 1"), json!(1));
}

#[test]
fn reregister_replaces_view() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "x\n1\n").unwrap();
    fs::write(d.path().join("b.csv"), "x\n1\n2\n").unwrap();
    let p = proj(d.path(), vec![td("T", "a.csv", Format::Csv, None)]);
    let e = Engine::open(&p).unwrap();
    e.register_table(&p, &td("T", "b.csv", Format::Csv, None))
        .unwrap();
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM T"), json!(2));
    assert_eq!(e.tables().len(), 1);
}

#[test]
fn path_with_apostrophe_and_space() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("o'brien data.csv"), "x\n1\n").unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("T", "o'brien data.csv", Format::Csv, None)],
    ))
    .unwrap();
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM T"), json!(1));
}

#[test]
fn table_name_with_quote() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.csv"), "x\n1\n").unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("we\"ird", "a.csv", Format::Csv, None)],
    ))
    .unwrap();
    assert_eq!(scalar(&e, r#"SELECT COUNT(*) FROM "we""ird""#), json!(1));
}

#[test]
fn quoting_helpers() {
    assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
    assert_eq!(quote_lit("it's"), "'it''s'");
}

#[test]
fn stream_arrow_batches() {
    let e = Engine::open_memory().unwrap();
    let mut n = 0;
    e.stream_arrow("SELECT i FROM range(10000) t(i)", |_, b| {
        n += b.num_rows();
        Ok(())
    })
    .unwrap();
    assert_eq!(n, 10000);
}

#[test]
fn stream_arrow_callback_error_propagates() {
    let e = Engine::open_memory().unwrap();
    let r = e.stream_arrow("SELECT 1", |_, _| Err(Error::Cancelled));
    assert!(matches!(r, Err(Error::Cancelled)));
}

#[test]
#[cfg(feature = "db-connect")]
fn sqlite_attach_if_available() {
    let d = tempfile::tempdir().unwrap();
    let m = Engine::open_memory().unwrap();
    if m.ensure_ext("sqlite").is_err() {
        eprintln!("skipped: sqlite extension unavailable (offline?)");
        return;
    }
    let db = d.path().join("a.db");
    m.exec(&format!(
        "ATTACH {} AS s (TYPE sqlite); CREATE TABLE s.items AS SELECT * FROM range(10) t(i); DETACH s;",
        quote_lit(&db.to_string_lossy())
    ))
    .unwrap();
    let mut t = td("items", "a.db", Format::Sqlite, None);
    t.source = Source {
        db: Some("a.db".into()),
        ..Default::default()
    };
    let e = Engine::open(&proj(d.path(), vec![t])).unwrap();
    assert_eq!(scalar(&e, "SELECT SUM(i) FROM items"), json!(45));
}

#[test]
#[ignore = "perf smoke: 5M-row parquet group-by"]
fn perf_5m_row_groupby() {
    let d = tempfile::tempdir().unwrap();
    let m = Engine::open_memory().unwrap();
    let f = d.path().join("big.parquet");
    let t0 = std::time::Instant::now();
    write_parquet(
        &m,
        "SELECT i AS id, i % 1000 AS k, random() AS v FROM range(5000000) t(i)",
        &f,
    );
    println!("generate: {:?}", t0.elapsed());
    let e = Engine::open(&proj(
        d.path(),
        vec![td("Big", "big.parquet", Format::Parquet, None)],
    ))
    .unwrap();
    let t1 = std::time::Instant::now();
    let r = e
        .query("SELECT k, COUNT(*) c, AVG(v) a FROM Big GROUP BY k ORDER BY k")
        .unwrap();
    println!(
        "group-by 5M rows -> {} groups: {:?}",
        r.rows.len(),
        t1.elapsed()
    );
    assert_eq!(r.rows.len(), 1000);
}

#[test]
fn default_memory_limit_is_30pct_of_ram() {
    let m = Engine::open_memory().unwrap();
    let lim = parse_size(
        scalar(&m, "SELECT current_setting('memory_limit')")
            .as_str()
            .unwrap(),
    )
    .unwrap();
    // reference: a raw DuckDB connection reports the 80% default
    let raw = duckdb::Connection::open_in_memory().unwrap();
    let def: String = raw
        .query_row("SELECT current_setting('memory_limit')", [], |r| r.get(0))
        .unwrap();
    let ratio = lim / parse_size(&def).unwrap();
    assert!((ratio - 0.375).abs() < 0.03, "ratio {ratio}");
}

#[test]
fn preserve_insertion_order_option() {
    let d = tempfile::tempdir().unwrap();
    let cfg = EngineConfig {
        preserve_insertion_order: Some(false),
        ..Default::default()
    };
    let e = Engine::open_with(&proj(d.path(), vec![]), &cfg).unwrap();
    assert_eq!(
        scalar(&e, "SELECT current_setting('preserve_insertion_order')"),
        json!(false)
    );
}

#[test]
fn review_quoted_schema_arrow() {
    use crate::arrow::array::{Int64Array, StringArray};
    use crate::arrow::datatypes::{DataType, Field, Schema};
    use std::sync::Arc;
    let d = tempfile::tempdir().unwrap();
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("s", DataType::Utf8, true),
    ]));
    let b = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int64Array::from(vec![1, 2, 3])),
            Arc::new(StringArray::from(vec![Some("a"), None, Some("c")])),
        ],
    )
    .unwrap();
    let f = fs::File::create(d.path().join("a.arrow")).unwrap();
    let mut w = arrow_ipc::writer::FileWriter::try_new(f, &schema).unwrap();
    w.write(&b).unwrap();
    w.finish().unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("A", "a.arrow", Format::Arrow, Some("a\".\"b"))],
    ))
    .unwrap();
    assert_eq!(
        scalar(&e, "SELECT SUM(id) FROM \"a\"\".\"\"b\".A"),
        json!(6)
    );
    assert_eq!(
        scalar(&e, "SELECT COUNT(s) FROM \"a\"\".\"\"b\".A"),
        json!(2)
    );
}

fn tz_of(e: &Engine) -> String {
    e.query("SELECT current_setting('TimeZone')").unwrap().rows[0][0]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn timezone_defaults_to_utc_and_config_overrides() {
    let d = tempfile::tempdir().unwrap();
    let p = proj(d.path(), vec![]);
    let e = Engine::open(&p).unwrap();
    assert_eq!(tz_of(&e), "UTC");
    let y = e
        .query("SELECT year(TIMESTAMPTZ '2025-12-31 12:00:00+00')")
        .unwrap();
    assert_eq!(y.rows[0][0], json!(2025));

    let mut p2 = proj(d.path(), vec![]);
    p2.timezone = Some("Pacific/Kiritimati".into());
    assert_eq!(tz_of(&Engine::open(&p2).unwrap()), "Pacific/Kiritimati");

    let cfg = EngineConfig {
        timezone: Some("Asia/Tokyo".into()),
        ..Default::default()
    };
    assert_eq!(tz_of(&Engine::open_with(&p2, &cfg).unwrap()), "Asia/Tokyo");
    assert_eq!(tz_of(&Engine::open_memory().unwrap()), "UTC");
}

#[test]
fn bad_timezone_is_an_error() {
    let d = tempfile::tempdir().unwrap();
    let mut p = proj(d.path(), vec![]);
    p.timezone = Some("Mars/Olympus".into());
    assert!(Engine::open(&p).is_err());
}

#[test]
#[cfg(feature = "db-connect")]
fn discover_database_tables() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shop.duckdb");
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE Orders(Amount DOUBLE); INSERT INTO Orders VALUES (100); CREATE TABLE Customers(id INTEGER);").unwrap();
    }
    let engine = Engine::open_memory().unwrap();
    let tables = engine.database_tables(&path, false).unwrap();
    assert_eq!(
        tables,
        vec![
            ("main".into(), "Customers".into()),
            ("main".into(), "Orders".into())
        ]
    );
}

#[test]
#[cfg(feature = "db-connect")]
fn discover_sqlite_tables_if_available() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::open_memory().unwrap();
    if engine.ensure_ext("sqlite").is_err() {
        eprintln!("skipped: sqlite extension unavailable (offline?)");
        return;
    }
    let path = dir.path().join("shop.sqlite");
    engine.exec(&format!(
        "ATTACH {} AS shop (TYPE sqlite); CREATE TABLE shop.Orders AS SELECT 100 AS Amount; CREATE TABLE shop.Customers AS SELECT 1 AS id; DETACH shop",
        quote_lit(&path.to_string_lossy())
    )).unwrap();
    assert_eq!(
        engine.database_tables(&path, true).unwrap(),
        vec![
            ("main".into(), "Customers".into()),
            ("main".into(), "Orders".into())
        ]
    );
}

#[test]
fn round_b_server_equivalent_timestamp_json() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("quakes.csv"),
        "time,mag\n2000-01-01 01:19:26.990000Z,4.5\n2000-01-04 16:32:47.280000Z,4.6\n",
    )
    .unwrap();
    let mut def = td("quakes", "quakes.csv", Format::Csv, None);
    def.options.insert(
        "auto_type_candidates".into(),
        json!([
            "BIGINT",
            "DOUBLE",
            "TIME",
            "DATE",
            "TIMESTAMP",
            "TIMESTAMPTZ",
            "VARCHAR"
        ]),
    );
    let p = proj(d.path(), vec![def]);
    let e = Engine::open(&p).unwrap();
    let r = e
        .query("SELECT time FROM quakes ORDER BY time LIMIT 1")
        .unwrap();
    assert_eq!(r.columns[0].ty, "TIMESTAMPTZ");
    assert!(r.rows[0][0].is_string(), "{:?}", r.rows);
}

#[test]
fn round_b_auto_typing_falls_back_on_one_bad_value() {
    let d = tempfile::tempdir().unwrap();
    let mut csv = String::from("amount,id\n");
    for i in 0..3000 {
        csv.push_str(&format!("42,{i}\n"));
    }
    csv.push_str("not-a-number,3000\n");
    fs::write(d.path().join("mixed.csv"), csv).unwrap();
    let mut def = td("mixed", "mixed.csv", Format::Csv, None);
    def.options.insert("sample_size".into(), json!(2048));
    let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
    let r = e.query("SELECT amount FROM mixed WHERE id=3000").unwrap();
    assert_eq!(r.rows[0][0], "not-a-number");
    assert_eq!(r.columns[0].ty, "VARCHAR");
    let warnings = e.take_warnings();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("amount") && w.contains("1 non-empty") && w.contains("VARCHAR")),
        "{warnings:?}"
    );
}

#[test]
fn round_b_timestamptz_formats_project_timezone() {
    let d = tempfile::tempdir().unwrap();
    let p = proj(d.path(), vec![]);
    let e = Engine::open_with(
        &p,
        &EngineConfig {
            timezone: Some("Asia/Tokyo".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let r = e
        .query("SELECT TIMESTAMPTZ '2000-01-01 01:19:26.990000Z'")
        .unwrap();
    let s = r.rows[0][0]
        .as_str()
        .expect("timestamp must not silently become null");
    assert!(s.contains("10:19:26.990"), "{s}");
    assert!(s.contains("+09:00"), "{s}");
}

#[test]
fn round_c_boolean_text() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("flags.csv"),
        "yesno,yn,literal\nYES,Y,true\nNO,N,false\n",
    )
    .unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("flags", "flags.csv", Format::Csv, None)],
    ))
    .unwrap();
    let r = e.query("SELECT * FROM flags").unwrap();
    assert_eq!(r.columns[0].ty, "VARCHAR");
    assert_eq!(r.columns[1].ty, "VARCHAR");
    assert_eq!(r.columns[2].ty, "BOOLEAN");
    assert_eq!(r.rows[0][0], "YES");
}

// ---------------------------------------------------------------- columnar snapshots

fn snapshot_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir.join(".cache/snapshots"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn builds(e: &Engine) -> usize {
    e.state.lock().unwrap().snapshot_builds
}

/// The actuarial-mortality failure: > 10 MB, `sex` sniffed BOOLEAN from 'F', 'M' much later.
#[test]
fn snapshot_whole_file_typing_beyond_sniffer_sample() {
    let d = tempfile::tempdir().unwrap();
    let n = 400_000;
    let mut csv = String::with_capacity(n * 40);
    csv.push_str("id,sex,code,val,note\n");
    for i in 0..n {
        let sex = if i < 250_000 { "F" } else { "M" };
        let code = if i == 300_000 || i == 350_000 {
            "X1".to_string()
        } else {
            (i % 97).to_string()
        };
        csv.push_str(&format!("{i},{sex},{code},{}.5,padding-text\n", i % 13));
    }
    fs::write(d.path().join("big.csv"), &csv).unwrap();
    assert!(csv.len() as u64 > 10 * 1024 * 1024, "{}", csv.len());
    let p = proj(d.path(), vec![td("big", "big.csv", Format::Csv, None)]);
    let e = Engine::open(&p).unwrap();
    let cols = e.table_columns(None, "big").unwrap();
    assert_eq!(cols[0], ("id".into(), "BIGINT".into()));
    assert_eq!(cols[1], ("sex".into(), "VARCHAR".into()));
    assert_eq!(cols[2], ("code".into(), "VARCHAR".into()));
    assert_eq!(cols[3], ("val".into(), "DOUBLE".into()));
    assert_eq!(
        scalar(&e, "SELECT COUNT(*) FROM big WHERE sex = 'M'"),
        json!(150_000)
    );
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM big"), json!(n));
    let w = e.take_warnings();
    assert!(
        w.iter()
            .any(|w| w.contains("'code'") && w.contains("BIGINT") && w.contains("2 non-empty")),
        "{w:?}"
    );
    assert!(!w.iter().any(|w| w.contains("'sex'")), "{w:?}");
    // Warnings persist with the snapshot: a cached open reports them again.
    let e2 = Engine::open(&p).unwrap();
    assert_eq!(builds(&e2), 0);
    assert!(e2.take_warnings().iter().any(|w| w.contains("'code'")));
}

#[test]
fn snapshot_reused_then_rebuilt_on_change() {
    let (d, e) = csv_engine();
    assert_eq!(builds(&e), 1);
    let r = e
        .query("SELECT sql FROM duckdb_views() WHERE view_name='Orders'")
        .unwrap();
    assert!(
        r.rows[0][0].as_str().unwrap().contains("read_parquet"),
        "{r:?}"
    );
    let files = snapshot_files(d.path());
    assert_eq!(files.len(), 2, "{files:?}"); // parquet + typing sidecar
    let pq = d
        .path()
        .join(".cache/snapshots")
        .join(files.iter().find(|f| f.ends_with(".parquet")).unwrap());
    let mtime = fs::metadata(&pq).unwrap().modified().unwrap();

    let p = proj(
        d.path(),
        vec![td("Orders", "orders.csv", Format::Csv, None)],
    );
    let e2 = Engine::open(&p).unwrap();
    assert_eq!(builds(&e2), 0, "fresh snapshot must be reused");
    assert_eq!(fs::metadata(&pq).unwrap().modified().unwrap(), mtime);
    assert_eq!(scalar(&e2, "SELECT COUNT(*) FROM Orders"), json!(4));

    fs::write(
        d.path().join("orders.csv"),
        format!("{ORDERS}NA,5,5,false\n"),
    )
    .unwrap();
    let e3 = Engine::open(&p).unwrap();
    assert_eq!(builds(&e3), 1);
    assert_eq!(scalar(&e3, "SELECT COUNT(*) FROM Orders"), json!(5));
    let current = |files: &[String]| files.iter().filter(|f| !f.ends_with(".superseded")).count();
    let after = snapshot_files(d.path());
    // The replaced snapshot is retired, not deleted: e2 still has a view over it.
    assert!(
        pq.exists(),
        "superseded snapshot deleted while possibly in use"
    );
    assert!(
        after.iter().any(|f| f.ends_with(".parquet.superseded")),
        "{after:?}"
    );
    assert_eq!(scalar(&e2, "SELECT COUNT(*) FROM Orders"), json!(4));
    // Once the grace period has passed, the next collection deletes it.
    for f in after.iter().filter(|f| f.ends_with(".superseded")) {
        fs::File::options()
            .write(true)
            .open(d.path().join(".cache/snapshots").join(f))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 3600))
            .unwrap();
    }
    fs::write(
        d.path().join("orders.csv"),
        format!("{ORDERS}NA,5,5,false\nNA,6,6,true\n"),
    )
    .unwrap();
    let e3b = Engine::open(&p).unwrap();
    assert_eq!(builds(&e3b), 1);
    assert!(!pq.exists(), "expired superseded snapshot not collected");
    let after = snapshot_files(d.path());
    assert_eq!(current(&after), 4, "{after:?}"); // previous (now superseded) + current, parquet + json
                                                 // Option changes are part of the key too.
    let mut def = td("Orders", "orders.csv", Format::Csv, None);
    def.options.insert("all_varchar".into(), json!(true));
    let e4 = Engine::open(&proj(d.path(), vec![def])).unwrap();
    assert_eq!(builds(&e4), 1);
    assert_eq!(e4.table_columns(None, "Orders").unwrap()[1].1, "VARCHAR");
}

#[test]
fn snapshot_opt_out_reads_text_directly_and_still_checks_types() {
    let d = tempfile::tempdir().unwrap();
    let mut csv = String::from("amount,id\n");
    for i in 0..3000 {
        csv.push_str(&format!("42,{i}\n"));
    }
    csv.push_str("oops,3000\n");
    fs::write(d.path().join("m.csv"), csv).unwrap();
    let mut def = td("m", "m.csv", Format::Csv, None);
    def.options.insert("snapshot".into(), json!(false));
    def.options.insert("sample_size".into(), json!(1024));
    let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
    assert_eq!(builds(&e), 0);
    assert!(snapshot_files(d.path()).is_empty());
    let r = e
        .query("SELECT sql FROM duckdb_views() WHERE view_name='m'")
        .unwrap();
    assert!(r.rows[0][0].as_str().unwrap().contains("read_csv_auto"));
    assert_eq!(e.table_columns(None, "m").unwrap()[0].1, "VARCHAR");
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM m"), json!(3001));
}

#[test]
fn snapshot_honours_explicit_types_and_columns() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("o.csv"), ORDERS).unwrap();
    let mut a = td("a", "o.csv", Format::Csv, None);
    a.options.insert(
        "types".into(),
        json!({"Qty": "DOUBLE", "Active": "VARCHAR"}),
    );
    let mut b = td("b", "o.csv", Format::Csv, None);
    b.options.insert(
        "columns".into(),
        json!({"a_r": "VARCHAR", "b_amt": "DOUBLE", "c_q": "INTEGER", "d_act": "BOOLEAN"}),
    );
    b.options.insert("header".into(), json!(true));
    let e = Engine::open(&proj(d.path(), vec![a, b])).unwrap();
    assert_eq!(builds(&e), 2);
    let ca = e.table_columns(None, "a").unwrap();
    assert_eq!(ca[2], ("Qty".into(), "DOUBLE".into()));
    assert_eq!(ca[3], ("Active".into(), "VARCHAR".into()));
    let cb = e.table_columns(None, "b").unwrap();
    assert_eq!(cb[0].0, "a_r");
    assert_eq!(cb[2], ("c_q".into(), "INTEGER".into()));
    assert_eq!(cb[3], ("d_act".into(), "BOOLEAN".into()));
    assert_eq!(scalar(&e, "SELECT SUM(c_q) FROM b"), json!(10));
}

#[test]
fn snapshot_validate_then_register_parses_once() {
    let d = tempfile::tempdir().unwrap();
    let mut csv = String::from("n,flag\n");
    for i in 0..3000 {
        csv.push_str(&format!("{i},t\n"));
    }
    csv.push_str("x,maybe\n");
    fs::write(d.path().join("v.csv"), csv).unwrap();
    let mut def = td("v", "v.csv", Format::Csv, None);
    def.options.insert("sample_size".into(), json!(1024));
    let p = proj(d.path(), vec![]);
    let e = Engine::open(&p).unwrap();
    let (overrides, warns) = e.validate_csv_types(&p, &def).unwrap();
    assert_eq!(overrides.len(), 2, "{overrides:?}");
    assert!(
        warns
            .iter()
            .any(|w| w.contains("'n'") && w.contains("1 non-empty")),
        "{warns:?}"
    );
    assert_eq!(builds(&e), 1);
    // What ops::import persists: the overrides as `types` plus `types_checked`.
    def.options.insert("types".into(), json!(overrides));
    def.options.insert("types_checked".into(), json!(true));
    e.register_table(&p, &def).unwrap();
    assert_eq!(builds(&e), 1, "import must not parse the text twice");
    assert!(e.take_warnings().is_empty());
    assert_eq!(
        scalar(&e, "SELECT n FROM v WHERE flag = 'maybe'"),
        json!("x")
    );
    let live: Vec<String> = snapshot_files(d.path())
        .into_iter()
        .filter(|f| !f.ends_with(".superseded"))
        .collect();
    // Current snapshot (parquet + json) plus the retired alias pair awaiting its grace period.
    assert_eq!(live.len(), 4, "{live:?}");
}

#[test]
fn snapshot_csv_glob_with_hive_partitioning() {
    let d = tempfile::tempdir().unwrap();
    for (year, rows) in [("2023", "a,1\nb,2\n"), ("2024", "c,3\n")] {
        let dir = d.path().join(format!("data/events/year={year}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("part.csv"), format!("k,v\n{rows}")).unwrap();
    }
    let mut def = td("events", "data/events/**/*.csv", Format::Csv, None);
    def.options.insert("hive_partitioning".into(), json!(true));
    let p = proj(d.path(), vec![def]);
    let e = Engine::open(&p).unwrap();
    assert_eq!(builds(&e), 1);
    let r = e
        .query("SELECT year, SUM(v) FROM events GROUP BY year ORDER BY year")
        .unwrap();
    assert_eq!(r.rows.len(), 2, "{r:?}");
    assert_eq!(r.rows[1][1], json!(3));
    assert_eq!(builds(&Engine::open(&p).unwrap()), 0);
    // A new partition file invalidates the snapshot.
    let dir = d.path().join("data/events/year=2025");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("part.csv"), "k,v\nd,4\n").unwrap();
    let e = Engine::open(&p).unwrap();
    assert_eq!(builds(&e), 1);
    assert_eq!(
        scalar(&e, "SELECT COUNT(DISTINCT year) FROM events"),
        json!(3)
    );
}

#[test]
fn parquet_glob_with_hive_partitioning_reads_in_place() {
    let d = tempfile::tempdir().unwrap();
    let e = Engine::open_memory().unwrap();
    for year in [2023, 2024] {
        let dir = d.path().join(format!("data/pq/year={year}"));
        fs::create_dir_all(&dir).unwrap();
        e.exec(&format!(
            "COPY (SELECT range AS v FROM range({})) TO '{}' (FORMAT parquet)",
            year - 2020,
            dir.join("x.parquet").display()
        ))
        .unwrap();
    }
    let mut def = td("pq", "data/pq/*/*.parquet", Format::Parquet, None);
    def.options.insert("hive_partitioning".into(), json!(true));
    let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
    assert_eq!(builds(&e), 0);
    let r = e
        .query("SELECT year, COUNT(*) FROM pq GROUP BY year ORDER BY year")
        .unwrap();
    assert_eq!(r.rows.len(), 2);
    assert_eq!(r.rows[0][1], json!(3));
    assert_eq!(r.rows[1][1], json!(4));
}

#[test]
fn snapshot_ndjson_type_change_after_sample() {
    let d = tempfile::tempdir().unwrap();
    let mut s = String::new();
    for i in 0..30_000 {
        s.push_str(&format!("{{\"a\": {i}, \"b\": \"x\"}}\n"));
    }
    s.push_str("{\"a\": \"not-a-number\", \"b\": \"y\"}\n");
    fs::write(d.path().join("e.ndjson"), s).unwrap();
    let e = Engine::open(&proj(
        d.path(),
        vec![td("e", "e.ndjson", Format::Ndjson, None)],
    ))
    .unwrap();
    assert_eq!(builds(&e), 1);
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM e"), json!(30_001));
    assert_eq!(scalar(&e, "SELECT COUNT(*) FROM e WHERE b = 'y'"), json!(1));
}

// ---------------------------------------------------------------- project_subdir

/// N1: `.cache` is swapped between a real folder and a link out of the project while
/// `project_subdir` runs. No call may ever create a folder outside the project.
#[cfg(target_os = "linux")]
#[test]
fn project_subdir_never_creates_through_a_swapped_link() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("p");
    fs::create_dir(&root).unwrap();
    let root = crate::paths::canonical(&root).unwrap();
    let outside = d.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::create_dir(root.join(".cache")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join(".cache-link")).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (stop, a, b) = (stop.clone(), root.join(".cache"), root.join(".cache-link"));
        std::thread::spawn(move || {
            use rustix::fs::{renameat_with, RenameFlags, CWD};
            while !stop.load(Ordering::Relaxed) {
                renameat_with(CWD, &a, CWD, &b, RenameFlags::EXCHANGE).unwrap();
            }
        })
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut calls = 0;
    let mut escaped: Option<String> = None;
    while Instant::now() < deadline && calls < 50_000 {
        calls += 1;
        // (The returned path itself is not re-resolved here: the swapper keeps running, so
        // any path through `.cache` may point outside by the time it is looked at.)
        let _ = crate::snapshot::project_subdir(&root, &[".cache", "snapshots"]);
        if fs::read_dir(&outside).unwrap().count() > 0 {
            escaped = Some("created a folder at the link target".into());
        }
        if escaped.is_some() {
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    swapper.join().unwrap();
    assert_eq!(escaped, None, "after {calls} calls");
}

/// N4: `..`, separators and empty parts are refused before anything is created.
#[test]
fn project_subdir_refuses_parent_and_separator_parts() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("p");
    fs::create_dir(&root).unwrap();
    let root = crate::paths::canonical(&root).unwrap();
    for parts in [
        &["..", "escape"][..],
        &[".cache/../../escape"][..],
        &["", "escape"][..],
        &[".", "escape"][..],
    ] {
        assert!(
            crate::snapshot::project_subdir(&root, parts).is_err(),
            "{parts:?}"
        );
    }
    assert!(
        !d.path().join("escape").exists(),
        "created outside the project"
    );
    assert!(!root.join("escape").exists());
}

// ---------------------------------------------------------------- text dates

/// `dmy` is day-first only (13/04), `mdy` is month-first only (04/13), `amb` is ambiguous,
/// `iso` is ISO, `ts` has times, `mixed` holds both kinds.
const DATES_CSV: &str = "id,dmy,mdy,amb,iso,ts,mixed\n\
    1,13/04/2026,04/13/2026,03/04/2026,2026-04-03,03/04/2026 10:30,13/04/2026\n\
    2,03/04/2026,03/04/2026,05/06/2026,2026-04-13,05/06/2026 23:59:59,04/13/2026\n";

fn text(e: &Engine, sql: &str) -> String {
    e.query(sql).unwrap().rows[0][0]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn dates_engine(options: &[(&str, Value)]) -> (tempfile::TempDir, Project, Engine) {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("d.csv"), DATES_CSV).unwrap();
    let mut def = td("d", "d.csv", Format::Csv, None);
    for (k, v) in options {
        def.options.insert((*k).into(), v.clone());
    }
    let p = proj(d.path(), vec![def]);
    let e = Engine::open(&p).unwrap();
    (d, p, e)
}

fn check_default_dates(e: &Engine) {
    let ty = |c: &str| {
        e.table_columns(None, "d")
            .unwrap()
            .into_iter()
            .find(|(n, _)| n == c)
            .unwrap()
            .1
    };
    // 03/04/2026 is 3 April by default.
    assert_eq!(ty("amb"), "DATE");
    assert_eq!(
        text(e, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id=1"),
        "2026-04-03"
    );
    assert_eq!(
        text(e, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id=2"),
        "2026-06-05"
    );
    // A first part over 12: day-first.
    assert_eq!(
        text(e, "SELECT CAST(dmy AS VARCHAR) FROM d WHERE id=2"),
        "2026-04-03"
    );
    // A second part over 12: month-first, so 03/04/2026 in that column is 4 March.
    assert_eq!(ty("mdy"), "DATE");
    assert_eq!(
        text(e, "SELECT CAST(mdy AS VARCHAR) FROM d WHERE id=1"),
        "2026-04-13"
    );
    assert_eq!(
        text(e, "SELECT CAST(mdy AS VARCHAR) FROM d WHERE id=2"),
        "2026-03-04"
    );
    // ISO always works.
    assert!(ty("iso").starts_with("DATE") || ty("iso").starts_with("TIMESTAMP"));
    assert!(text(e, "SELECT CAST(iso AS VARCHAR) FROM d WHERE id=2").starts_with("2026-04-13"));
    // Times make a timestamp, still day-first.
    assert_eq!(ty("ts"), "TIMESTAMP");
    assert_eq!(
        text(e, "SELECT CAST(ts AS VARCHAR) FROM d WHERE id=1"),
        "2026-04-03 10:30:00"
    );
    // Both kinds in one column: stays text.
    assert_eq!(ty("mixed"), "VARCHAR");
    let orders: Vec<(String, DateOrder)> = e
        .date_columns(None, "d")
        .into_iter()
        .map(|c| (c.column, c.order))
        .collect();
    assert!(
        orders.contains(&("amb".into(), DateOrder::Dmy)),
        "{orders:?}"
    );
    assert!(
        orders.contains(&("dmy".into(), DateOrder::Dmy)),
        "{orders:?}"
    );
    assert!(
        orders.contains(&("mdy".into(), DateOrder::Mdy)),
        "{orders:?}"
    );
    assert!(!orders.iter().any(|(c, _)| c == "mixed"), "{orders:?}");
}

#[test]
fn text_dates_day_first_by_default_with_month_first_detection() {
    let (_d, _p, e) = dates_engine(&[]);
    check_default_dates(&e);
    let w = e.take_warnings();
    assert!(
        w.iter()
            .any(|w| w.contains("'mixed'") && w.contains("kept as text")),
        "{w:?}"
    );
}

#[test]
fn text_dates_same_without_snapshot() {
    let (d, _p, e) = dates_engine(&[("snapshot", json!(false))]);
    assert!(snapshot_files(d.path()).is_empty());
    check_default_dates(&e);
}

#[test]
fn text_dates_explicit_order_overrides_detection() {
    let (_d, _p, e) = dates_engine(&[("date_order", json!("mdy"))]);
    assert_eq!(
        text(&e, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id=1"),
        "2026-03-04"
    );
    assert_eq!(
        text(&e, "SELECT CAST(ts AS VARCHAR) FROM d WHERE id=1"),
        "2026-03-04 10:30:00"
    );
    // 13/04/2026 is not a month-first date: that column stays text, with a warning.
    let ty = e.table_columns(None, "d").unwrap();
    assert_eq!(ty.iter().find(|(n, _)| n == "dmy").unwrap().1, "VARCHAR");
    assert!(e.take_warnings().iter().any(|w| w.contains("'dmy'")));
    let (_d2, _p2, e2) = dates_engine(&[("date_order", json!("dmy"))]);
    assert_eq!(
        text(&e2, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id=1"),
        "2026-04-03"
    );
    // The date order is Kalq's: it is never passed to DuckDB's reader.
    let r = e2
        .query("SELECT sql FROM duckdb_views() WHERE view_name='d'")
        .unwrap();
    assert!(!r.rows[0][0].as_str().unwrap().contains("date_order"));
}

#[test]
fn text_dates_snapshot_rebuild_keeps_the_order() {
    let (d, p, e) = dates_engine(&[("date_order", json!("mdy"))]);
    assert_eq!(builds(&e), 1);
    drop(e);
    // Force a rebuild: remove the cached snapshot.
    for f in snapshot_files(d.path()) {
        fs::remove_file(d.path().join(".cache/snapshots").join(f)).unwrap();
    }
    let e2 = Engine::open(&p).unwrap();
    assert_eq!(builds(&e2), 1, "snapshot was not rebuilt");
    assert_eq!(
        text(&e2, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id=1"),
        "2026-03-04"
    );
    // A changed date order is a different snapshot.
    let mut p2 = p.clone();
    p2.tables[0]
        .options
        .insert("date_order".into(), json!("dmy"));
    let e3 = Engine::open(&p2).unwrap();
    assert_eq!(builds(&e3), 1);
    assert_eq!(
        text(&e3, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id=1"),
        "2026-04-03"
    );
}

#[test]
fn text_dates_respect_explicit_types_and_bad_order_is_refused() {
    let (_d, _p, e) = dates_engine(&[("types", json!({"amb": "VARCHAR"}))]);
    let cols = e.table_columns(None, "d").unwrap();
    assert_eq!(cols.iter().find(|(n, _)| n == "amb").unwrap().1, "VARCHAR");
    assert_eq!(cols.iter().find(|(n, _)| n == "dmy").unwrap().1, "DATE");
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("d.csv"), DATES_CSV).unwrap();
    let mut def = td("d", "d.csv", Format::Csv, None);
    def.options.insert("date_order".into(), json!("dym"));
    let p = proj(d.path(), vec![def.clone()]);
    let e = Engine::open_memory().unwrap();
    let err = e.register_table(&p, &def).unwrap_err().to_string();
    assert!(err.contains("date order"), "{err}");
}

#[test]
fn text_dates_in_excel_text_cells() {
    use rust_xlsxwriter::Workbook;
    let d = tempfile::tempdir().unwrap();
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.write_string(0, 0, "when").unwrap();
    ws.write_string(0, 1, "n").unwrap();
    for (i, v) in ["03/04/2026", "13/04/2026"].iter().enumerate() {
        ws.write_string(i as u32 + 1, 0, *v).unwrap();
        ws.write_number(i as u32 + 1, 1, i as f64).unwrap();
    }
    wb.save(d.path().join("x.xlsx")).unwrap();
    let e = Engine::open(&proj(d.path(), vec![td("X", "x.xlsx", Format::Xlsx, None)])).unwrap();
    assert_eq!(
        text(&e, "SELECT CAST(\"when\" AS VARCHAR) FROM X WHERE n = 0"),
        "2026-04-03"
    );
    assert_eq!(e.date_columns(None, "X")[0].order, DateOrder::Dmy);
}

#[test]
fn text_dates_other_separators_short_years_and_year_first() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("s.csv"),
        "id,dots,dashes,short,ymd\n1,03.04.2026,3-4-2026,03/04/26,2026/04/03\n2,13.04.2026,13-4-2026,13/04/26,2026/12/31\n",
    )
    .unwrap();
    let e = Engine::open(&proj(d.path(), vec![td("s", "s.csv", Format::Csv, None)])).unwrap();
    for col in ["dots", "dashes", "short", "ymd"] {
        assert_eq!(
            text(
                &e,
                &format!("SELECT CAST({col} AS VARCHAR) FROM s WHERE id=1")
            ),
            "2026-04-03",
            "{col}"
        );
    }
    let orders: Vec<_> = e
        .date_columns(None, "s")
        .into_iter()
        .map(|c| (c.column, c.order))
        .collect();
    assert!(
        orders.contains(&("ymd".into(), DateOrder::Ymd)),
        "{orders:?}"
    );
    assert!(
        orders.contains(&("short".into(), DateOrder::Dmy)),
        "{orders:?}"
    );
}

/// A date column empty for the first 3000 rows (beyond the 2048-row discovery
/// sample) is still found and read day-first, or in the order the table sets.
fn sparse_dates_csv() -> String {
    let mut csv = String::from("id,refund_date,late_text\n");
    for i in 0..3000 {
        csv.push_str(&format!("{i},,\n"));
    }
    csv.push_str("3000,03/04/2026,05/06/2026\n3001,05/06/2026,07/08/2026\n");
    csv
}

fn sparse_engine(options: &[(&str, Value)]) -> (tempfile::TempDir, Engine) {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("s.csv"), sparse_dates_csv()).unwrap();
    let mut def = td("s", "s.csv", Format::Csv, None);
    for (k, v) in options {
        def.options.insert((*k).into(), v.clone());
    }
    let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
    (d, e)
}

#[test]
fn sparse_text_dates_beyond_the_sample_are_day_first_by_default() {
    // A small sniffer sample leaves the sparse columns VARCHAR (the "late" path); the default
    // sniffer sample sees the dates and would type them DATE itself.
    for opts in [
        vec![],
        vec![("snapshot", json!(false))],
        vec![("sample_size", json!(1024))],
        vec![("sample_size", json!(1024)), ("snapshot", json!(false))],
    ] {
        let (_d, e) = sparse_engine(&opts);
        for col in ["refund_date", "late_text"] {
            let got = text(
                &e,
                &format!("SELECT CAST({col} AS VARCHAR) FROM s WHERE id = 3000"),
            );
            let want = if col == "refund_date" {
                "2026-04-03"
            } else {
                "2026-06-05"
            };
            assert_eq!(got, want, "{col} {opts:?}");
        }
        let orders: Vec<_> = e
            .date_columns(None, "s")
            .into_iter()
            .map(|c| (c.column, c.order))
            .collect();
        assert!(
            orders.contains(&("refund_date".into(), DateOrder::Dmy)),
            "{orders:?}"
        );
    }
}

#[test]
fn sparse_text_dates_beyond_the_sample_honour_mdy() {
    for opts in [
        vec![("date_order", json!("mdy"))],
        vec![("date_order", json!("mdy")), ("snapshot", json!(false))],
        vec![("date_order", json!("mdy")), ("sample_size", json!(1024))],
    ] {
        let (_d, e) = sparse_engine(&opts);
        assert_eq!(
            text(
                &e,
                "SELECT CAST(refund_date AS VARCHAR) FROM s WHERE id = 3000"
            ),
            "2026-03-04",
            "{opts:?}"
        );
        assert_eq!(
            text(
                &e,
                "SELECT CAST(late_text AS VARCHAR) FROM s WHERE id = 3000"
            ),
            "2026-05-06",
            "{opts:?}"
        );
    }
}

// ---------------------------------------------------------------- text dates, continued

fn passes(e: &Engine) -> usize {
    e.state.lock().unwrap().date_passes
}

fn col_type(e: &Engine, table: &str, col: &str) -> String {
    e.table_columns(None, table)
        .unwrap()
        .into_iter()
        .find(|(n, _)| n == col)
        .unwrap()
        .1
}

/// A column empty for its first 1000 rows whose later values DuckDB's own sniffer types as
/// DATE in the order it guesses (`a`, `b`), next to an ISO column. Kalq's order decides.
/// (DuckDB 2.0.1 types a column empty for its first ~2048 rows as VARCHAR whatever the
/// `sample_size`, so those columns take the screening-window path instead.)
fn sniffer_csv(dir: &Path, a: &str, b: &str) -> PathBuf {
    let mut csv = String::from("id,d,iso\n");
    for i in 0..1000 {
        csv.push_str(&format!("{i},,\n"));
    }
    csv.push_str(&format!("1000,{a},2026-04-03\n1001,{b},2026-04-04\n"));
    let p = dir.join("sn.csv");
    fs::write(&p, csv).unwrap();
    p
}

fn sniffed_type(p: &Path, col: &str) -> Value {
    let raw = Engine::open_memory().unwrap();
    let r = raw
        .query(&format!(
            "DESCRIBE SELECT * FROM read_csv_auto({})",
            quote_lit(&p.to_string_lossy())
        ))
        .unwrap();
    r.rows.iter().find(|r| r[0] == json!(col)).unwrap()[1].clone()
}

fn sniffer_case(a: &str, b: &str, options: &[(&str, Value)]) -> (tempfile::TempDir, Engine) {
    let d = tempfile::tempdir().unwrap();
    let p = sniffer_csv(d.path(), a, b);
    // Precondition: DuckDB's sniffer alone would type the sparse column as a date.
    assert_eq!(sniffed_type(&p, "d"), json!("DATE"), "{a} {b}");
    let mut def = td("sn", "sn.csv", Format::Csv, None);
    for (k, v) in options {
        def.options.insert((*k).into(), v.clone());
    }
    let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
    (d, e)
}

#[test]
fn sparse_columns_the_sniffer_types_as_dates_follow_kalqs_order() {
    let at = |e: &Engine, id: u32| {
        text(
            e,
            &format!("SELECT CAST(d AS VARCHAR) FROM sn WHERE id = {id}"),
        )
    };
    let order = |e: &Engine| e.date_columns(None, "sn").first().map(|c| c.order);
    for extra in [vec![], vec![("snapshot", json!(false))]] {
        let with = |o: &str| {
            let mut v = extra.clone();
            v.push(("date_order", json!(o)));
            v
        };
        // Day-first only (13/04, 25/12).
        let (_d, e) = sniffer_case("13/04/2026", "25/12/2026", &extra);
        assert_eq!(at(&e, 1000), "2026-04-13", "{extra:?}");
        assert_eq!(order(&e), Some(DateOrder::Dmy));
        assert!(
            text(&e, "SELECT CAST(iso AS VARCHAR) FROM sn WHERE id = 1000")
                .starts_with("2026-04-03")
        );
        assert!(!e.date_columns(None, "sn").iter().any(|c| c.column == "iso"));
        let (_d, e) = sniffer_case("13/04/2026", "25/12/2026", &with("mdy"));
        assert_eq!(col_type(&e, "sn", "d"), "VARCHAR", "{extra:?}");
        assert!(
            e.take_warnings().iter().any(|w| w.contains("'d'")),
            "{extra:?}"
        );

        // Month-first only (04/13, 03/04): auto detects it; forced dmy keeps text.
        let (_d, e) = sniffer_case("04/13/2026", "03/04/2026", &extra);
        assert_eq!(at(&e, 1001), "2026-03-04", "{extra:?}");
        assert_eq!(order(&e), Some(DateOrder::Mdy));
        let (_d, e) = sniffer_case("04/13/2026", "03/04/2026", &with("dmy"));
        assert_eq!(col_type(&e, "sn", "d"), "VARCHAR", "{extra:?}");
        assert!(
            e.take_warnings().iter().any(|w| w.contains("'d'")),
            "{extra:?}"
        );

        // Ambiguous (03/04, 05/06): day-first by default, month-first when told.
        let (_d, e) = sniffer_case("03/04/2026", "05/06/2026", &extra);
        assert_eq!(at(&e, 1000), "2026-04-03", "{extra:?}");
        let (_d, e) = sniffer_case("03/04/2026", "05/06/2026", &with("mdy"));
        assert_eq!(at(&e, 1000), "2026-03-04", "{extra:?}");
        assert_eq!(order(&e), Some(DateOrder::Mdy));
    }
}

/// Sparse prose columns (empty for 3000 rows) and an all-empty column: no whole-column date
/// pass, no warning, no date entry, and the type DuckDB gives them.
#[test]
fn sparse_non_date_and_all_empty_columns_skip_the_date_pass() {
    let d = tempfile::tempdir().unwrap();
    let mut csv = String::from("id,notes,blank\n");
    for i in 0..3000 {
        csv.push_str(&format!("{i},,\n"));
    }
    csv.push_str("3000,Customer called,\n3001,03/04/2026 maybe,\n");
    fs::write(d.path().join("n.csv"), &csv).unwrap();
    let raw = Engine::open_memory().unwrap();
    let duck: Vec<(String, String)> = raw
        .query(&format!(
            "DESCRIBE SELECT * FROM read_csv_auto({})",
            quote_lit(&d.path().join("n.csv").to_string_lossy())
        ))
        .unwrap()
        .rows
        .iter()
        .map(|r| (r[0].as_str().unwrap().into(), r[1].as_str().unwrap().into()))
        .collect();
    for extra in [vec![], vec![("snapshot", json!(false))]] {
        let mut def = td("n", "n.csv", Format::Csv, None);
        for (k, v) in &extra {
            def.options.insert((*k).into(), v.clone());
        }
        let p = proj(d.path(), vec![def]);
        let e = Engine::open(&p).unwrap();
        assert_eq!(
            passes(&e),
            0,
            "date pass run for non-date columns {extra:?}"
        );
        assert!(e.take_warnings().is_empty(), "{extra:?}");
        assert!(e.date_columns(None, "n").is_empty(), "{extra:?}");
        for (c, ty) in &duck {
            assert_eq!(&col_type(&e, "n", c), ty, "{c} {extra:?}");
        }
        assert_eq!(
            scalar(&e, "SELECT COUNT(*) FROM n WHERE blank IS NULL"),
            json!(3002)
        );
        // Reopen: the snapshot (and its date decisions) is reused, nothing is rescanned.
        let e2 = Engine::open(&p).unwrap();
        assert_eq!(passes(&e2), 0);
        if extra.is_empty() {
            assert_eq!(builds(&e2), 0);
        }
    }
}

/// A column whose first value comes after the screening window is found in the columnar
/// snapshot (one pass over that column) and read day-first; a reopen does not rescan.
#[test]
fn dates_beyond_the_screening_window_convert_in_the_snapshot() {
    let d = tempfile::tempdir().unwrap();
    let rows = crate::dates::WINDOW_ROWS + 10;
    let mut csv = String::with_capacity(rows * 8);
    csv.push_str("id,refund\n");
    for i in 0..rows {
        csv.push_str(&format!("{i},\n"));
    }
    csv.push_str(&format!("{rows},03/04/2026\n"));
    fs::write(d.path().join("w.csv"), &csv).unwrap();
    let p = proj(d.path(), vec![td("w", "w.csv", Format::Csv, None)]);
    let e = Engine::open(&p).unwrap();
    assert_eq!(
        text(
            &e,
            &format!("SELECT CAST(refund AS VARCHAR) FROM w WHERE id = {rows}")
        ),
        "2026-04-03"
    );
    assert_eq!(e.date_columns(None, "w")[0].order, DateOrder::Dmy);
    let e2 = Engine::open(&p).unwrap();
    assert_eq!((builds(&e2), passes(&e2)), (0, 0));
    assert_eq!(e2.date_columns(None, "w")[0].order, DateOrder::Dmy);
}

#[test]
fn sparse_excel_dates_convert_and_sparse_notes_do_not() {
    use rust_xlsxwriter::Workbook;
    let d = tempfile::tempdir().unwrap();
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    for (c, h) in ["id", "when", "notes"].iter().enumerate() {
        ws.write_string(0, c as u16, *h).unwrap();
    }
    for i in 0..3000u32 {
        ws.write_number(i + 1, 0, f64::from(i)).unwrap();
        ws.write_string(i + 1, 1, " ").unwrap();
        ws.write_string(i + 1, 2, " ").unwrap();
    }
    ws.write_number(3001, 0, 3000.0).unwrap();
    ws.write_string(3001, 1, "03/04/2026").unwrap();
    ws.write_string(3001, 2, "Customer called").unwrap();
    wb.save(d.path().join("x.xlsx")).unwrap();
    let e = Engine::open(&proj(d.path(), vec![td("X", "x.xlsx", Format::Xlsx, None)])).unwrap();
    assert_eq!(
        text(
            &e,
            "SELECT CAST(\"when\" AS VARCHAR) FROM X WHERE id = 3000"
        ),
        "2026-04-03"
    );
    assert_eq!(col_type(&e, "X", "notes"), "VARCHAR");
    assert_eq!(e.date_columns(None, "X").len(), 1);
    assert_eq!(passes(&e), 1, "only the date column is planned");
}

// ---------------------------------------------------------------- text dates, more cases

/// A `union_by_name` glob whose first file is longer than the screening window: the second
/// file's columns are empty in the window. Its text dates still follow Kalq's order (not the
/// sniffer's, which reads each file on its own), and its numbers keep their type.
fn union_glob(dir: &Path) {
    let g = dir.join("g");
    fs::create_dir_all(&g).unwrap();
    let rows = crate::dates::WINDOW_ROWS + 10;
    let mut a = String::with_capacity(rows * 8);
    a.push_str("id\n");
    for i in 0..rows {
        a.push_str(&format!("{i}\n"));
    }
    fs::write(g.join("a.csv"), a).unwrap();
    fs::write(
        g.join("b.csv"),
        "id,refund,n\n900001,03/04/2026,7\n900002,05/06/2026,8\n",
    )
    .unwrap();
}

#[test]
fn union_by_name_glob_dates_past_the_window_follow_kalqs_order() {
    let d = tempfile::tempdir().unwrap();
    union_glob(d.path());
    for extra in [vec![], vec![("snapshot", json!(false))]] {
        for (order, want) in [(None, "2026-04-03"), (Some("mdy"), "2026-03-04")] {
            let mut def = td("u", "g/*.csv", Format::Csv, None);
            def.options.insert("union_by_name".into(), json!(true));
            for (k, v) in &extra {
                def.options.insert((*k).into(), v.clone());
            }
            if let Some(o) = order {
                def.options.insert("date_order".into(), json!(o));
            }
            let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
            assert_eq!(
                text(
                    &e,
                    "SELECT CAST(refund AS VARCHAR) FROM u WHERE id = 900001"
                ),
                want,
                "{order:?} {extra:?}"
            );
            let dates = e.date_columns(None, "u");
            assert_eq!(dates.len(), 1, "{dates:?} {order:?} {extra:?}");
            assert_eq!(dates[0].column, "refund");
            assert_eq!(col_type(&e, "u", "n"), "BIGINT", "{order:?} {extra:?}");
            assert_eq!(scalar(&e, "SELECT SUM(n) FROM u"), json!(15));
        }
    }
}

fn whitespace_excel(dir: &Path) {
    use rust_xlsxwriter::Workbook;
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.write_string(0, 0, "notes").unwrap();
    ws.write_string(0, 1, "blank").unwrap();
    for i in 0..3000u32 {
        ws.write_string(i + 1, 0, " ").unwrap();
        ws.write_string(i + 1, 1, " ").unwrap();
    }
    ws.write_string(3001, 0, "Customer called").unwrap();
    ws.write_string(3001, 1, " ").unwrap();
    wb.save(dir.join("n.xlsx")).unwrap();
}

/// Excel: a table with only a sparse prose column and an all-whitespace column runs no date
/// pass and warns about nothing, with and without a snapshot.
#[test]
fn excel_sparse_notes_and_blank_columns_skip_the_date_pass() {
    let d = tempfile::tempdir().unwrap();
    whitespace_excel(d.path());
    for extra in [vec![], vec![("snapshot", json!(false))]] {
        let mut def = td("N", "n.xlsx", Format::Xlsx, None);
        for (k, v) in &extra {
            def.options.insert((*k).into(), v.clone());
        }
        let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
        assert_eq!(passes(&e), 0, "{extra:?}");
        assert!(e.take_warnings().is_empty(), "{extra:?}");
        assert!(e.date_columns(None, "N").is_empty(), "{extra:?}");
        assert_eq!(col_type(&e, "N", "notes"), "VARCHAR", "{extra:?}");
        assert_eq!(col_type(&e, "N", "blank"), "VARCHAR", "{extra:?}");
    }
}

/// CSV: a prose column whose first value comes after the screening window is screened in the
/// snapshot and found not to hold dates: no date pass, no warning, VARCHAR.
#[test]
fn sparse_prose_beyond_the_screening_window_skips_the_date_pass() {
    let d = tempfile::tempdir().unwrap();
    let rows = crate::dates::WINDOW_ROWS + 10;
    let mut csv = String::with_capacity(rows * 8);
    csv.push_str("id,cancel_note\n");
    for i in 0..rows {
        csv.push_str(&format!("{i},\n"));
    }
    csv.push_str(&format!("{rows},late reply\n"));
    fs::write(d.path().join("p.csv"), &csv).unwrap();
    for extra in [vec![], vec![("snapshot", json!(false))]] {
        let mut def = td("p", "p.csv", Format::Csv, None);
        for (k, v) in &extra {
            def.options.insert((*k).into(), v.clone());
        }
        let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
        assert_eq!(passes(&e), 0, "{extra:?}");
        assert!(e.take_warnings().is_empty(), "{extra:?}");
        assert!(e.date_columns(None, "p").is_empty(), "{extra:?}");
        assert_eq!(col_type(&e, "p", "cancel_note"), "VARCHAR", "{extra:?}");
        assert_eq!(
            text(&e, &format!("SELECT cancel_note FROM p WHERE id = {rows}")),
            "late reply"
        );
    }
}

#[test]
fn ensure_ext_never_switches_the_extension_directory_and_is_allowlisted() {
    let e = Engine::open_memory().unwrap();
    let dir = |e: &Engine| {
        e.query("SELECT current_setting('extension_directory')")
            .unwrap()
            .rows[0][0]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let before = dir(&e);
    // Built into the bundled DuckDB: loads without any download.
    e.ensure_ext("json").expect("bundled json loads");
    let err = e.ensure_ext("evil; DROP TABLE t").unwrap_err().to_string();
    assert!(err.contains("not permitted"), "{err}");
    // The refusal is loud on every call (rejected names are not cached).
    assert!(e.ensure_ext("evil; DROP TABLE t").is_err());
    assert_eq!(dir(&e), before, "extension_directory is never switched");
    // An inspection engine loads its extensions, then drops to a read-only directory.
    let net = Engine::open_network(&["json"]).unwrap();
    let d = std::path::PathBuf::from(dir(&net));
    assert!(d.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&d).unwrap().permissions().mode() & 0o777,
            0o500
        );
    }
}

#[cfg(unix)]
#[test]
fn ext_guard_read_only_covers_installed_subdirectories() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let e = Engine::open_memory().unwrap();
    let root = e.ext_guard.path().to_path_buf();
    // What an install of httpfs/excel leaves behind: <version>/<platform>/<file>.
    let sub = root.join("v9.9.9").join("test_platform");
    std::fs::create_dir_all(&sub).unwrap();
    let file = sub.join("ext.duckdb_extension");
    std::fs::write(&file, b"x").unwrap();
    e.ext_guard.set_writable(false).unwrap();
    for d in [&root, &root.join("v9.9.9"), &sub] {
        assert_eq!(mode(d), 0o500, "{d:?}");
    }
    assert_eq!(mode(&file), 0o400);
    // Running as root bypasses permission bits (documented), so only assert the refusal
    // when a write really is refused for the current user.
    let write = std::fs::write(sub.join("planted.duckdb_extension"), b"y");
    let probe = {
        let t = root.join("v9.9.9").join("probe");
        let r = std::fs::create_dir(&t);
        let _ = std::fs::remove_dir(&t);
        r
    };
    if write.is_err() {
        assert!(probe.is_err(), "both a file and a directory are refused");
        assert!(std::fs::write(&file, b"z").is_err());
    } else {
        let _ = std::fs::remove_file(sub.join("planted.duckdb_extension"));
        assert!(
            probe.is_ok(),
            "running as root: permission bits not enforced"
        );
    }
    // A symlink inside the directory is refused instead of followed.
    e.ext_guard.set_writable(true).unwrap();
    for d in [&root, &root.join("v9.9.9"), &sub] {
        assert_eq!(mode(d), 0o700, "{d:?}");
    }
    let target = tempfile::NamedTempFile::new().unwrap();
    std::fs::set_permissions(target.path(), std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(target.path(), sub.join("link")).unwrap();
    let err = e.ext_guard.set_writable(false).unwrap_err().to_string();
    assert!(err.contains("symlink"), "{err}");
    assert_eq!(
        mode(target.path()),
        0o600,
        "the link target is never chmodded"
    );
    // The walk keeps going past the refused entry, so the rest is locked; unlocking again (which
    // also reports the link) makes everything else writable so the link can be removed.
    assert!(e.ext_guard.set_writable(true).is_err());
    for d in [&root, &root.join("v9.9.9"), &sub] {
        assert_eq!(mode(d), 0o700, "{d:?}");
    }
    std::fs::remove_file(sub.join("link")).unwrap();
    // Drop removes the whole read-only tree.
    e.ext_guard.set_writable(false).unwrap();
    drop(e);
    assert!(!root.exists());
}

#[test]
fn closed_engine_never_installs_even_from_a_populated_repository() {
    use std::sync::atomic::Ordering;
    let probe = Engine::open_memory().unwrap();
    let q = |sql: &str| {
        probe.query(sql).unwrap().rows[0][0]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let version = q("SELECT library_version FROM pragma_version()");
    let platform = q("SELECT platform FROM pragma_platform()");
    let repo = tempfile::tempdir().unwrap();
    let d = repo.path().join(&version).join(&platform);
    std::fs::create_dir_all(&d).unwrap();
    // A decoy that INSTALL would read and reject as "not a DuckDB extension".
    std::fs::write(d.join("httpfs.duckdb_extension"), vec![0u8; 2048]).unwrap();
    let repo_sql = format!(
        "SET custom_extension_repository={}",
        crate::quote_lit(repo.path().to_str().unwrap())
    );
    // Control: a plain INSTALL does reach the repository (so the decoy is really consulted).
    let open = Engine::open_memory().unwrap();
    open.exec(&repo_sql).unwrap();
    let raw = open.exec("INSTALL httpfs").unwrap_err().to_string();
    assert!(raw.contains("not a DuckDB extension"), "{raw}");
    // Kalq itself never installs, not even on an open engine.
    for name in ["httpfs", "excel"] {
        let err = open.ensure_ext(name).unwrap_err().to_string();
        assert!(err.contains("cannot load DuckDB extension"), "{err}");
        assert!(!err.contains("not a DuckDB extension"), "{err}");
    }
    // Closed: the same engine and repository, but nothing is installed or even read.
    let closed = Engine::open_memory().unwrap();
    closed.exec(&repo_sql).unwrap();
    closed.installs_closed.store(true, Ordering::SeqCst);
    let err = closed.ensure_ext("httpfs").unwrap_err().to_string();
    assert!(
        err.contains("cannot load DuckDB extension 'httpfs'"),
        "{err}"
    );
    assert!(!err.contains("not a DuckDB extension"), "{err}");
    assert!(std::fs::read_dir(closed.ext_guard.path())
        .unwrap()
        .next()
        .is_none());

    // The flag is set by the constructors themselves (not flipped by the test): every real
    // closed engine reports it and refuses an install. Removing `installs_closed.store(true)`
    // from `open_locked` or `inspection` fails here.
    let proj_dir = tempfile::tempdir().unwrap();
    let project = Project::init(proj_dir.path().join("p")).unwrap();
    let cfg = EngineConfig::default();
    let real: Vec<(&str, Engine)> = vec![
        (
            "open_locked",
            Engine::open_locked(&project, &cfg).unwrap().0,
        ),
        (
            "open_locked_lenient",
            Engine::open_locked_lenient(&project, &cfg).unwrap().0,
        ),
        (
            "open_inspection",
            Engine::open_inspection(&[], &[]).unwrap(),
        ),
        (
            "open_inspection_with",
            Engine::open_inspection_with(&[], &[], &cfg).unwrap(),
        ),
        ("open_network", Engine::open_network(&[]).unwrap()),
    ];
    for (label, e) in &real {
        assert!(
            e.installs_closed.load(Ordering::SeqCst),
            "{label}: installs must be closed once the constructor returns"
        );
        let err = e.ensure_ext("httpfs").unwrap_err().to_string();
        assert!(
            err.contains("cannot load DuckDB extension 'httpfs'"),
            "{label}: {err}"
        );
        assert!(
            std::fs::read_dir(e.ext_guard.path())
                .unwrap()
                .next()
                .is_none(),
            "{label}: nothing may be installed"
        );
    }
    // The control engines are the open ones: not closed.
    assert!(!open.installs_closed.load(Ordering::SeqCst));
    assert!(!probe.installs_closed.load(Ordering::SeqCst));
}

/// The type text that `count_failures` interpolates into SQL (`TRY_CAST(.. AS {ty})`) is
/// rebuilt from the type grammar: a hostile "type" is refused before any SQL runs.
#[test]
fn count_failures_refuses_a_hostile_type() {
    let e = Engine::open_memory().unwrap();
    for ty in [
        "INTEGER) IS NULL); CREATE TABLE pwned AS SELECT 1; --",
        "BIGINT); INSTALL httpfs; --",
    ] {
        let err = crate::snapshot::count_failures(
            &e,
            "(SELECT 'a' AS c)",
            &[("c".to_string(), ty.to_string())],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("unsupported column type"), "{err}");
    }
    // A real sniffed type still works.
    let n = crate::snapshot::count_failures(
        &e,
        "(SELECT 'a' AS c)",
        &[("c".to_string(), "BIGINT".to_string())],
    )
    .unwrap();
    assert_eq!(n, vec![1]);
    let pwned = e
        .query("SELECT count(*) FROM duckdb_tables() WHERE table_name = 'pwned'")
        .unwrap();
    assert_eq!(pwned.rows[0][0], json!(0));
}

/// Whole numbers beyond 64 bits keep every digit, with and without a snapshot, also when the
/// person set the type.
#[test]
fn numbers_beyond_64_bits_keep_every_digit() {
    let long = "9".repeat(45);
    let max = "170141183460469231731687303715884105727";
    for extra in [
        vec![],
        vec![("snapshot", json!(false))],
        vec![("types", json!({"a": "HUGEINT"}))],
        vec![("types", json!({"a": "INT128"}))],
    ] {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join("l.csv"),
            format!("a,b,m,c\n10000000000000000000,{long},{max},7\n10000000000000000001,{long},{max},8\n"),
        )
        .unwrap();
        let mut def = td("l", "l.csv", Format::Csv, None);
        for (k, v) in extra.clone() {
            def.options.insert(k.into(), v);
        }
        let e = Engine::open(&proj(d.path(), vec![def])).unwrap();
        assert_eq!(
            e.query("SELECT COUNT(DISTINCT a), MAX(a), MAX(b), MAX(m), SUM(c) FROM l")
                .unwrap()
                .rows[0],
            vec![
                json!(2),
                json!(10000000000000000001_u64),
                json!(long),
                json!(max),
                json!(15)
            ],
            "{extra:?}"
        );
    }
}

#[test]
fn long_results_keep_every_digit() {
    let e = Engine::open_memory().unwrap();
    assert_eq!(
        scalar(&e, "SELECT 9223372036854775809::HUGEINT"),
        json!(9223372036854775809_u64)
    );
    assert_eq!(
        scalar(&e, "SELECT -9223372036854775809::HUGEINT"),
        json!("-9223372036854775809")
    );
    assert_eq!(scalar(&e, "SELECT 1e30::DOUBLE"), json!(1e30));
}

/// A saved table whose numeric column has to become text says so on every opening.
#[test]
fn a_39_digit_number_makes_the_column_text_and_is_reported() {
    let d = tempfile::tempdir().unwrap();
    let long = format!("1{}", "0".repeat(38));
    fs::write(d.path().join("l.csv"), format!("a\n9\n{long}\n")).unwrap();
    let mut def = td("l", "l.csv", Format::Csv, None);
    def.options.insert("types_checked".into(), json!(true));
    let p = proj(d.path(), vec![def]);
    for _ in 0..2 {
        let e = Engine::open(&p).unwrap();
        assert_eq!(scalar(&e, "SELECT a FROM l WHERE a <> '9'"), json!(long));
        let w = e.take_warnings();
        assert!(w.iter().any(|w| w.contains("39 digits")), "{w:?}");
    }
}
