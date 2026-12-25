//! Field kinds for the chart builder: what each column of a source *is* (number, category, time,
//! boolean, country, latitude, longitude, free text) and whether it is a measure or a dimension.
//!
//! One DuckDB statement over a reservoir sample computes every column's stats; Rust only
//! classifies the aggregates (and matches at most 200 distinct text values against the country
//! table).

use super::{validate_read_only_sql, Ctx};
use crate::error::Result;
use kalq_engine::quote_ident;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Rows sampled for detection.
const SAMPLE_ROWS: usize = 50_000;
/// Distinct text values matched against the country table.
const COUNTRY_SAMPLE: usize = 200;
const SEP: char = '\u{1e}';

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FieldKindsArgs {
    pub table: Option<String>,
    pub sql: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FieldKind {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    /// number | category | time | boolean | country | latitude | longitude | text
    pub kind: &'static str,
    /// measure | dimension
    pub role: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum Base {
    Number { integer: bool },
    Time,
    Boolean,
    Text,
    Other,
}

fn base_of(ty: &str) -> Base {
    let t = ty.to_ascii_uppercase();
    let t = t.trim();
    if t == "BOOLEAN" {
        return Base::Boolean;
    }
    if t.starts_with("DATE") || t.starts_with("TIMESTAMP") || t.starts_with("TIME") {
        return Base::Time;
    }
    const INTS: [&str; 10] = [
        "TINYINT",
        "SMALLINT",
        "INTEGER",
        "BIGINT",
        "HUGEINT",
        "UTINYINT",
        "USMALLINT",
        "UINTEGER",
        "UBIGINT",
        "UHUGEINT",
    ];
    if INTS.contains(&t) {
        return Base::Number { integer: true };
    }
    if t == "FLOAT" || t == "DOUBLE" || t == "REAL" || t.starts_with("DECIMAL") {
        return Base::Number { integer: false };
    }
    if t == "VARCHAR" || t.starts_with("VARCHAR") || t == "TEXT" || t.starts_with("ENUM") {
        return Base::Text;
    }
    Base::Other
}

const COUNTRY_NAMES: [&str; 6] = [
    "country",
    "country_name",
    "iso3",
    "iso_a3",
    "iso_code",
    "nation",
];
const LAT_NAMES: [&str; 2] = ["lat", "latitude"];
const LON_NAMES: [&str; 4] = ["lon", "lng", "long", "longitude"];

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Classify every column of a table or read-only query.
pub fn field_kinds(ctx: &Ctx, a: &FieldKindsArgs, validate: bool) -> Result<Vec<FieldKind>> {
    let inner = ctx.source_sql(a.table.as_deref(), a.sql.as_deref())?;
    let checked = validate || ctx.read_only;
    if checked {
        validate_read_only_sql(&ctx.engine, &inner)?;
    }
    let describe = format!("DESCRIBE SELECT * FROM ({inner}\n) AS __kalq_src");
    let desc = if checked {
        ctx.engine.query_checked(&describe)?
    } else {
        ctx.engine.query(&describe)?
    };
    let cols: Vec<(String, String)> = desc
        .rows
        .iter()
        .filter_map(|r| {
            Some((
                r.first()?.as_str()?.to_string(),
                r.get(1)?.as_str()?.to_string(),
            ))
        })
        .collect();
    if cols.is_empty() {
        return Ok(vec![]);
    }
    // One pass over a sample: per column [non-null, approx distinct, avg length | min, max, distinct sample].
    let mut select = vec!["COUNT(*)".to_string()];
    let mut offsets = Vec::with_capacity(cols.len());
    for (name, ty) in &cols {
        let c = quote_ident(name);
        offsets.push(select.len());
        select.push(format!("COUNT({c})"));
        select.push(format!("approx_count_distinct({c})"));
        match base_of(ty) {
            Base::Number { .. } => {
                select.push(format!("MIN({c})::DOUBLE"));
                select.push(format!("MAX({c})::DOUBLE"));
                select.push("NULL".into());
            }
            Base::Text => {
                select.push(format!("AVG(length({c}::VARCHAR))::DOUBLE"));
                select.push("NULL".into());
                select.push(format!(
                    "(SELECT string_agg(v, chr(30)) FROM (SELECT DISTINCT {c}::VARCHAR AS v FROM __kalq_fk WHERE {c} IS NOT NULL LIMIT {COUNTRY_SAMPLE}) AS __d)"
                ));
            }
            _ => select.extend(["NULL".to_string(), "NULL".into(), "NULL".into()]),
        }
    }
    let sql = format!(
        "WITH __kalq_fk AS (SELECT * FROM ({inner}\n) AS __kalq_src USING SAMPLE reservoir({SAMPLE_ROWS} ROWS) REPEATABLE (42)) SELECT {} FROM __kalq_fk",
        select.join(", ")
    );
    let stats = ctx.engine.query(&sql)?;
    let row = stats.rows.first().cloned().unwrap_or_default();
    let rows_total = num(row.first()).unwrap_or(0.0);
    let mut out = Vec::with_capacity(cols.len());
    for ((name, ty), off) in cols.into_iter().zip(offsets) {
        let get = |i: usize| row.get(off + i);
        let nonnull = num(get(0)).unwrap_or(0.0);
        let distinct = num(get(1)).unwrap_or(0.0);
        let lname = name.trim().to_ascii_lowercase();
        let kind: &'static str = match base_of(&ty) {
            Base::Boolean => "boolean",
            Base::Time => "time",
            Base::Number { integer } => {
                let (min, max) = (num(get(2)), num(get(3)));
                let within =
                    |lo: f64, hi: f64| min.is_none_or(|m| m >= lo) && max.is_none_or(|m| m <= hi);
                if LAT_NAMES.contains(&lname.as_str()) && within(-90.0, 90.0) {
                    "latitude"
                } else if LON_NAMES.contains(&lname.as_str()) && within(-180.0, 360.0) {
                    "longitude"
                } else if integer
                    && (lname == "year" || lname == "yr")
                    && min.is_some()
                    && within(1000.0, 2200.0)
                {
                    "time"
                } else {
                    "number"
                }
            }
            Base::Text => {
                let avg_len = num(get(2)).unwrap_or(0.0);
                let sample: Vec<&str> = get(4)
                    .and_then(Value::as_str)
                    .map(|s| s.split(SEP).filter(|v| !v.trim().is_empty()).collect())
                    .unwrap_or_default();
                let matched = sample
                    .iter()
                    .filter(|v| kalq_viz::geo::country_iso3(v).is_some())
                    .count();
                let country_values =
                    !sample.is_empty() && matched as f64 >= 0.7 * sample.len() as f64;
                if COUNTRY_NAMES.contains(&lname.as_str()) || country_values {
                    "country"
                } else if avg_len > 40.0
                    || (avg_len > 20.0 && nonnull > 0.0 && distinct > 0.5 * rows_total.max(1.0))
                {
                    "text"
                } else {
                    "category"
                }
            }
            Base::Other => "category",
        };
        out.push(FieldKind {
            name,
            ty,
            kind,
            role: if kind == "number" {
                "measure"
            } else {
                "dimension"
            },
        });
    }
    Ok(out)
}
