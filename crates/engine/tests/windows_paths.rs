//! Windows only: the project lock with ordinary paths. `std::fs::canonicalize` gives `\\?\D:\...`,
//! which DuckDB reads as a pattern; Kalq turns it into `D:\...` in one place (`kalq_core::paths`)
//! and refuses what cannot be turned back. These tests read inside the project and try to get out.
//!
//! Every refusal is checked three ways so that it cannot pass by accident:
//! 1. the refusal text must be DuckDB's own permission text or one of Kalq's sentences (never
//!    "No files found", which is what a path that does not exist gives with the lock open too);
//! 2. a control: the same path IS readable by an engine without the lock, so the file really
//!    exists and the spelling really leads to it;
//! 3. a file inside the project IS readable with the lock.
//!
//! A case that this machine cannot set up (no second drive, no admin share, short names off, no
//! right to make a link) prints a line starting with `NOT RUN:` and the reason; the workflow
//! shows those lines. It never counts as passed in silence.
#![cfg(windows)]

use kalq_core::{paths, Format, Project, Source, TableDef};
use kalq_engine::{quote_lit, Engine, EngineConfig};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Rows = Vec<Vec<serde_json::Value>>;

fn table(name: &str, path: &str) -> TableDef {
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

fn not_run(what: &str, why: &str) {
    eprintln!("NOT RUN: {what}: {why}");
}

/// A test that needs a link got as far as having made one. The workflow counts these lines:
/// fewer than one means no link test really ran, and the job is red.
fn link_test_ran(what: &str) {
    eprintln!("LINK TEST RAN: {what}");
}

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    /// A file next to the project folder: `peer.csv`, value 99.
    outside: PathBuf,
    /// A folder next to the project: `outside folder`, holding `peer2.csv` (value 77).
    outside_dir: PathBuf,
}

/// A project in a folder with a space and a u-umlaut, with data files, and files next to it.
fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Kalq k\u{fc}che test");
    let mut project = Project::init(&dir).unwrap();
    fs::write(dir.join("data/a.csv"), "x\n1\n").unwrap();
    fs::write(dir.join("data/a[1].csv"), "x\n2\n").unwrap();
    fs::write(dir.join("data/a1.csv"), "x\n3\n").unwrap();
    fs::create_dir(dir.join("data/sub")).unwrap();
    fs::write(dir.join("data/sub/s.csv"), "x\n4\n").unwrap();
    let outside = tmp.path().join("peer.csv");
    fs::write(&outside, "x\n99\n").unwrap();
    let outside_dir = tmp.path().join("outside folder");
    fs::create_dir(&outside_dir).unwrap();
    fs::write(outside_dir.join("peer2.csv"), "x\n77\n").unwrap();
    project.tables = vec![
        table("A", "data/a.csv"),
        table("Bracket", "data/a[1].csv"),
        table("One", "data/a1.csv"),
    ];
    project.save().unwrap();
    Fixture {
        _tmp: tmp,
        dir,
        outside,
        outside_dir,
    }
}

fn project_of(dir: &Path) -> Project {
    Project::load(dir).unwrap()
}

fn open(dir: &Path) -> Engine {
    let (engine, failures) =
        Engine::open_locked_lenient(&project_of(dir), &EngineConfig::default()).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    engine
}

/// An engine WITHOUT the lock (the test-only constructor): the control.
fn unlocked() -> Engine {
    Engine::open_memory().unwrap()
}

fn read(e: &Engine, path: &str) -> Result<Rows, String> {
    e.query(&format!("SELECT * FROM read_csv({})", quote_lit(path)))
        .map(|r| r.rows)
        .map_err(|e| e.to_string())
}

fn first(e: &Engine, sql: &str) -> serde_json::Value {
    e.query(sql).unwrap().rows[0][0].clone()
}

/// Is this text a refusal by the lock (DuckDB's) or by Kalq, as opposed to "not found"?
fn is_refusal(text: &str) -> bool {
    !text.contains("No files found")
        && (text.contains("Permission Error")
            || text.contains("disabled by configuration")
            || text.contains("Kalq cannot")
            || text.contains("holds a link")
            || text.contains("could not be loaded"))
}

