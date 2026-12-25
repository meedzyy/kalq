//! The one place where Kalq turns a path into its real, absolute form.
//!
//! Everything that reaches the file lock (DuckDB's allowed folders), a comparison with the
//! project folder, a saved project file or a text shown to a person goes through [`canonical`].
//!
//! On Linux and macOS [`canonical`] is exactly `std::fs::canonicalize`. On Windows that call
//! returns the "verbatim" form (`\\?\D:\data`, `\\?\UNC\server\share`). DuckDB reads `?` in a
//! path as a wildcard and escapes it, so such a path never matches the allowed folders. Here the
//! verbatim form is turned back into the ordinary one (`D:\data`, `\\server\share`), but only
//! when that names exactly the same file. Anything else is refused with a sentence, never
//! passed on: the lock does not learn to accept a question mark.

use std::io;
use std::path::{Path, PathBuf};

/// Longest ordinary path accepted, in characters. Windows' old limit is 260 including the end
/// mark, and Kalq adds file names under a folder, so 240 leaves room.
pub const MAX_PLAIN_PATH_CHARS: usize = 240;

/// Resolves links and `..` like `std::fs::canonicalize`; on Windows returns the ordinary form of
/// the result, or an `InvalidInput` error saying why that cannot be done.
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    let resolved = std::fs::canonicalize(path)?;
    plain(resolved)
}

#[cfg(not(windows))]
fn plain(resolved: PathBuf) -> io::Result<PathBuf> {
    Ok(resolved)
}

#[cfg(windows)]
fn plain(resolved: PathBuf) -> io::Result<PathBuf> {
    let text = resolved
        .to_str()
        .ok_or_else(|| refused(&resolved.to_string_lossy(), "the name is not valid text"))?;
    plain_windows(text)
        .map(PathBuf::from)
        .map_err(|why| refused(text, &why))
}

/// The payload of the `io::Error` that [`canonical`] gives for a path it refuses, so that
/// [`is_refusal`] can tell it from any other I/O failure.
#[derive(Debug)]
struct PathRefused(String);

impl std::fmt::Display for PathRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PathRefused {}

/// Whether `e` is a refusal made by this module (a sentence for a person), not an I/O failure.
pub fn is_refusal(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<PathRefused>())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn refused(path: &str, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        PathRefused(format!("Kalq cannot use the path '{path}': {why}")),
    )
}

