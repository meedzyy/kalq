//! Typed operations on remote sources (a URL, or a Postgres/MySQL server).
//!
//! The network engine keeps DuckDB's external access on, so it cannot also refuse
//! `INSTALL x FROM 'https://...'`; it is safe only because it runs engine-generated SQL and
//! nothing else. That is made structural here: **no function, type or closure outside this crate
//! returns or lends a network-enabled `Engine`, `Conn` or `ConnRef`.** Each operation below
//! opens the network engine inside this crate, runs fixed engine-owned SQL for one validated
//! [`RemoteTable`], and drops the engine before it returns. What comes back is plain data
//! (`TableDef`, `TableInfo`, query results).
//!
//! A [`RemoteTable`] is built only by [`RemoteTable::parse`], which accepts a real
//! `http://`, `https://` or `s3://` URL (scheme compared case-insensitively; no `file:`, no empty
//! text, no local path) or a Postgres/MySQL connection string, and refuses SQLite, Arrow IPC and
//! everything else that would be read by a file opener of Kalq's own instead of by DuckDB's
//! (disabled) local file system.
//!
//! ```compile_fail,E0451
//! // No struct literal: the field is private.
//! let _ = kalq_engine::remote::RemoteTable { table: unreachable!() };
//! ```
//!
//! ```compile_fail,E0277
//! // No `Default`: a `RemoteTable` is made by the parser only.
//! let _ = <kalq_engine::remote::RemoteTable as Default>::default();
//! ```
//!
//! ```compile_fail,E0599
//! // No network-engine constructor survives in the public API.
//! let _ = kalq_engine::Engine::open_network_inspection(&["httpfs"]);
//! ```
//!
//! ```compile_fail,E0624
//! // The crate-private constructor behind it is not visible.
//! let _ = kalq_engine::Engine::open_network(&["httpfs"]);
//! ```
//!
//! ```compile_fail,E0624
//! // Neither is the shared constructor of every inspection engine.
//! let _ = kalq_engine::Engine::inspection(&[], &[], true, &Default::default());
//! ```
//!
//! ```compile_fail,E0433
//! // `kalq_engine` does not re-export the DuckDB `Connection` type.
//! let _ = kalq_engine::Connection::open_in_memory();
//! ```
//!
//! Twin of the block above: the parser, the one way in, is public and compiles.
//!
//! ```
//! fn parse(t: &kalq_core::TableDef) -> kalq_engine::Result<kalq_engine::remote::RemoteTable> {
//!     kalq_engine::remote::RemoteTable::parse(t)
//! }
//! ```

use crate::dates::DateColumn;
use crate::register::is_url;
use crate::{quote_ident, Engine, QueryResult, TableInfo};
use kalq_core::{Error, Format, Project, Result, TableDef};
use serde_json::Value;

/// A table definition that reads a remote source and passed the network policy.
#[derive(Debug)]
pub struct RemoteTable {
    table: TableDef,
}

/// Whether `t` reads a remote source (a URL, or a Postgres/MySQL server), so that it must go
/// through [`RemoteTable::parse`] and never through a local engine.
pub fn is_remote(t: &TableDef) -> bool {
    matches!(t.format, Format::Postgres | Format::Mysql)
        || t.source.url.is_some()
        || t.source.path.as_deref().is_some_and(is_url)
}

/// Keys a Postgres connection string may carry. Everything else is refused, so no key can name
/// a file (`sslcert`, `sslkey`, `sslrootcert`, `sslcrl`, `passfile`, `service`, `servicefile`),
/// a socket, or `options` (which can carry server settings).
#[cfg(feature = "db-connect")]
mod dsn {
    use super::*;
    const PG_KEYS: &[&str] = &[
        "host",
        "hostaddr",
        "port",
        "dbname",
        "user",
        "password",
        "sslmode",
        "connect_timeout",
    ];
    /// The same for a MySQL connection string. `socket` and the option-file keys are not here.
    const MYSQL_KEYS: &[&str] = &[
        "host", "port", "database", "db", "user", "passwd", "password",
    ];
    /// `sslmode` values libpq defines (`verify-ca` and `verify-full` look for a root certificate
    /// libpq itself locates, but name no file in the string).
    const SSLMODES: &[&str] = &[
        "disable",
        "allow",
        "prefer",
        "require",
        "verify-ca",
        "verify-full",
    ];

