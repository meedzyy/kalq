//! Only a verified private copy of the shipped SQLite scanner may reach DuckDB's LOAD.

#[cfg(unix)]
#[cfg(feature = "db-connect")]
use crate::quote_lit;
#[cfg(feature = "db-connect")]
use duckdb::Connection;
#[cfg(feature = "db-connect")]
use serde::Deserialize;
#[cfg(unix)]
#[cfg(feature = "db-connect")]
use sha2::{Digest, Sha256};
#[cfg(unix)]
#[cfg(feature = "db-connect")]
use std::fs::File;
#[cfg(unix)]
use std::io;
#[cfg(all(unix, feature = "db-connect"))]
use std::io::{Read, Write};
use std::path::Path;
#[cfg(unix)]
#[cfg(feature = "db-connect")]
use std::path::PathBuf;
#[cfg(feature = "db-connect")]
use std::sync::OnceLock;

#[cfg(feature = "db-connect")]
const MANIFEST_JSON: &str = include_str!("../duckdb-extensions.json");
#[cfg(feature = "db-connect")]
const FILENAME: &str = "sqlite_scanner.duckdb_extension";

#[cfg(feature = "db-connect")]
#[derive(Debug, Deserialize)]
struct Manifest {
    duckdb_version: String,
    platforms: Vec<PlatformPin>,
}

#[cfg(feature = "db-connect")]
#[derive(Debug, Deserialize)]
struct PlatformPin {
    platform: String,
    status: String,
    filename: Option<String>,
    url: Option<String>,
    sha256_gz: Option<String>,
    sha256: Option<String>,
    reason: Option<String>,
}

#[cfg(feature = "db-connect")]
fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(feature = "db-connect")]
fn component(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

#[cfg(feature = "db-connect")]
impl Manifest {
    fn parse(json: &str) -> Result<Self, String> {
        let m: Self =
            serde_json::from_str(json).map_err(|e| format!("invalid extension manifest: {e}"))?;
        if !component(&m.duckdb_version) || m.platforms.is_empty() {
            return Err(
                "invalid DuckDB version or empty platform list in extension manifest".into(),
            );
        }
        let mut seen = std::collections::HashSet::new();
        for pin in &m.platforms {
            let valid = match pin.status.as_str() {
                "pinned" => {
                    pin.filename.as_deref() == Some(FILENAME)
                        && pin.sha256.as_deref().is_some_and(is_valid_sha256)
                        && pin.sha256_gz.as_deref().is_some_and(is_valid_sha256)
                        && pin.url.as_deref()
                            == Some(&format!(
                                "https://extensions.duckdb.org/{}/{}/{FILENAME}.gz",
                                m.duckdb_version, pin.platform
                            ))
                }
                "unavailable" => {
                    pin.sha256.is_none()
                        && pin.sha256_gz.is_none()
                        && pin.reason.as_ref().is_some_and(|s| !s.is_empty())
                }
                _ => false,
            };
            if !valid || !component(&pin.platform) || !seen.insert(&pin.platform) {
                return Err(format!(
                    "invalid extension pin for platform '{}'",
                    pin.platform
                ));
            }
        }
        Ok(m)
    }

    fn hash(&self, version: &str, platform: &str) -> Result<&str, String> {
        if self.duckdb_version != version {
            return Err(format!(
                "extension manifest pins DuckDB {}, not running DuckDB {version}",
                self.duckdb_version
            ));
        }
        self.platforms
            .iter()
            .find(|p| p.platform == platform)
            .and_then(|p| p.sha256.as_deref())
            .ok_or_else(|| {
                format!(
                    "SQLite import is unavailable on this platform ({platform}, DuckDB {version})"
                )
            })
    }
}

#[cfg(unix)]
#[cfg(feature = "db-connect")]
fn shipped_root() -> Result<PathBuf, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("cannot locate running executable: {e}"))?;
    Ok(exe
        .parent()
        .ok_or("executable has no parent directory")?
        .join("duckdb-extensions"))
}