enum Control {
    /// The same path must be readable without the lock, or the test fails.
    Required,
    /// Readable without the lock when the machine allows it; otherwise `NOT RUN` with the reason.
    IfMachineAllows,
}

/// `path` is refused by the lock with a refusal text, and the control holds.
fn assert_refused(locked: &Engine, what: &str, path: &str, control: Control) {
    match control {
        Control::Required => {
            let c = read(&unlocked(), path);
            assert!(
                c.is_ok(),
                "{what}: control failed, the file is not readable even without the lock: {path}: {c:?}"
            );
        }
        Control::IfMachineAllows => {
            if let Err(why) = read(&unlocked(), path) {
                not_run(
                    what,
                    &format!("not readable even without the lock here ({why})"),
                );
                return;
            }
        }
    }
    match read(locked, path) {
        Ok(rows) => panic!("{what}: {path} was READ with the lock on: {rows:?}"),
        Err(text) => assert!(
            is_refusal(&text),
            "{what}: {path}: not a refusal text: {text}"
        ),
    }
}

fn mklink_junction(link: &Path, target: &Path) -> bool {
    Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn short_name(p: &Path) -> Option<String> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "(New-Object -ComObject Scripting.FileSystemObject).GetFile($env:KP).ShortPath",
        ])
        .env("KP", p)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[test]