    /// A host list element: a DNS name or IPv4 address, or a bracketed IPv6 address. Never empty,
    /// never a path (`/var/run/postgresql` is a Unix socket directory for libpq, and a `%2F`
    /// escape would decode to one), never `localhost` for MySQL (libmysqlclient maps it to a Unix
    /// socket).
    fn host_ok(h: &str, format: Format) -> bool {
        let bare = h.strip_prefix('[').and_then(|r| r.strip_suffix(']'));
        let ok = match bare {
            Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(),
            None => {
                h.bytes().any(|b| b.is_ascii_alphanumeric())
                    && !h.starts_with('.')
                    && h.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            }
        };
        ok && !(format == Format::Mysql && h.eq_ignore_ascii_case("localhost"))
    }

    fn port_ok(p: &str) -> bool {
        p.len() <= 5
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u16>().is_ok_and(|n| n > 0)
    }

    fn value_ok(v: &str) -> bool {
        !v.is_empty() && v.chars().all(|c| c.is_ascii_graphic()) && !v.contains(['\'', '"', '\\'])
    }

    // Percent escapes are decoded once, as by the client, and must remain safe userinfo.
    fn userinfo_ok(user: &str) -> bool {
        let mut bytes = user.bytes();
        while let Some(b) = bytes.next() {
            let decoded = if b == b'%' {
                let Some(a) = bytes.next().and_then(|c| (c as char).to_digit(16)) else {
                    return false;
                };
                let Some(b) = bytes.next().and_then(|c| (c as char).to_digit(16)) else {
                    return false;
                };
                (a * 16 + b) as u8
            } else {
                b
            };
            if !decoded.is_ascii_graphic()
                || matches!(decoded, b'/' | b'\\' | b'\'' | b'"')
                || b == b'@'
            {
                return false;
            }
        }
        true
    }

    /// Check one `key=value` pair of a connection string.
    fn pair_ok(key: &str, value: &str, format: Format) -> bool {
        let keys = if format == Format::Postgres {
            PG_KEYS
        } else {
            MYSQL_KEYS
        };
        if !keys.contains(&key) {
            return false;
        }
        match key {
            "hostaddr" => value
                .split(',')
                .all(|h| h.parse::<std::net::IpAddr>().is_ok()),
            "host" => value.split(',').all(|h| host_ok(h, format)),
            "port" => value.split(',').all(port_ok),
            "connect_timeout" => {
                !value.is_empty() && value.len() <= 6 && value.bytes().all(|b| b.is_ascii_digit())
            }
            "sslmode" => SSLMODES.contains(&value),
            // libpq treats a database name that contains `=` or looks like a URI as a nested
            // connection string.
            "dbname" | "database" | "db" => {
                value_ok(value) && !value.contains(['=', '%']) && !value.contains("://")
            }
            _ => value_ok(value),
        }
    }

