//! Every example project keeps its files inside its own folder.
//!
//! Project SQL may read only the project's own `data/` and `.cache/` folders, so a
//! `project.yaml` that names a file outside its folder (`../data/raw/x.parquet`, an absolute
//! path, a link that leaves the folder) cannot open, render or bundle. This guard reads every
//! `example-projects/*/project.yaml` and `example-projects/*/kalq-project/project.yaml` and
//! fails on any such path. Set `KALQ_EXAMPLE_PROJECTS` to check another copy of the folder.
use std::path::{Component, Path, PathBuf};

/// Keys whose string values name files (Kalq manifests and the free-form draft manifests).
const PATH_KEYS: &[&str] = &["path", "db", "spec_path", "source", "cache", "output"];

fn examples_dir() -> PathBuf {
    std::env::var_os("KALQ_EXAMPLE_PROJECTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example-projects"))
}

/// Every `project.yaml` of the examples: the example folder's own and its `kalq-project`'s.
fn manifests(examples: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut dirs: Vec<_> = std::fs::read_dir(examples)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", examples.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        for m in [
            dir.join("project.yaml"),
            dir.join("kalq-project/project.yaml"),
        ] {
            if m.is_file() {
                out.push(m);
            }
        }
    }
    out
}

fn collect(v: &serde_yaml::Value, key: Option<&str>, out: &mut Vec<String>) {
    match v {
        serde_yaml::Value::Mapping(m) => {
            for (k, v) in m {
                collect(v, k.as_str(), out);
            }
        }
        serde_yaml::Value::Sequence(s) => s.iter().for_each(|v| collect(v, key, out)),
        serde_yaml::Value::String(s) if key.is_some_and(|k| PATH_KEYS.contains(&k)) => {
            out.push(s.clone())
        }
        _ => {}
    }
}

/// Whether `rel` leaves its folder by its text alone: absolute, rooted, a drive prefix, or
/// more `..` than folders at any point (`data/../../x`).
fn escapes_lexically(rel: &str) -> bool {
    let rel = rel.replace('\\', "/");
    // A Windows drive (`C:\x`, `C:/x`, `c:x`) is outside on every OS, not only on Windows.
    if let [d, b':', ..] = rel.as_bytes() {
        if d.is_ascii_alphabetic() {
            return true;
        }
    }
    let p = Path::new(&rel);
    if p.is_absolute() || p.has_root() {
        return true;
    }
    let mut depth = 0usize;
    for c in p.components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return true,
            },
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

/// Where `full` (lexically inside the canonical `root`) leads once links are followed, if that
/// is outside `root`. The deepest ancestor that exists is canonicalized, so a link folder
/// that leaves the project is caught before the file under it is written; a dangling link on
/// the way is judged by its own `read_link` target.
fn leaves_through_links(root: &Path, full: &Path) -> Option<PathBuf> {
    for a in full
        .ancestors()
        .take_while(|a| a.starts_with(root) && *a != root)
    {
        if a.exists() {
            let real = kalq_core::paths::canonical(a).ok()?;
            return (!real.starts_with(root)).then_some(real);
        }
        // `a` does not exist: a dangling link must not point outside either.
        if let Ok(target) = std::fs::read_link(a) {
            let mut t = PathBuf::new();
            for c in a.parent().unwrap().join(target).components() {
                match c {
                    Component::ParentDir => {
                        t.pop();
                    }
                    Component::CurDir => {}
                    c => t.push(c),
                }
            }
            if !t.starts_with(root) {
                return Some(t);
            }
        }
    }
    None
}

/// Every path in `manifest` that resolves outside the manifest's folder, as `file: path (why)`.
fn violations(manifest: &Path) -> Vec<String> {
    let dir = manifest.parent().unwrap();
    let text = std::fs::read_to_string(manifest).unwrap();
    let value: serde_yaml::Value = serde_yaml::from_str(&text)
        .unwrap_or_else(|e| panic!("{} is not YAML: {e}", manifest.display()));
    let mut paths = vec![];
    collect(&value, None, &mut paths);
    let root = kalq_core::paths::canonical(dir).unwrap();
    let mut bad = vec![];
    // Only web sources are exempt; `file://` and any other scheme are checked as paths.
    let web = |p: &str| {
        let l = p.to_ascii_lowercase();
        l.starts_with("http://") || l.starts_with("https://")
    };
    for p in paths.iter().filter(|p| !web(p)) {
        if p.contains("://") {
            bad.push(format!(
                "{}: {p} (only http:// and https:// sources may be outside the project)",
                manifest.display()
            ));
            continue;
        }
        if escapes_lexically(p) {
            bad.push(format!(
                "{}: {p} (outside the project folder)",
                manifest.display()
            ));
            continue;
        }
        // Once links are followed the path must stay inside too, even if the file itself does
        // not exist yet (a fresh clone): see `leaves_through_links`.
        if let Some(to) = leaves_through_links(&root, &root.join(p)) {
            bad.push(format!(
                "{}: {p} (links to {})",
                manifest.display(),
                to.display()
            ));
        }
    }
    bad
}