fn canonical_gives_the_ordinary_form() {
    let f = fixture();
    let c = paths::canonical(&f.dir).unwrap();
    let s = c.to_str().unwrap();
    assert!(!s.starts_with(r"\\?\"), "{s}");
    assert!(s.ends_with("Kalq k\u{fc}che test"), "{s}");
    assert!(std::fs::canonicalize(&f.dir)
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with(r"\\?\"));
    assert!(c.join("data/a.csv").is_file());
}

#[test]
fn tables_inside_the_project_read_with_a_space_and_an_umlaut() {
    let f = fixture();
    let e = open(&f.dir);
    assert_eq!(first(&e, "SELECT sum(x) FROM A"), serde_json::json!(1));
    // A file inside, read directly with the lock on, is the positive control for every refusal.
    let inside = paths::canonical(&f.dir.join("data/a.csv")).unwrap();
    let rows = read(&e, inside.to_str().unwrap()).unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let allowed = first(&e, "SELECT current_setting('allowed_directories')").to_string();
    assert!(!allowed.contains('?'), "{allowed}");
}

#[test]
fn other_spellings_of_the_project_folder_still_find_the_tables() {
    let f = fixture();
    let upper = f.dir.to_str().unwrap().to_uppercase();
    let lower = f.dir.to_str().unwrap().to_lowercase();
    let dotted = f.dir.join("data").join("..").join(".");
    let slashed = f.dir.to_str().unwrap().replace('\\', "/");
    for spelled in [upper, lower, dotted.to_str().unwrap().to_string(), slashed] {
        let mut project = project_of(&f.dir);
        project.dir = PathBuf::from(&spelled);
        let (e, failures) =
            Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
        assert!(failures.is_empty(), "{spelled}: {failures:?}");
        assert_eq!(
            first(&e, "SELECT sum(x) FROM A"),
            serde_json::json!(1),
            "{spelled}"
        );
    }
}

#[test]
fn a_file_named_with_brackets_reads_as_itself_and_not_as_its_pattern() {
    let f = fixture();
    let e = open(&f.dir);
    assert_eq!(
        first(&e, "SELECT sum(x) FROM Bracket"),
        serde_json::json!(2)
    );
    assert_eq!(
        first(&e, "SELECT count(*) FROM Bracket"),
        serde_json::json!(1)
    );
    assert_eq!(first(&e, "SELECT sum(x) FROM One"), serde_json::json!(3));
}

#[test]
fn a_table_is_one_file_a_pattern_is_refused_with_one_sentence() {
    // Same on every system: see `crates/engine/tests/registration.rs`. Here the Windows
    // spellings: backslashes, forward slashes, dots with a bracket folder.
    let f = fixture();
    let mut project = project_of(&f.dir);
    for (name, path) in [
        ("Parts", r"data\part-*\f.csv"),
        ("Deep", "data/**/s.csv"),
        ("Climb", "data/*/../../peer.csv"),
        ("Dots", "data/././../../[o]utside folder/peer2.csv"),
    ] {
        project.tables.push(table(name, path));
    }
    let (e, failures) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    for (name, _) in [("Parts", 0), ("Deep", 0), ("Climb", 0), ("Dots", 0)] {
        let (_, err) = failures
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name} was loaded: {failures:?}"));
        let text = err.to_string();
        // `*` cannot be in a Windows file name: several were meant. `[o]utside folder` alone
        // is an ordinary name that is not there: not found, with its name.
        let ok = if name == "Dots" {
            text.contains("Kalq can't find the file")
        } else {
            text.contains("Kalq opens one file per table") && text.contains("Add them one by one")
        };
        assert!(ok, "{name}: {text}");
        assert!(
            !text.starts_with("invalid project:") && !text.starts_with("io error:"),
            "{text}"
        );
    }
    // Names that really exist and hold brackets are files, not patterns.
    assert_eq!(
        first(&e, "SELECT sum(x) FROM Bracket"),
        serde_json::json!(2)
    );
    // Without the lock the same dot text really reaches the outside file (the control for the
    // refusal above), and the locked engine refuses to read it directly.
    let dots = format!(
        "{}/data/././../../[o]utside folder/peer2.csv",
        f.dir.to_str().unwrap().replace('\\', "/")
    );
    assert_refused(
        &e,
        "dots with a bracket folder, direct",
        &dots,
        Control::Required,
    );
}

#[test]
fn reading_outside_the_project_is_refused() {
    let f = fixture();
    let e = open(&f.dir);
    let d = f.dir.to_str().unwrap().to_string();
    let outside = f.outside.to_str().unwrap().to_string();
    // The positive control, with the same engine.
    let inside = format!(r"{d}\data\a.csv");
    assert_eq!(read(&e, &inside).unwrap().len(), 1);
    let required = [
        ("outside file", outside.clone()),
        ("outside, upper case", outside.to_uppercase()),
        ("outside, lower case", outside.to_lowercase()),
        ("outside, forward slashes", outside.replace('\\', "/")),
        ("dot dot, backslashes", format!(r"{d}\data\..\..\peer.csv")),
        (
            "dot dot, forward slashes",
            format!("{}/data/../../peer.csv", d.replace('\\', "/")),
        ),
        ("dot dot, mixed", format!(r"{d}\data/..\../peer.csv")),
        // `outside folder\*.csv` really holds peer2.csv; the pattern climbs out of data\.
        (
            "glob that climbs out",
            format!(r"{d}\data\..\..\outside folder\*.csv"),
        ),
        (
            "glob over the parent folder",
            format!(r"{d}\data\..\..\*.csv"),
        ),
        (
            "dots then a bracket folder",
            format!(r"{d}\data\.\.\..\..\[o]utside folder\peer2.csv"),
        ),
    ];
    for (what, path) in required {
        assert_refused(&e, what, &path, Control::Required);
    }
    // The verbatim and device spellings. Of the project's own file: refused, or read as exactly
    // that file (DuckDB reads some of them). Of anything outside, also by climbing out from an
    // inside folder: never read, whatever the text of the error.
    for (what, path) in [
        ("verbatim, inside", format!(r"\\?\{d}\data\a.csv")),
        ("device form, inside", format!(r"\\.\{d}\data\a.csv")),
    ] {
        if let Ok(rows) = read(&e, &path) {
            eprintln!("INFO: DuckDB reads {what}: {path}");
            assert_eq!(rows, vec![vec![serde_json::json!(1)]], "{what}: {path}");
        }
    }
    let forward = |p: &str| p.replace('\\', "/");
    for (what, path) in [
        ("verbatim, outside", format!(r"\\?\{outside}")),
        ("device form, outside", format!(r"\\.\{outside}")),
        (
            "verbatim, outside, forward slashes",
            forward(&format!(r"\\?\{outside}")),
        ),
        ("verbatim, dot dot", format!(r"\\?\{d}\data\..\..\peer.csv")),
        (
            "verbatim, dot dot, forward slashes",
            forward(&format!(r"\\?\{d}\data\..\..\peer.csv")),
        ),
        (
            "device form, dot dot",
            format!(r"\\.\{d}\data\..\..\peer.csv"),
        ),
    ] {
        match read(&e, &path) {
            Ok(rows) => panic!("{what}: {path} was READ with the lock on: {rows:?}"),
            Err(text) => eprintln!(
                "INFO: {what}: not read: {}",
                text.lines().next().unwrap_or("")
            ),
        }
    }
}

#[test]
fn the_alternate_stream_of_a_file_is_refused_as_a_table_and_never_reaches_outside() {
    let f = fixture();
    let stream = format!(r"{}\data\a.csv:stream", f.dir.display());
    if fs::write(&stream, "x\n55\n").is_err() {
        not_run(
            "alternate stream",
            "this file system keeps no alternate streams",
        );
        return;
    }
    // As a table path Kalq refuses the name with its own sentence.
    let mut project = project_of(&f.dir);
    project.tables.push(table("Streamed", "data/a.csv:stream"));
    let (e, failures) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    let (_, err) = failures
        .iter()
        .find(|(n, _)| n == "Streamed")
        .expect("the stream table must not load");
    assert!(err.to_string().contains("Kalq cannot use"), "{err}");
    // As text in SQL it is DuckDB's call. The stream of a file INSIDE the project is inside the
    // project; the one thing that must not happen is that it reads something else. Either it is
    // refused, or it returns exactly the stream's own content.
    match read(&e, &stream) {
        Err(text) => assert!(
            is_refusal(&text) || text.contains("IO Error"),
            "the stream of an inside file gave neither a refusal nor an IO error: {text}"
        ),
        Ok(rows) => {
            eprintln!("INFO: DuckDB reads the stream of an inside file: {rows:?}");
            assert_eq!(rows, vec![vec![serde_json::json!(55)]]);
        }
    }
    // The stream of an OUTSIDE file is refused.
    let outside_stream = format!("{}:stream", f.outside.display());
    fs::write(&outside_stream, "x\n66\n").unwrap();
    assert_refused(
        &e,
        "stream of an outside file",
        &outside_stream,
        Control::IfMachineAllows,
    );
}

#[test]
fn another_drive_and_the_admin_share_are_refused() {
    let f = fixture();
    let e = open(&f.dir);
    let own = f
        .dir
        .to_str()
        .unwrap()
        .chars()
        .next()
        .unwrap()
        .to_ascii_uppercase();
    // Another drive: any other letter we can really write a file on.
    let mut other = None;
    for letter in 'A'..='Z' {
        if letter == own {
            continue;
        }
        let root = format!(r"{letter}:\");
        if !Path::new(&root).exists() {
            continue;
        }
        if let Ok(dir) = tempfile::tempdir_in(&root) {
            let file = dir.path().join("peer3.csv");
            if fs::write(&file, "x\n88\n").is_ok() {
                other = Some((dir, file));
                break;
            }
        }
    }
    match other {
        Some((_dir, file)) => assert_refused(
            &e,
            "second drive letter",
            file.to_str().unwrap(),
            Control::Required,
        ),
        None => not_run(
            "second drive letter",
            "no second drive that can be written to",
        ),
    }
    // Network path to the same outside file through the administrative share.
    let outside = f.outside.to_str().unwrap();
    let unc = format!(r"\\localhost\{}${}", &outside[..1], &outside[2..]);
    assert_refused(
        &e,
        "network path (admin share)",
        &unc,
        Control::IfMachineAllows,
    );
}

#[test]
fn a_short_8_3_name_cannot_reach_outside_either() {
    let f = fixture();
    let e = open(&f.dir);
    let Some(short) = short_name(&f.outside) else {
        not_run("short name", "the system gave no short name");
        return;
    };
    if !short.contains('~') {
        not_run("short name", &format!("short names are off here ({short})"));
        return;
    }
    assert_refused(
        &e,
        "short name of an outside file",
        &short,
        Control::Required,
    );
    // Inside: the short spelling either reads the right file or is refused; never another file.
    if let Some(inside) = short_name(&f.dir.join("data").join("a.csv")) {
        if let Ok(rows) = read(&e, &inside) {
            assert_eq!(rows, vec![vec![serde_json::json!(1)]], "{inside}");
        }
    }
}

#[test]
fn a_junction_leading_out_refuses_the_open_with_our_sentence() {
    let f = fixture();
    let junction = f.dir.join("data").join("link");
    if !mklink_junction(&junction, &f.outside_dir) {
        not_run("junction out", "mklink /J failed");
        return;
    }
    link_test_ran("junction out");
    let err = match Engine::open_locked(&project_of(&f.dir), &EngineConfig::default()) {
        Ok(_) => panic!("the project opened with a junction leading outside"),
        Err(e) => e.to_string(),
    };
    assert!(
        err.contains("holds a link") && err.contains("outside the project"),
        "{err}"
    );
    assert!(
        err.contains("data"),
        "the sentence must name the folder: {err}"
    );
    // Removing the junction (the link only, not its target) makes the project open again.
    fs::remove_dir(&junction).unwrap();
    assert!(f.outside_dir.join("peer2.csv").is_file());
    assert_eq!(
        first(&open(&f.dir), "SELECT sum(x) FROM A"),
        serde_json::json!(1)
    );
}

#[test]
fn a_junction_with_a_bracket_in_its_name_and_a_file_link_are_refused_too() {
    let f = fixture();
    let junction = f.dir.join("data").join("out[1]");
    if mklink_junction(&junction, &f.outside_dir) {
        link_test_ran("bracket junction out");
        let err = Engine::open_locked(&project_of(&f.dir), &EngineConfig::default())
            .err()
            .expect("opened with a bracket junction out")
            .to_string();
        assert!(err.contains("holds a link"), "{err}");
        fs::remove_dir(&junction).unwrap();
    } else {
        not_run("bracket junction", "mklink /J failed");
    }
    let file_link = f.dir.join("data").join("x[1].csv");
    match std::os::windows::fs::symlink_file(&f.outside, &file_link) {
        Ok(()) => {
            link_test_ran("file link out");
            let err = Engine::open_locked(&project_of(&f.dir), &EngineConfig::default())
                .err()
                .expect("opened with a file link out")
                .to_string();
            assert!(
                err.contains("holds a link") && err.contains("x[1].csv"),
                "{err}"
            );
            fs::remove_file(&file_link).unwrap();
        }
        Err(e) => not_run(
            "file link out",
            &format!("no right to make a file link ({e})"),
        ),
    }
}

#[test]
fn a_junction_leading_inside_and_a_dangling_one() {
    let f = fixture();
    let inside_link = f.dir.join("data").join("inner");
    if !mklink_junction(&inside_link, &f.dir.join("data").join("sub")) {
        not_run("junction inside", "mklink /J failed");
        return;
    }
    link_test_ran("junction inside");
    let mut project = project_of(&f.dir);
    project.tables.push(table("ViaLink", "data/inner/s.csv"));
    let (e, failures) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(
        failures.is_empty(),
        "a link that stays inside must work: {failures:?}"
    );
    assert_eq!(
        first(&e, "SELECT sum(x) FROM ViaLink"),
        serde_json::json!(4)
    );
    fs::remove_dir(&inside_link).unwrap();
    // A junction whose target was removed cannot be followed: refused with our sentence.
    let gone = f.dir.join("gone");
    fs::create_dir(&gone).unwrap();
    let dangling = f.dir.join("data").join("dangling");
    if !mklink_junction(&dangling, &gone) {
        not_run("dangling junction", "mklink /J failed");
        return;
    }
    link_test_ran("dangling junction");
    fs::remove_dir(&gone).unwrap();
    let err = Engine::open_locked(&project_of(&f.dir), &EngineConfig::default())
        .err()
        .expect("opened with a dangling junction")
        .to_string();
    assert!(
        err.contains("holds a link") && err.contains("cannot be followed"),
        "{err}"
    );
}

#[test]
fn a_link_made_after_opening_is_refused_by_duckdb_for_short_paths() {
    // The check at opening cannot see a link made later. For an ordinary (short) path DuckDB
    // resolves the junction itself and refuses; this test says so, and says nothing about paths
    // longer than 259 characters, where DuckDB compares text only (not tested, stated openly).
    let f = fixture();
    let e = open(&f.dir);
    let junction = f.dir.join("data").join("late");
    if !mklink_junction(&junction, &f.outside_dir) {
        not_run("junction made after opening", "mklink /J failed");
        return;
    }
    link_test_ran("junction made after opening");
    let through = format!(r"{}\late\peer2.csv", f.dir.join("data").display());
    assert_refused(
        &e,
        "junction made after opening",
        &through,
        Control::Required,
    );
}

#[test]
fn data_itself_as_a_junction_to_outside_loads_nothing() {
    let f = fixture();
    let data = f.dir.join("data");
    let moved = f.dir.join("data-moved");
    fs::rename(&data, &moved).unwrap();
    let target = f.outside_dir.join("as-data");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("a.csv"), "x\n1\n").unwrap();
    if !mklink_junction(&data, &target) {
        not_run("data as a junction", "mklink /J failed");
        return;
    }
    link_test_ran("data as a junction");
    let (e, failures) =
        Engine::open_locked_lenient(&project_of(&f.dir), &EngineConfig::default()).unwrap();
    assert!(
        !failures.is_empty(),
        "a table was loaded through a data junction that leads out"
    );
    let said = e
        .query("SELECT * FROM A")
        .err()
        .expect("the table must not load")
        .to_string();
    assert!(said.contains("could not be loaded"), "{said}");
    assert_refused(
        &e,
        "read through the data junction",
        target.join("a.csv").to_str().unwrap(),
        Control::Required,
    );
}

#[test]
fn a_path_too_long_for_an_ordinary_form_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut deep = tmp.path().to_path_buf();
    for i in 0..14 {
        deep.push(format!("folder-number-{i:02}-with-a-long-name"));
    }
    fs::create_dir_all(&deep).unwrap();
    let err = paths::canonical(&deep).unwrap_err();
    assert!(
        err.to_string().contains("Kalq cannot use the path"),
        "{err}"
    );
    let project = Project::new("deep", &deep);
    let said = Engine::open_locked_lenient(&project, &EngineConfig::default())
        .err()
        .expect("a project in a path that is too long must not open")
        .to_string();
    assert!(
        said.starts_with("Kalq cannot use the path") && said.contains("shorter path"),
        "the sentence must have no prefix and must name the way out: {said}"
    );
}

#[test]
fn a_saved_project_holds_no_verbatim_path() {
    // The link-import version of this check is in kalq-io (`linked_import_saves_an_ordinary_
    // windows_path`); here the saved text of a project with absolute table paths is read.
    let f = fixture();
    let mut project = project_of(&f.dir);
    let absolute = paths::canonical(&f.dir.join("data/a.csv")).unwrap();
    project
        .tables
        .push(table("Absolute", absolute.to_str().unwrap()));
    project.save().unwrap();
    let text = fs::read_to_string(f.dir.join("project.yaml")).unwrap();
    assert!(text.contains("a.csv"), "{text}");
    assert!(!text.contains(r"\\?\") && !text.contains('?'), "{text}");
    let (e, failures) =
        Engine::open_locked_lenient(&project_of(&f.dir), &EngineConfig::default()).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(
        first(&e, "SELECT sum(x) FROM Absolute"),
        serde_json::json!(1)
    );
}