/// The ordinary Windows form of a path as `std::fs::canonicalize` returns it, or the reason it
/// cannot be given one. Pure text work, so it is tested on every system.
pub fn plain_windows(s: &str) -> Result<String, String> {
    let out: String;
    let unc: bool;
    if let Some(r) = strip_prefix_ci(s, r"\\?\UNC\") {
        out = format!(r"\\{r}");
        unc = true;
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        let b = r.as_bytes();
        let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
        if !drive || (b.len() > 2 && b[2] != b'\\') {
            return Err(r"it is a special kind of \\?\ path, not a drive or network folder".into());
        }
        out = r.to_string();
        unc = false;
    } else if s.starts_with(r"\\.\") {
        return Err(r"it is a device path (\\.\)".into());
    } else if s.starts_with(r"\\") {
        out = s.to_string();
        unc = true;
    } else {
        let b = s.as_bytes();
        let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
        if !drive {
            return Err("it is not a full path with a drive letter or a network name".into());
        }
        out = s.to_string();
        unc = false;
    }
    if out.chars().count() > MAX_PLAIN_PATH_CHARS {
        return Err(format!(
            "it is longer than {MAX_PLAIN_PATH_CHARS} characters, which Windows programs cannot all handle. Move the project (or the file) to a folder with a shorter path, for example directly under C:\\ or in your user folder, and open it there"
        ));
    }
    let (head, rest) = if unc {
        (None, &out[2..])
    } else {
        (Some(&out[..2]), out[2..].trim_start_matches('\\'))
    };
    if let Some(d) = head {
        debug_assert!(d.as_bytes()[1] == b':');
        if rest.is_empty() {
            return Ok(format!("{d}\\"));
        }
    }
    let parts: Vec<&str> = rest.split('\\').collect();
    if unc && (parts.len() < 2 || parts[0].is_empty() || parts[1].is_empty()) {
        return Err("a network path needs a server and a share name".into());
    }
    for (i, part) in parts.iter().enumerate() {
        // The last part of a folder name written with a closing backslash is empty: refuse
        // empty parts everywhere else.
        if part.is_empty() {
            if i + 1 == parts.len() && i > 0 {
                continue;
            }
            return Err("it has an empty part (two backslashes in a row)".into());
        }
        check_part(part)?;
    }
    Ok(out)
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

fn check_part(part: &str) -> Result<(), String> {
    if let Some(c) = part
        .chars()
        .find(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/') || (*c as u32) < 0x20)
    {
        return Err(format!(
            "the name '{part}' holds the character '{}' that a Windows file name cannot hold (a ':' means an alternate data stream)",
            c.escape_default()
        ));
    }
    if part.ends_with('.') || part.ends_with(' ') {
        return Err(format!(
            "the name '{part}' ends with a dot or a blank, which Windows silently drops"
        ));
    }
    let stem = part.split('.').next().unwrap_or("").trim_end_matches(' ');
    let upper = stem.to_uppercase();
    let numbered = |p: &str| {
        upper.strip_prefix(p).is_some_and(|n| {
            let mut it = n.chars();
            matches!(it.next(), Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'))
                && it.next().is_none()
        })
    };
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT")
    {
        return Err(format!(
            "the name '{part}' is a reserved Windows device name"
        ));
    }
    Ok(())
}

/// Whether a path text holds a `.` or `..` part (or an empty one after the first).
pub fn has_dot_parts(raw: &str) -> bool {
    raw.split(['\\', '/'])
        .enumerate()
        .any(|(i, part)| part == "." || part == ".." || (part.is_empty() && i > 0))
}

/// What one walk through a folder found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LinkScan {
    /// A plain sentence about the first link that leads outside the project or cannot be
    /// followed, naming the folder; `None` when every link leads back inside (or there is none).
    pub problem: Option<String>,
    /// Folders that could not be looked into (no right, too deep). They are no reason to refuse
    /// anything: the way to each table's file is checked on its own ([`outward_link_on_way`]).
    pub unreadable: Vec<PathBuf>,
}

/// The sentence for `path` when it is a link that leads outside `root` or cannot be followed.
fn link_problem(root: &Path, folder: &Path, path: &Path) -> Option<String> {
    let reason = match canonical(path) {
        Ok(target) => {
            if target.starts_with(root) {
                return None;
            }
            format!("leads to '{}', outside the project", target.display())
        }
        Err(e) => format!("cannot be followed ({e})"),
    };
    Some(format!(
        "The folder '{}' holds a link '{}' that {reason}. Kalq will not open this project while that link is there: remove the link or copy the files into the project.",
        folder.display(),
        path.display()
    ))
}

/// One walk through `folder` for links (symbolic links and junctions) whose real target is not
/// inside `root` or cannot be followed. `root` must be a resolved project folder. A link is never
/// entered: its target is resolved and compared as a whole. Called once per opening on Windows.
///
/// Why: DuckDB resolves a path itself before it compares it with the allowed folders, but it
/// cannot do that for a path longer than 259 characters and then compares text only, which does
/// not see a junction. Kalq therefore refuses such a link up front on Windows. It is a check at
/// one moment: a link made after it is not seen by this check.
pub fn outward_link(root: &Path, folder: &Path) -> LinkScan {
    const MAX_DEPTH: usize = 64;
    let mut scan = LinkScan::default();
    let mut stack = vec![(folder.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                scan.unreadable.push(dir);
                continue;
            }
        };
        for entry in entries {
            let Ok(entry) = entry else {
                scan.unreadable.push(dir.clone());
                break;
            };
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                scan.unreadable.push(path);
                continue;
            };
            if kind.is_symlink() {
                if let Some(sentence) = link_problem(root, folder, &path) {
                    scan.problem = Some(sentence);
                    return scan;
                }
            } else if kind.is_dir() {
                if depth >= MAX_DEPTH {
                    scan.unreadable.push(path);
                } else {
                    stack.push((path, depth + 1));
                }
            }
        }
    }
    scan
}