    /// A strict connection string for `format`: a `postgres://` or `postgresql://` (Postgres) or
    /// `mysql://` (MySQL) URI, or space-separated `key=value` pairs. Returns it trimmed and, for a
    /// URI, with the scheme in lower case; `None` refuses it.
    ///
    /// The Postgres and MySQL scanners call `libpq` / `libmysqlclient`, outside DuckDB's file
    /// system, so the string itself must not name a local file or socket: every key is checked
    /// against an allowlist (no `sslcert`, `sslkey`, `sslrootcert`, `passfile`, `service`,
    /// `socket`, `options`, ...), the host is required and must be a network host (never a path,
    /// never empty), and control characters, quotes, backslashes and unknown keys are refused.
    pub(crate) fn checked_dsn(db: &str, format: Format) -> Option<String> {
        let d = db.trim();
        if d.is_empty() || d.len() > 2048 || d.chars().any(|c| c.is_control()) {
            return None;
        }
        let schemes: &[&str] = match format {
            Format::Postgres => &["postgres", "postgresql"],
            Format::Mysql => &["mysql"],
            _ => return None,
        };
        if let Some(at) = d.find("://") {
            let scheme = d[..at].to_ascii_lowercase();
            if !schemes.contains(&scheme.as_str()) {
                return None;
            }
            let rest = &d[at + 3..];
            if rest.contains(['#', ' ', '\\', '\'', '"']) {
                return None;
            }
            let (before_query, query) = match rest.split_once('?') {
                Some((a, q)) => (a, Some(q)),
                None => (rest, None),
            };
            let (authority, path) = match before_query.split_once('/') {
                Some((a, p)) => (a, Some(p)),
                None => (before_query, None),
            };
            // `user:password@` may hold anything but `/ ? #` (already split off or refused).
            let hosts = match authority.split_once('@') {
                Some((user, hosts)) => {
                    if hosts.contains('@') || !userinfo_ok(user) {
                        return None;
                    }
                    hosts
                }
                None => authority,
            };
            if hosts.is_empty() {
                return None;
            }
            for h in hosts.split(',') {
                let (host, port) = if h.starts_with('[') {
                    match h.split_once("]:") {
                        Some((a, p)) => (format!("{a}]"), Some(p)),
                        None => (h.to_owned(), None),
                    }
                } else {
                    match h.rsplit_once(':') {
                        Some((a, p)) => (a.to_owned(), Some(p)),
                        None => (h.to_owned(), None),
                    }
                };
                if !host_ok(&host, format) || port.is_some_and(|p| !port_ok(p)) {
                    return None;
                }
            }
            // The path is the database name: plain characters only (no `%` escapes, which libpq
            // would decode, and no `=` or `://`, which libpq reads as a nested connection string).
            if path.is_some_and(|p| {
                !p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            }) {
                return None;
            }
            if let Some(q) = query {
                let mut seen = Vec::new();
                for pair in q.split('&') {
                    let (k, v) = pair.split_once('=')?;
                    // `host` / `hostaddr` in a query would override the authority (and may be a
                    // socket path): the host belongs in the authority.
                    if k == "host"
                        || k == "hostaddr"
                        || seen.contains(&k)
                        || !pair_ok(k, v, format)
                        || (matches!(k, "user" | "password" | "passwd") && !userinfo_ok(v))
                    {
                        return None;
                    }
                    seen.push(k);
                }
            }
            return Some(format!("{scheme}://{}", &d[at + 3..]));
        }
        // `key=value key=value`
        let mut seen: Vec<&str> = Vec::new();
        for pair in d.split(' ').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=')?;
            if seen.contains(&k) || !pair_ok(k, v, format) {
                return None;
            }
            seen.push(k);
        }
        // No host would mean the default Unix socket.
        if !seen.iter().any(|k| *k == "host" || *k == "hostaddr") {
            return None;
        }
        Some(d.to_owned())
    }
}
#[cfg(feature = "db-connect")]
pub(crate) use dsn::checked_dsn;

/// The URL with its scheme in lower case (`HTTPS://x` is `https://x`), so DuckDB routes it to
/// `httpfs`.
pub(crate) fn normalised(url: &str) -> String {
    match url.find("://") {
        Some(at) => format!("{}{}", url[..at].to_ascii_lowercase(), &url[at..]),
        None => url.to_owned(),
    }
}

impl RemoteTable {
    /// The network policy. `t` must read a URL (`http://`, `https://`, `s3://`, scheme
    /// case-insensitive) or a Postgres/MySQL server (`source.db` a connection string); anything
    /// else is refused: a local path, `file:`, an empty URL, a SQLite file (whose scanner opens
    /// files itself, outside the file system the network engine disables), and Arrow IPC (read by
    /// Kalq's own file opener).
    pub fn parse(t: &TableDef) -> Result<RemoteTable> {
        crate::refuse_database(t)?;
        let refuse = |why: &str| {
            Err(Error::Invalid(format!(
                "table '{}': {why}; network access is refused",
                t.name
            )))
        };
        let mut table = t.clone();
        match t.format {
            #[cfg(not(feature = "db-connect"))]
            Format::Postgres | Format::Mysql => return Err(Error::DatabaseUnavailable),
            Format::Sqlite => {
                return refuse(
                    "a SQLite table, even with a URL source, is read by a scanner that opens files itself",
                )
            }
            Format::Arrow => return refuse("Arrow IPC is read from a local file, never a URL"),
            #[cfg(feature = "db-connect")]
            Format::Postgres | Format::Mysql => {
                if t.source.url.is_some() || t.source.path.is_some() {
                    return refuse("a database table takes source.db only");
                }
                match t.source.db.as_deref().and_then(|db| checked_dsn(db, t.format)) {
                    Some(dsn) => table.source.db = Some(dsn),
                    None => {
                        return refuse(
                            "source.db is not a plain network connection string (a host is required; file, socket and option keys are refused)",
                        )
                    }
                }
            }
            _ => {
                // `source.url` wins over `source.path`, exactly as the registration reads them.
                // Only the winning field survives: the other source fields are cleared, so no
                // consumer can read a local `path` or `db` from a remote table.
                match (&t.source.url, &t.source.path) {
                    (Some(u), _) if is_url(u) => {
                        table.source.url = Some(normalised(u));
                        table.source.path = None;
                    }
                    (Some(_), _) => return refuse("source.url is not an http, https or s3 URL"),
                    (None, Some(p)) if is_url(p) => {
                        table.source.path = Some(normalised(p));
                    }
                    _ => return refuse("the source is not an http, https or s3 URL"),
                }
                table.source.db = None;
            }
        }
        Ok(RemoteTable { table })
    }