#[cfg(unix)]
#[cfg(feature = "db-connect")]
fn open_source(root: &Path, version: &str, platform: &str) -> io::Result<File> {
    use rustix::fs::{open, openat, Mode, OFlags};
    use std::path::Component;
    #[cfg(target_os = "linux")]
    let access = OFlags::PATH;
    #[cfg(not(target_os = "linux"))]
    let access = OFlags::RDONLY;
    let directory = access | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    if root.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty extension directory",
        ));
    }
    let mut dir = open(
        if root.is_absolute() { "/" } else { "." },
        directory,
        Mode::empty(),
    )?;
    for part in root.components() {
        match part {
            Component::RootDir | Component::CurDir => (),
            Component::Normal(name) => dir = openat(&dir, name, directory, Mode::empty())?,
            Component::ParentDir => dir = openat(&dir, "..", directory, Mode::empty())?,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid extension directory",
                ))
            }
        }
    }
    for name in [version, platform] {
        dir = openat(&dir, name, directory, Mode::empty())?;
    }
    let file: File = openat(
        dir,
        FILENAME,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )?
    .into();
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular file",
        ));
    }
    Ok(file)
}

/// Engine-owned, freshly created, empty extension directory. DuckDB's `extension_directory`
/// points here, so nothing under `$HOME/.duckdb` is ever probed or written, and extensions an
/// engine installs on purpose (network inspection: httpfs, excel) land in this engine's own
/// directory and are deleted with it. The name is random and created with `create_dir`
/// (fails if present). On Unix it is mode 0700, and engines that load nothing further call
/// `set_writable(false)` (0500). That read-only mode is defence in depth only: it is not
/// enforced for root, and Windows has no equivalent here, so on those the protection is the
/// private fresh path plus `autoinstall`/`autoload` off, community and unsigned extensions off.
/// Neither mode stops DuckDB from fetching an extension from an explicit remote repository
/// (`INSTALL x FROM 'https://...'`) while external access is on; engines that keep it on
/// (network inspection) must only run engine-generated SQL.
///
/// On Unix the guard holds the directory's own descriptors from the moment it is made: the root
/// directory (`O_NOFOLLOW | O_DIRECTORY`), its parent, and the root's `(st_dev, st_ino)`. Every
/// later walk, unlock and removal works from those descriptors and never resolves the path again,
/// so replacing the guard directory, or an ancestor of it, with a link after creation redirects
/// nothing.
pub(crate) struct ExtGuard {
    path: std::path::PathBuf,
    #[cfg(unix)]
    root: std::os::fd::OwnedFd,
    #[cfg(unix)]
    parent: std::os::fd::OwnedFd,
    #[cfg(unix)]
    name: std::ffi::OsString,
    /// `(st_dev, st_ino)` of the directory this guard made.
    #[cfg(unix)]
    id: (u64, u64),
}

/// `(st_dev, st_ino)`: the identity of a file system object.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // the field types differ between platforms
fn dev_ino(st: &rustix::fs::Stat) -> (u64, u64) {
    (st.st_dev as u64, st.st_ino as u64)
}

#[cfg(unix)]
fn cleanup_owned(st: &rustix::fs::Stat, now: &rustix::fs::Stat, euid: u32) -> bool {
    st.st_uid == euid && now.st_uid == euid && dev_ino(now) == dev_ino(st)
}

/// The guard directory must belong to the effective user and be closed to group and others
/// (mode with no `0o077` bit), as `mkdirat(.., 0o700)` makes it.
#[cfg(unix)]
fn verify_private(st: &rustix::fs::Stat) -> std::io::Result<()> {
    verify_private_as(st, rustix::process::geteuid().as_raw())
}

#[cfg(unix)]
fn verify_private_as(st: &rustix::fs::Stat, euid: u32) -> std::io::Result<()> {
    if st.st_uid != euid {
        return Err(std::io::Error::other(
            "extension guard directory is owned by another user",
        ));
    }
    if st.st_mode & 0o077 != 0 {
        return Err(std::io::Error::other(
            "extension guard directory is open to group or others",
        ));
    }
    Ok(())
}

/// Deepest directory nesting the guard walks or removes; deeper trees are an error (a real
/// extension directory is two levels deep).
#[cfg(unix)]
const MAX_GUARD_DEPTH: usize = 32;

impl ExtGuard {
    pub(crate) fn create() -> std::io::Result<Self> {
        // Unix: resolve symlinks in TMPDIR. Windows: keep the path as given, because
        // `canonicalize` returns a `\\?\` verbatim path that DuckDB path joins do not handle.
        #[cfg(unix)]
        let parent = crate::paths::canonical(&std::env::temp_dir())?;
        #[cfg(not(unix))]
        let parent = std::env::temp_dir();
        Self::create_in(&parent)
    }

    /// `create` under an explicit parent (tests use their own scratch folder, not `TMPDIR`).
    #[cfg(unix)]
    pub(crate) fn create_in(parent: &Path) -> std::io::Result<Self> {
        Self::create_in_checked(parent, &verify_private)
    }