/// The way to one file: every folder from the project down to `file`, and the file itself, is
/// looked at, and a link on that way that leads outside `root` or cannot be followed gives the
/// sentence. A few lookups, not a walk through the data folder; used when a table is added.
///
/// `file` may be relative or spelled through a link or another name for the project folder: it is
/// made absolute (no links resolved), then each folder going up from the file is looked at until
/// one is found whose resolved form is `root`. Nothing is checked above that folder, and nothing
/// when the file does not lie in the project at all (reading it is refused elsewhere).
pub fn outward_link_on_way(root: &Path, file: &Path) -> Option<String> {
    let file = std::path::absolute(file).ok()?;
    let steps: Vec<&Path> = file.ancestors().collect();
    // The folder that is the project (by its resolved form); only the steps below it count.
    let project = steps
        .iter()
        .position(|step| step.exists() && canonical(step).is_ok_and(|c| c == root))?;
    for step in &steps[..project] {
        let Ok(meta) = step.symlink_metadata() else {
            continue;
        };
        if meta.file_type().is_symlink() {
            let folder = step.parent().unwrap_or(step);
            if let Some(sentence) = link_problem(root, folder, step) {
                return Some(sentence);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_drive_and_network_forms_become_ordinary() {
        assert_eq!(
            plain_windows(r"\\?\D:\a\Kalq küche test\Kalq").unwrap(),
            r"D:\a\Kalq küche test\Kalq"
        );
        assert_eq!(plain_windows(r"\\?\c:\").unwrap(), r"c:\");
        assert_eq!(plain_windows(r"\\?\C:").unwrap(), r"C:\");
        assert_eq!(
            plain_windows(r"\\?\UNC\srv\share\x\y.csv").unwrap(),
            r"\\srv\share\x\y.csv"
        );
        assert_eq!(plain_windows(r"\\?\unc\srv\share").unwrap(), r"\\srv\share");
        assert_eq!(
            plain_windows(r"D:\data\a[1].csv").unwrap(),
            r"D:\data\a[1].csv"
        );
        assert_eq!(plain_windows(r"\\srv\share\x").unwrap(), r"\\srv\share\x");
    }

    #[test]
    fn what_cannot_be_turned_back_is_refused() {
        for bad in [
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\x",
            r"\\?\GLOBALROOT\Device\x",
            r"\\.\C:\x",
            r"\\.\PhysicalDrive0",
            r"\\?\C:x",
            r"\\?\UNC\srv",
            r"\\?\UNC\\share\x",
            r"C:\data\CON",
            r"C:\data\nul.txt",
            r"C:\data\Com1",
            r"C:\data\LPT9.csv",
            "C:\\data\\COM\u{b9}",
            r"C:\data\file.",
            r"C:\data\file ",
            r"C:\data\dir.\file",
            r"C:\data\file.csv:stream",
            r"C:\data\a?b.csv",
            r"C:\data\a*b.csv",
            r"C:\data\a<b",
            r"C:\data\\file",
            r"relative\path",
            r"C:file",
            "C:\\data\\tab\tname",
        ] {
            assert!(plain_windows(bad).is_err(), "{bad} was accepted");
        }
        let long = format!(r"\\?\C:\{}", "x".repeat(MAX_PLAIN_PATH_CHARS));
        assert!(plain_windows(&long).is_err());
        let ok = format!(r"\\?\C:\{}", "x".repeat(MAX_PLAIN_PATH_CHARS - 4));
        assert!(plain_windows(&ok).is_ok());
    }

    #[test]
    fn brackets_and_dots_inside_a_name_are_fine() {
        for good in [
            r"C:\d\a[1].csv",
            r"C:\d\.cache",
            r"C:\d\a.b.csv",
            r"C:\d\CONSOLE.csv",
            r"C:\d\COM10",
            r"C:\d\a b.csv",
        ] {
            assert!(plain_windows(good).is_ok(), "{good} was refused");
        }
    }

    #[cfg(unix)]
    #[test]
    fn on_unix_it_is_std_canonicalize() {
        let d = tempfile::tempdir().unwrap();
        let sub = d.path().join("a b");
        std::fs::create_dir(&sub).unwrap();
        let odd = d.path().join("a b/../a b/./");
        assert_eq!(
            canonical(&odd).unwrap(),
            std::fs::canonicalize(&odd).unwrap()
        );
        assert!(canonical(&d.path().join("missing")).is_err());
    }

    #[test]
    fn dot_parts_are_found() {
        assert!(has_dot_parts(r"C:\p\data\.\.\..\x"));
        assert!(has_dot_parts("C:/p/../x"));
        assert!(!has_dot_parts(r"C:\p\.cache\x"));
    }

    #[cfg(unix)]
    #[test]
    fn links_inside_are_fine_links_outside_or_dangling_are_refused_with_a_sentence() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = canonical(tmp.path()).unwrap().join("proj");
        let data = root.join("data");
        std::fs::create_dir_all(data.join("sub")).unwrap();
        std::fs::write(data.join("sub/a.csv"), "x\n1\n").unwrap();
        let outside = canonical(tmp.path()).unwrap().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("peer.csv"), "x\n2\n").unwrap();
        let clean = LinkScan::default();
        assert_eq!(
            outward_link(&root, &data),
            clean,
            "plain folders are not affected"
        );
        symlink(data.join("sub"), data.join("inside-link")).unwrap();
        symlink(data.join("sub/a.csv"), data.join("inside-file-link.csv")).unwrap();
        assert_eq!(
            outward_link(&root, &data),
            clean,
            "links that stay inside work"
        );
        assert_eq!(
            outward_link_on_way(&root, &data.join("inside-link/a.csv")),
            None
        );
        symlink(&outside, data.join("out[1]")).unwrap();
        let said = outward_link(&root, &data)
            .problem
            .expect("a link out is refused");
        assert!(
            said.contains("holds a link") && said.contains("outside the project"),
            "{said}"
        );
        assert!(said.contains(&data.display().to_string()), "{said}");
        // The way to one file: only the links on that way count.
        let on_way = outward_link_on_way(&root, &data.join("out[1]/peer.csv")).expect("on the way");
        assert!(on_way.contains("outside the project"), "{on_way}");
        assert_eq!(outward_link_on_way(&root, &data.join("sub/a.csv")), None);
        assert_eq!(
            outward_link_on_way(&root, &data.join("not-made-yet.csv")),
            None
        );
        std::fs::remove_file(data.join("out[1]")).unwrap();
        symlink(outside.join("peer.csv"), data.join("file-out.csv")).unwrap();
        assert!(outward_link(&root, &data)
            .problem
            .unwrap()
            .contains("outside the project"));
        assert!(outward_link_on_way(&root, &data.join("file-out.csv")).is_some());
        std::fs::remove_file(data.join("file-out.csv")).unwrap();
        symlink(tmp.path().join("nowhere"), data.join("dangling")).unwrap();
        let said = outward_link(&root, &data).problem.unwrap();
        assert!(said.contains("cannot be followed"), "{said}");
        assert!(outward_link_on_way(&root, &data.join("dangling"))
            .unwrap()
            .contains("cannot be followed"));
    }

    #[cfg(unix)]
    #[test]
    fn the_way_is_checked_when_the_project_is_spelled_through_a_link() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let base = canonical(tmp.path()).unwrap();
        // A root with more parts than the spelling `L`, so counting parts would stop at once.
        let root = base.join("a/b/c/proj");
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let outside = base.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("peer.csv"), "x\n2\n").unwrap();
        symlink(&outside, data.join("out")).unwrap();
        let spelled = base.join("L");
        symlink(&root, &spelled).unwrap();
        let said = outward_link_on_way(&root, &spelled.join("data/out/peer.csv"))
            .expect("a link out is found through the other spelling");
        assert!(said.contains("outside the project"), "{said}");
        // Files that do not lie in the project are none of this check's business, even when a
        // link sits above them.
        assert_eq!(
            outward_link_on_way(&root, &base.join("L/../outside/peer.csv")),
            None
        );
        assert_eq!(outward_link_on_way(&root, &outside.join("peer.csv")), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_is_named_not_refused() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = canonical(tmp.path()).unwrap().join("proj");
        let data = root.join("data");
        let shut = data.join("shut");
        std::fs::create_dir_all(&shut).unwrap();
        std::fs::write(data.join("a.csv"), "x\n1\n").unwrap();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
        let scan = outward_link(&root, &data);
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
        if std::fs::read_dir(&shut).is_ok() && scan.unreadable.is_empty() {
            // Running with the right to read anything (for example as root): nothing to show.
            return;
        }
        assert_eq!(
            scan.problem, None,
            "an unreadable folder is no reason to refuse"
        );
        assert_eq!(scan.unreadable, vec![shut]);
    }
}