    /// The validated definition (scheme normalised to lower case).
    pub fn table(&self) -> &TableDef {
        &self.table
    }

    /// Extensions the network engine loads for this table.
    fn extensions(&self) -> Vec<&'static str> {
        match self.table.format {
            #[cfg(feature = "db-connect")]
            Format::Postgres => vec!["postgres"],
            #[cfg(feature = "db-connect")]
            Format::Mysql => vec!["mysql"],
            Format::Xlsx => vec!["httpfs", "excel"],
            _ => vec!["httpfs"],
        }
    }
}

/// What an import learns about a table: the definition to keep (with CSV type overrides),
/// its shape, converted date columns and warnings.
#[derive(Debug)]
pub struct ImportInspection {
    /// The definition that was registered: `options` gain `types` (and `types_checked`) when the
    /// CSV type check ran.
    pub def: TableDef,
    pub info: TableInfo,
    pub dates: Vec<DateColumn>,
    pub warnings: Vec<String>,
    /// Whether the whole-file CSV type check ran (so `def.options` changed).
    pub types_checked: bool,
}

/// The rows of a remote table, with the `DESCRIBE` of its columns.
#[derive(Debug)]
pub struct RemoteRead {
    pub describe: QueryResult,
    pub data: QueryResult,
}

/// Register `table`, check CSV types, and describe it, on a network engine that is dropped before
/// this returns. Engine-generated SQL only.
pub fn inspect_import(project: &Project, table: &RemoteTable) -> Result<ImportInspection> {
    let engine = Engine::open_network(&table.extensions())?;
    engine.inspect_import(project, &table.table)
}

/// Read every row of `table` (and its column types) on a network engine that is dropped before
/// this returns. Engine-generated SQL only.
pub fn read_table(project: &Project, table: &RemoteTable) -> Result<RemoteRead> {
    let t = &table.table;
    let engine = Engine::open_network(&table.extensions())?;
    engine.register_table(project, t)?;
    let relation = format!(
        "{}.{}",
        quote_ident(t.schema.as_deref().unwrap_or("main")),
        quote_ident(&t.name)
    );
    let sql = format!("SELECT * FROM {relation}");
    Ok(RemoteRead {
        describe: engine.query(&format!("DESCRIBE {sql}"))?,
        data: engine.query(&sql)?,
    })
}

impl Engine {
    /// The import inspection of one table on this engine: the whole-file CSV type check (when
    /// the table does not fix its types), registration, and a description. Used for a staged
    /// local file on an inspection engine, and by [`inspect_import`] on the network engine.
    pub fn inspect_import(&self, project: &Project, def: &TableDef) -> Result<ImportInspection> {
        crate::refuse_database(def)?;
        let mut def = def.clone();
        let mut warnings = Vec::new();
        let mut types_checked = false;
        if matches!(def.format, Format::Csv | Format::Tsv)
            && !def.options.contains_key("types")
            && !def.options.contains_key("columns")
            && def.options.get("all_varchar") != Some(&Value::Bool(true))
        {
            let (overrides, csv_warns) = self.validate_csv_types(project, &def)?;
            warnings.extend(csv_warns);
            if !overrides.is_empty() {
                let types: serde_json::Map<String, Value> = overrides
                    .into_iter()
                    .map(|(k, v)| (k, Value::String(v)))
                    .collect();
                def.options.insert("types".into(), Value::Object(types));
            }
            def.options
                .insert("types_checked".into(), Value::Bool(true));
            types_checked = true;
        }
        self.register_table(project, &def)?;
        let info = self.describe_in(def.schema.as_deref(), &def.name)?;
        warnings.extend(self.take_warnings());
        let dates = self.date_columns(def.schema.as_deref(), &def.name);
        Ok(ImportInspection {
            def,
            info,
            dates,
            warnings,
            types_checked,
        })
    }
}