    #[cfg(not(unix))]
    pub(crate) fn create_in(parent: &Path) -> std::io::Result<Self> {
        Self::create_in_checked(parent)
    }

    /// `create_in` with the ownership check passed in (a test makes it fail, to see the new
    /// directory removed again).
    fn create_in_checked(
        parent: &Path,
        #[cfg(unix)] verify: &dyn Fn(&rustix::fs::Stat) -> std::io::Result<()>,
    ) -> std::io::Result<Self> {
        use std::hash::{BuildHasher, RandomState};
        let random = RandomState::new();
        #[cfg(unix)]
        let parent_fd = rustix::fs::open(
            parent,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::DIRECTORY
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )?;
        for attempt in 0..128u32 {
            let name = format!("kalq-noext-{:016x}", random.hash_one(attempt));
            let path = parent.join(&name);
            #[cfg(unix)]
            {
                use rustix::fs::{fstat, mkdirat, openat, FileType, Mode, OFlags};
                match mkdirat(&parent_fd, name.as_str(), Mode::from_raw_mode(0o700)) {
                    Ok(()) => {}
                    Err(rustix::io::Errno::EXIST) => continue,
                    Err(e) => return Err(e.into()),
                }
                let root = openat(
                    &parent_fd,
                    name.as_str(),
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?;
                let st = fstat(&root)?;
                let euid = rustix::process::geteuid().as_raw();
                let cleanup = |e: std::io::Error| {
                    if st.st_uid == euid
                        && rustix::fs::statat(
                            &parent_fd,
                            name.as_str(),
                            rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
                        )
                        .is_ok_and(|now| cleanup_owned(&st, &now, euid))
                    {
                        let _ = rustix::fs::unlinkat(
                            &parent_fd,
                            name.as_str(),
                            rustix::fs::AtFlags::REMOVEDIR,
                        );
                    }
                    e
                };
                if FileType::from_raw_mode(st.st_mode) != FileType::Directory {
                    return Err(cleanup(std::io::Error::other(
                        "extension guard directory is not a directory",
                    )));
                }
                // Between `mkdirat` and `openat` another user could have swapped in a directory
                // of theirs (a non-sticky shared `TMPDIR`): it must be ours and private.
                verify(&st).map_err(cleanup)?;
                return Ok(Self {
                    path,
                    root,
                    parent: parent_fd,
                    name: name.into(),
                    id: dev_ino(&st),
                });
            }
            #[cfg(not(unix))]
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "cannot create private extension guard directory",
        ))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// A fresh descriptor for the guard directory, derived from the held root descriptor (no
    /// path is resolved).
    #[cfg(unix)]
    fn open_root(&self) -> std::io::Result<std::os::fd::OwnedFd> {
        use rustix::fs::{openat, Mode, OFlags};
        Ok(openat(
            &self.root,
            ".",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?)
    }

    /// Unix: every directory below (and including) the guard becomes 0700 and every file 0600
    /// when `writable`, else 0500 / 0400. Read-only is applied deepest-first, writable
    /// top-down. The walk is file-descriptor based and starts from the descriptor the guard
    /// holds (never from the path), every child is opened relative to its parent's descriptor
    /// with `O_NOFOLLOW`, and the mode is set with `fchmod` on that descriptor and read back with
    /// `fstat`, so a path swapped after the check cannot redirect a chmod. Symlinks and
    /// special files are refused. An error on one entry does not stop the walk: every other
    /// entry is still processed (a failed unlock must not leave sibling trees locked), and the
    /// first error is returned. Other platforms: no-op.
    pub(crate) fn set_writable(&self, writable: bool) -> std::io::Result<()> {
        #[cfg(unix)]
        walk_fd(self.open_root()?, writable, 0)?;
        #[cfg(not(unix))]
        let _ = writable;
        Ok(())
    }
}

/// `fchmod` to `mode` and verify with `fstat`.
#[cfg(unix)]
fn set_mode_fd(fd: &std::os::fd::OwnedFd, mode: u32) -> io::Result<()> {
    use rustix::fs::{fchmod, fstat, Mode};
    fchmod(fd, Mode::from_raw_mode(mode as _))?;
    let got = (fstat(fd)?.st_mode as u32) & 0o777;
    if got != mode {
        return Err(io::Error::other(format!(
            "chmod left mode {got:o}, wanted {mode:o}"
        )));
    }
    Ok(())
}

#[cfg(unix)]
fn walk_fd(dir: std::os::fd::OwnedFd, writable: bool, depth: usize) -> io::Result<()> {
    if depth > MAX_GUARD_DEPTH {
        return Err(io::Error::other("extension directory is nested too deeply"));
    }
    use rustix::fs::{fstat, openat, statat, AtFlags, Dir, FileType, Mode, OFlags};
    let (dmode, fmode) = if writable {
        (0o700, 0o600)
    } else {
        (0o500, 0o400)
    };
    let mut first: Option<io::Error> = None;
    let mut note = |r: io::Result<()>| {
        if let Err(e) = r {
            first.get_or_insert(e);
        }
    };
    if writable {
        note(set_mode_fd(&dir, dmode));
    }
    let mut names = vec![];
    match Dir::read_from(&dir) {
        Ok(entries) => {
            for e in entries {
                match e {
                    Ok(e) if !matches!(e.file_name().to_bytes(), b"." | b"..") => {
                        names.push(e.file_name().to_owned())
                    }
                    Ok(_) => {}
                    Err(e) => note(Err(e.into())),
                }
            }
        }
        Err(e) => note(Err(e.into())),
    }
    for name in names {
        let shown = name.to_string_lossy().into_owned();
        let kind = match statat(&dir, name.as_c_str(), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => FileType::from_raw_mode(st.st_mode),
            Err(e) => {
                note(Err(e.into()));
                continue;
            }
        };
        match kind {
            FileType::Directory => {
                let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
                match openat(&dir, name.as_c_str(), flags, Mode::empty()) {
                    Ok(child) => note(walk_fd(child, writable, depth + 1)),
                    Err(e) => note(Err(e.into())),
                }
            }
            FileType::RegularFile => {
                let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
                match openat(&dir, name.as_c_str(), flags, Mode::empty()) {
                    Ok(child) => {
                        let regular = fstat(&child)
                            .map(|st| FileType::from_raw_mode(st.st_mode) == FileType::RegularFile);
                        match regular {
                            Ok(true) => note(set_mode_fd(&child, fmode)),
                            Ok(false) => note(Err(io::Error::other(format!(
                                "{shown} changed type while being locked"
                            )))),
                            Err(e) => note(Err(e.into())),
                        }
                    }
                    Err(e) => note(Err(e.into())),
                }
            }
            FileType::Symlink => note(Err(io::Error::other(format!(
                "refusing symlink {shown} in the extension directory"
            )))),
            _ => note(Err(io::Error::other(format!(
                "refusing special file {shown} in the extension directory"
            )))),
        }
    }
    if !writable {
        note(set_mode_fd(&dir, dmode));
    }
    first.map_or(Ok(()), Err)
}

/// Delete everything below `dir`, through descriptors only (no path is resolved, nothing is
/// followed). Errors are ignored: this is cleanup.
#[cfg(unix)]
fn remove_children(dir: std::os::fd::OwnedFd, depth: usize) {
    use rustix::fs::{openat, statat, unlinkat, AtFlags, Dir, FileType, Mode, OFlags};
    if depth > MAX_GUARD_DEPTH {
        return;
    }
    let Ok(entries) = Dir::read_from(&dir) else {
        return;
    };
    let names: Vec<_> = entries
        .flatten()
        .map(|e| e.file_name().to_owned())
        .filter(|n| !matches!(n.to_bytes(), b"." | b".."))
        .collect();
    for name in names {
        let is_dir = statat(&dir, name.as_c_str(), AtFlags::SYMLINK_NOFOLLOW)
            .map(|st| FileType::from_raw_mode(st.st_mode) == FileType::Directory)
            .unwrap_or(false);
        if is_dir {
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            if let Ok(child) = openat(&dir, name.as_c_str(), flags, Mode::empty()) {
                remove_children(child, depth + 1);
            }
            let _ = unlinkat(&dir, name.as_c_str(), AtFlags::REMOVEDIR);
        } else {
            let _ = unlinkat(&dir, name.as_c_str(), AtFlags::empty());
        }
    }
}

impl Drop for ExtGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use rustix::fs::{statat, unlinkat, AtFlags, FileType};
            // Make everything deletable again, then remove the tree through the descriptors the
            // guard holds. The root entry itself is removed from the parent descriptor, and only
            // if its name still names the directory this guard made.
            let _ = self.set_writable(true);
            if let Ok(root) = self.open_root() {
                remove_children(root, 0);
            }
            if let Ok(st) = statat(
                &self.parent,
                self.name.as_os_str(),
                AtFlags::SYMLINK_NOFOLLOW,
            ) {
                if FileType::from_raw_mode(st.st_mode) == FileType::Directory
                    && dev_ino(&st) == self.id
                {
                    let _ = unlinkat(&self.parent, self.name.as_os_str(), AtFlags::REMOVEDIR);
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = self.set_writable(true);
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(unix)]
#[cfg(feature = "db-connect")]
struct PrivateCopy(PathBuf);

#[cfg(unix)]
#[cfg(feature = "db-connect")]
impl PrivateCopy {
    fn create() -> io::Result<Self> {
        use std::hash::{BuildHasher, RandomState};
        use std::os::unix::fs::DirBuilderExt;
        let parent = crate::paths::canonical(&std::env::temp_dir())?;
        let random = RandomState::new();
        for attempt in 0..128 {
            let name = format!("kalq-sqlite-{:016x}", random.hash_one(attempt));
            let path = parent.join(name);
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "cannot create private extension directory",
        ))
    }
}

#[cfg(unix)]
#[cfg(feature = "db-connect")]
impl Drop for PrivateCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join(FILENAME));
        let _ = std::fs::remove_dir(&self.0);
    }
}