#[test]
fn every_example_project_path_stays_inside_its_project() {
    let examples = examples_dir();
    let manifests = manifests(&examples);
    let kalq = manifests
        .iter()
        .filter(|m| m.parent().unwrap().ends_with("kalq-project"))
        .count();
    // 15 research examples with a kalq-project, plus the sales project and the drafts.
    assert!(
        kalq >= 15,
        "found only {kalq} kalq-project manifests in {}",
        examples.display()
    );
    let bad: Vec<_> = manifests.iter().flat_map(|m| violations(m)).collect();
    assert!(
        bad.is_empty(),
        "{} example path(s) resolve outside their project folder:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn every_kalq_example_manifest_loads() {
    for m in manifests(&examples_dir()) {
        if m.parent().unwrap().ends_with("kalq-project") {
            kalq_core::Project::load(&m).unwrap_or_else(|e| panic!("{}: {e}", m.display()));
        }
    }
}

/// The guard itself: paths that leave the folder are caught, paths inside are not.
#[test]
fn guard_flags_paths_outside_the_project() {
    for (p, out) in [
        ("../data/raw/x.parquet", true),
        ("data/../../x.csv", true),
        ("/etc/passwd", true),
        ("..\\data\\x.csv", true),
        ("data/raw/x.parquet", false),
        ("./data/../data/x.csv", false),
        ("charts/a.yaml", false),
    ] {
        assert_eq!(escapes_lexically(p), out, "{p}");
    }
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("ex/kalq-project");
    std::fs::create_dir_all(proj.join("data")).unwrap();
    std::fs::write(
        proj.join("project.yaml"),
        "name: ex\nversion: 1\ntables:\n- name: a\n  source:\n    path: ../data/raw/a.parquet\n  \
         format: parquet\n- name: b\n  source:\n    path: data/b.csv\n  format: csv\ncharts:\n\
         - name: c\n  spec_path: ../c.yaml\n",
    )
    .unwrap();
    let bad = violations(&proj.join("project.yaml"));
    assert!(
        bad.iter().any(|b| b.contains("../data/raw/a.parquet")),
        "{bad:?}"
    );
    assert!(bad.iter().any(|b| b.contains("../c.yaml")), "{bad:?}");
    assert!(!bad.iter().any(|b| b.contains("data/b.csv")), "{bad:?}");
    #[cfg(unix)]
    {
        // A link inside the project that leads out of it.
        std::fs::write(tmp.path().join("outside.csv"), "x\n1\n").unwrap();
        std::os::unix::fs::symlink(tmp.path().join("outside.csv"), proj.join("data/b.csv"))
            .unwrap();
        let bad = violations(&proj.join("project.yaml"));
        assert!(
            bad.iter().any(|b| b.contains("data/b.csv (links to")),
            "{bad:?}"
        );
    }
}

/// The bypasses the first guard missed. Windows drive paths on every OS, any URL
/// scheme but http(s), and links out of the project whose target file does not exist yet.
#[test]
fn guard_flags_drive_paths_file_urls_and_dangling_links() {
    for p in ["C:\\data\\x.csv", "C:/data/x.csv", "c:x.csv", "D:\\"] {
        assert!(escapes_lexically(p), "{p}");
    }
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("ex/kalq-project");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(tmp.path().join("elsewhere")).unwrap();
    std::fs::write(
        proj.join("project.yaml"),
        "name: ex\nversion: 1\ntables:\n- name: a\n  source:\n    path: file:///etc/passwd\n  \
         format: csv\n- name: b\n  source:\n    path: https://example.org/b.csv\n  format: csv\n\
         - name: c\n  source:\n    path: data/raw/not-yet.parquet\n  format: parquet\n\
         - name: d\n  source:\n    path: cache/gone.csv\n  format: csv\n\
         - name: e\n  source:\n    path: inside/new.csv\n  format: csv\n",
    )
    .unwrap();
    std::fs::create_dir_all(proj.join("inside")).unwrap();
    #[cfg(unix)]
    {
        // `data` links out of the project; the file under it does not exist yet.
        std::os::unix::fs::symlink(tmp.path().join("elsewhere"), proj.join("data")).unwrap();
        // `cache` is a dangling link whose target is outside the project.
        std::os::unix::fs::symlink(tmp.path().join("missing-dir"), proj.join("cache")).unwrap();
    }
    let bad = violations(&proj.join("project.yaml"));
    assert!(
        bad.iter().any(|b| b.contains("file:///etc/passwd")),
        "{bad:?}"
    );
    assert!(!bad.iter().any(|b| b.contains("example.org")), "{bad:?}");
    assert!(!bad.iter().any(|b| b.contains("inside/new.csv")), "{bad:?}");
    #[cfg(unix)]
    {
        assert!(
            bad.iter().any(|b| b.contains("data/raw/not-yet.parquet")),
            "{bad:?}"
        );
        assert!(bad.iter().any(|b| b.contains("cache/gone.csv")), "{bad:?}");
    }
}