#[cfg(unix)]
#[cfg(feature = "db-connect")]
fn verified_copy(
    root: &Path,
    version: &str,
    platform: &str,
    hash: &str,
) -> Result<PrivateCopy, String> {
    let source = root.join(version).join(platform).join(FILENAME);
    let mut input = open_source(root, version, platform).map_err(|e| {
        format!(
            "cannot open shipped DuckDB extension '{}': {e}",
            source.display()
        )
    })?;
    let copy = PrivateCopy::create()
        .map_err(|e| format!("cannot create private extension directory: {e}"))?;
    let mut output = File::create_new(copy.0.join(FILENAME))
        .map_err(|e| format!("cannot create private extension copy: {e}"))?;
    let mut digest = Sha256::new();
    let mut size = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = input
            .read(&mut buf)
            .map_err(|e| format!("cannot read shipped DuckDB extension: {e}"))?;
        if n == 0 {
            break;
        }
        size += n;
        if size > 128 * 1024 * 1024 {
            return Err("shipped DuckDB extension exceeds the 128 MiB release limit".into());
        }
        digest.update(&buf[..n]);
        output
            .write_all(&buf[..n])
            .map_err(|e| format!("cannot write private extension copy: {e}"))?;
    }
    let actual = format!("{:x}", digest.finalize());
    if actual != hash {
        return Err(format!("refusing shipped DuckDB extension '{}': sha256 mismatch (expected {hash}, got {actual})", source.display()));
    }
    Ok(copy)
}

#[cfg(feature = "db-connect")]
pub(crate) fn load_sqlite(conn: &Connection, root: Option<&Path>) -> Result<(), String> {
    static MANIFEST: OnceLock<Result<Manifest, String>> = OnceLock::new();
    let manifest = MANIFEST
        .get_or_init(|| Manifest::parse(MANIFEST_JSON))
        .as_ref()
        .map_err(Clone::clone)?;
    load_from_manifest(conn, root, manifest)
}

#[cfg(feature = "db-connect")]
fn load_from_manifest(
    conn: &Connection,
    root: Option<&Path>,
    manifest: &Manifest,
) -> Result<(), String> {
    let scalar = |sql| {
        conn.query_row(sql, [], |r| r.get::<_, String>(0))
            .map_err(|e| format!("failed to query {sql}: {e}"))
    };
    let version = scalar("PRAGMA version")?;
    let platform = scalar("PRAGMA platform")?;
    let hash = manifest.hash(&version, &platform)?;
    #[cfg(unix)]
    {
        let root = match root {
            Some(path) => path.to_owned(),
            None => shipped_root()?,
        };
        let copy = verified_copy(&root, &version, &platform, hash)?;
        let path = copy.0.join(FILENAME);
        let path = path
            .to_str()
            .ok_or("private extension path must be UTF-8")?;
        conn.execute_batch(&format!("LOAD {}", quote_lit(path)))
            .map_err(|e| {
                format!(
                    "cannot load verified SQLite extension: {e} (the private copy is made under \
                     the temporary directory, so it must not be mounted noexec; set TMPDIR to an \
                     executable, user-private directory)"
                )
            })
    }
    #[cfg(not(unix))]
    {
        // A Windows pin also needs private staging with a user-only access control list.
        let _ = (root, hash);
        Err(format!(
            "SQLite import is unavailable on this platform ({platform}, DuckDB {version})"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(feature = "db-connect")]
    fn embedded_manifest_pins_are_well_formed() {
        let manifest = Manifest::parse(MANIFEST_JSON).unwrap();
        assert_eq!(manifest.duckdb_version, "v2.0.1");
        assert_eq!(
            manifest.hash("v2.0.1", "linux_amd64").unwrap(),
            "001fe717c67afba055e49f867a5d3850d3818e29fdf9f11d8992a321cc756054"
        );
        assert!(manifest
            .hash("v2.0.1", "osx_arm64")
            .unwrap_err()
            .contains("SQLite import is unavailable on this platform"));
        assert!(manifest
            .hash("v0.0.0", "linux_amd64")
            .unwrap_err()
            .contains("pins DuckDB"));
        for (field, value) in [
            ("filename", "../other"),
            ("sha256", "INVALID"),
            ("sha256_gz", ""),
            ("platform", "../etc"),
            ("status", "unknown"),
        ] {
            let mut edited: serde_json::Value = serde_json::from_str(MANIFEST_JSON).unwrap();
            edited["platforms"][0][field] = value.into();
            assert!(Manifest::parse(&edited.to_string()).is_err(), "{field}");
        }
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn incompatible_manifest_refuses_the_import_before_file_access() {
        let conn = Connection::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut manifest = Manifest::parse(MANIFEST_JSON).unwrap();
        manifest.duckdb_version = "v0.0.0".into();
        let error = load_from_manifest(&conn, Some(root.path()), &manifest).unwrap_err();
        assert!(error.contains("pins DuckDB v0.0.0"), "{error}");

        let platform: String = conn.query_row("PRAGMA platform", [], |r| r.get(0)).unwrap();
        let mut data: serde_json::Value = serde_json::from_str(MANIFEST_JSON).unwrap();
        data["platforms"] = serde_json::json!([{
            "platform": platform, "status": "unavailable", "reason": "synthetic unavailable entry"
        }]);
        let manifest = Manifest::parse(&data.to_string()).unwrap();
        let error = load_from_manifest(&conn, Some(root.path()), &manifest).unwrap_err();
        assert!(
            error.contains("SQLite import is unavailable on this platform")
                && error.contains(&platform),
            "{error}"
        );
        let registered: i64 = conn
            .query_row(
                "SELECT count(*) FROM duckdb_functions() WHERE function_name='sqlite_scan'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(registered, 0);
    }

    #[cfg(unix)]
    #[test]
    #[cfg(feature = "db-connect")]
    fn private_copy_contains_only_the_bytes_that_were_hashed() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let root = tempfile::tempdir().unwrap();
        let canonical_root = crate::paths::canonical(root.path()).unwrap();
        let dir = canonical_root.join("v1/linux");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILENAME);
        let good_bytes = b"kalq-pin-test";
        let good = format!("{:x}", Sha256::digest(good_bytes));
        std::fs::write(&path, good_bytes).unwrap();
        let copy = verified_copy(&canonical_root, "v1", "linux", &good).unwrap();
        assert_eq!(
            copy.0.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        std::fs::write(&path, b"replacement").unwrap();
        assert_eq!(std::fs::read(copy.0.join(FILENAME)).unwrap(), good_bytes);
        let private = copy.0.clone();
        drop(copy);
        assert!(!private.exists());

        std::fs::write(&path, good_bytes).unwrap();
        let bad = "0".repeat(64);
        let err = verified_copy(&canonical_root, "v1", "linux", &bad)
            .err()
            .unwrap();
        assert!(
            err.contains("sha256 mismatch") && err.contains(&bad) && err.contains(&good),
            "{err}"
        );

        let target = dir.join("original");
        std::fs::rename(&path, &target).unwrap();
        symlink(&target, path).unwrap();
        let err = verified_copy(&canonical_root, "v1", "linux", &bad)
            .err()
            .unwrap();
        assert!(
            err.contains("cannot open shipped") && !err.contains(&good),
            "{err}"
        );
    }

    #[cfg(unix)]
    fn mode(p: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    #[test]
    fn guard_locks_and_unlocks_every_entry_and_reads_the_mode_back() {
        let scratch = tempfile::tempdir().unwrap();
        let g = ExtGuard::create_in(scratch.path()).unwrap();
        let sub = g.path().join("v/plat");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("x.duckdb_extension"), b"x").unwrap();
        g.set_writable(false).unwrap();
        assert_eq!(mode(g.path()), 0o500);
        assert_eq!(mode(&sub), 0o500);
        assert_eq!(mode(&sub.join("x.duckdb_extension")), 0o400);
        g.set_writable(true).unwrap();
        assert_eq!(mode(g.path()), 0o700);
        assert_eq!(mode(&sub.join("x.duckdb_extension")), 0o600);
    }

    /// The guard works from the descriptors it opened at creation. A symlink swapped in at the
    /// guard path, or at an ancestor of it, after creation redirects nothing: the walk still
    /// locks the directory it made, the link's target is never chmod-ed, and `Drop` deletes none
    /// of the target's contents.
    #[cfg(unix)]
    #[test]
    fn guard_works_from_its_descriptors_when_the_path_is_swapped() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let scratch = tempfile::tempdir().unwrap();
        // A victim directory with a lookalike child and a file in it.
        let victim_parent = scratch.path().join("victim");
        std::fs::create_dir(&victim_parent).unwrap();
        let sub = scratch.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let g = ExtGuard::create_in(&sub).unwrap();
        let name = g.path().file_name().unwrap().to_owned();
        let lookalike = victim_parent.join(&name);
        std::fs::create_dir(&lookalike).unwrap();
        std::fs::write(lookalike.join("keep"), b"k").unwrap();
        std::fs::set_permissions(&lookalike, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(
            lookalike.join("keep"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        // Swap the ANCESTOR for a link to the victim's parent, so the old path now resolves to
        // the lookalike. The real guard directory is moved aside.
        let moved = scratch.path().join("moved");
        std::fs::rename(&sub, &moved).unwrap();
        symlink(&victim_parent, &sub).unwrap();
        assert_eq!(std::fs::read(g.path().join("keep")).unwrap(), b"k");
        for writable in [false, true] {
            g.set_writable(writable).unwrap();
        }
        g.set_writable(false).unwrap();
        // The real directory (now under `moved`) was locked; the lookalike was never touched.
        assert_eq!(mode(&moved.join(&name)), 0o500);
        assert_eq!(mode(&lookalike), 0o755);
        assert_eq!(mode(&lookalike.join("keep")), 0o644);
        drop(g);
        assert!(
            !moved.join(&name).exists(),
            "the guard removed its own tree"
        );
        assert!(
            lookalike.join("keep").exists(),
            "the victim's files are intact"
        );
        assert_eq!(mode(&lookalike), 0o755);
    }

    /// If the guard's own name was replaced by a link (same parent), `Drop` still deletes the
    /// tree it made and leaves the link and its target alone.
    #[cfg(unix)]
    #[test]
    fn guard_drop_leaves_a_swapped_in_link_alone() {
        use std::os::unix::fs::symlink;
        let scratch = tempfile::tempdir().unwrap();
        let victim = scratch.path().join("victim");
        std::fs::create_dir(&victim).unwrap();
        std::fs::write(victim.join("keep"), b"k").unwrap();
        let g = ExtGuard::create_in(scratch.path()).unwrap();
        std::fs::write(g.path().join("mine"), b"m").unwrap();
        let path = g.path().to_path_buf();
        let moved = scratch.path().join("moved");
        std::fs::rename(&path, &moved).unwrap();
        symlink(&victim, &path).unwrap();
        drop(g);
        assert!(victim.join("keep").exists());
        assert!(!moved.join("mine").exists(), "its own contents are removed");
        assert!(path.symlink_metadata().is_ok(), "the link is not deleted");
    }

    /// A different (empty) directory swapped in under the guard's name is not the guard's own
    /// directory (its device and inode differ), so `Drop` must not remove it.
    #[cfg(unix)]
    #[test]
    fn guard_drop_leaves_a_swapped_in_directory_alone() {
        let scratch = tempfile::tempdir().unwrap();
        let g = ExtGuard::create_in(scratch.path()).unwrap();
        std::fs::write(g.path().join("mine"), b"m").unwrap();
        let path = g.path().to_path_buf();
        let moved = scratch.path().join("moved");
        std::fs::rename(&path, &moved).unwrap();
        std::fs::create_dir(&path).unwrap();
        drop(g);
        assert!(!moved.join("mine").exists(), "its own contents are removed");
        assert!(
            path.is_dir(),
            "the stranger's empty directory is not removed"
        );
    }

    /// Nesting beyond the cap is an error, not an unbounded descriptor chain.
    /// The directory must be ours and private: another owner, or a group/other bit, is refused.
    #[cfg(unix)]
    #[test]
    fn guard_verifies_owner_and_mode() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().join("d");
        std::fs::create_dir(&dir).unwrap();
        let stat = |p: &Path| rustix::fs::stat(p).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let st = stat(&dir);
        let me = st.st_uid;
        assert!(verify_private_as(&st, me).is_ok());
        let other = verify_private_as(&st, me.wrapping_add(1)).unwrap_err();
        assert!(other.to_string().contains("another user"), "{other}");
        for mode in [0o755, 0o770, 0o707, 0o701] {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
            let e = verify_private_as(&stat(&dir), me).unwrap_err();
            assert!(e.to_string().contains("group or others"), "{mode:o} {e}");
        }
        // The real check reads the effective user itself.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(verify_private(&stat(&dir)).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn guard_cleanup_requires_owner() {
        let scratch = tempfile::tempdir().unwrap();
        let st = rustix::fs::stat(scratch.path()).unwrap();
        assert!(cleanup_owned(&st, &st, st.st_uid));
        assert!(!cleanup_owned(&st, &st, st.st_uid.wrapping_add(1)));
    }

    #[cfg(unix)]
    #[test]
    fn guard_failed_create_preserves_replacement() {
        let scratch = tempfile::tempdir().unwrap();
        let result = ExtGuard::create_in_checked(scratch.path(), &|_| {
            let original = std::fs::read_dir(scratch.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            std::fs::rename(&original, scratch.path().join("saved")).unwrap();
            std::fs::create_dir(&original).unwrap();
            Err(std::io::Error::other("replacement"))
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 2);
    }

    /// A failed check leaves nothing behind: the new directory is removed again.
    #[cfg(unix)]
    #[test]
    fn guard_failed_create_removes_its_directory() {
        let scratch = tempfile::tempdir().unwrap();
        let err = match ExtGuard::create_in_checked(scratch.path(), &|_| {
            Err(std::io::Error::other("refused"))
        }) {
            Err(e) => e,
            Ok(_) => panic!("created despite a failed check"),
        };
        assert!(err.to_string().contains("refused"));
        assert_eq!(
            std::fs::read_dir(scratch.path()).unwrap().count(),
            0,
            "the half-made directory was left behind"
        );
        // And a passing check keeps the directory.
        let g = ExtGuard::create_in_checked(scratch.path(), &verify_private).unwrap();
        assert!(g.path().is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn guard_walk_has_a_depth_cap() {
        let scratch = tempfile::tempdir().unwrap();
        let g = ExtGuard::create_in(scratch.path()).unwrap();
        let mut deep = g.path().to_path_buf();
        for _ in 0..40 {
            deep.push("d");
        }
        std::fs::create_dir_all(&deep).unwrap();
        assert!(g.set_writable(false).is_err());
        assert!(g.set_writable(true).is_err());
    }

    /// One bad entry (a symlink) does not stop the others from being locked or unlocked, so a
    /// failed unlock in `Drop` cannot leave sibling trees read-only.
    #[cfg(unix)]
    #[test]
    fn guard_keeps_going_past_a_bad_entry_in_both_directions() {
        use std::os::unix::fs::symlink;
        let scratch = tempfile::tempdir().unwrap();
        let g = ExtGuard::create_in(scratch.path()).unwrap();
        for d in ["a", "b", "c"] {
            std::fs::create_dir(g.path().join(d)).unwrap();
            std::fs::write(g.path().join(d).join("f"), b"x").unwrap();
        }
        symlink("/nonexistent", g.path().join("b").join("link")).unwrap();
        assert!(g.set_writable(false).is_err());
        for d in ["a", "b", "c"] {
            assert_eq!(mode(&g.path().join(d).join("f")), 0o400, "lock {d}");
        }
        assert!(g.set_writable(true).is_err());
        for d in ["a", "b", "c"] {
            assert_eq!(mode(&g.path().join(d)), 0o700, "unlock dir {d}");
            assert_eq!(mode(&g.path().join(d).join("f")), 0o600, "unlock file {d}");
        }
        std::fs::remove_file(g.path().join("b").join("link")).unwrap();
    }

    /// Dropping a locked guard removes the whole tree, locked subtrees included.
    #[cfg(unix)]
    #[test]
    fn guard_drop_removes_a_locked_tree() {
        let scratch = tempfile::tempdir().unwrap();
        let g = ExtGuard::create_in(scratch.path()).unwrap();
        let root = g.path().to_path_buf();
        std::fs::create_dir_all(root.join("v/p")).unwrap();
        std::fs::write(root.join("v/p/e"), b"e").unwrap();
        g.set_writable(false).unwrap();
        drop(g);
        assert!(!root.exists());
    }
}
