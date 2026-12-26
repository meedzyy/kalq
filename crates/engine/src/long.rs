//! Whole numbers too long for a 64-bit integer or a DOUBLE: parcels, invoices, meters, cards.
//!
//! Parquet has no 128-bit integer, and DuckDB writes HUGEINT there as DOUBLE: two different
//! 20-digit numbers become the same one. A DOUBLE holds whole numbers up to 2^53 exactly.
use crate::{quote_ident, quote_lit, Engine, Result};

/// From here on not every whole number has a DOUBLE of its own (2^53).
const EXACT: &str = "9007199254740992";

impl Engine {
    /// `select`, ready for `COPY … (FORMAT parquet)` without losing a digit: 128-bit columns
    /// become DECIMAL(38,0), or text when one of their values has 39 digits.
    pub fn exact_for_parquet(&self, select: &str) -> String {
        // What cannot be described is left alone: the COPY itself reports the fault.
        // Two equal headings: DuckDB renames the second one in the subquery, so ask for those names.
        let Ok(cols) = self.query(&format!("DESCRIBE SELECT * FROM ({select})")) else {
            return select.to_owned();
        };
        let long: Vec<String> = cols
            .rows
            .iter()
            .filter(|r| matches!(r[1].as_str(), Some("HUGEINT" | "UHUGEINT")))
            .filter_map(|r| r[0].as_str().map(quote_ident))
            .collect();
        if long.is_empty() {
            return select.to_owned();
        }
        let checks: Vec<String> = long
            .iter()
            .map(|c| {
                format!("COUNT(*) FILTER (WHERE {c} IS NOT NULL AND TRY_CAST({c} AS DECIMAL(38,0)) IS NULL)")
            })
            .collect();
        let over = self
            .query(&format!("SELECT {} FROM ({select})", checks.join(", ")))
            .ok()
            .and_then(|r| r.rows.into_iter().next())
            .unwrap_or_default();
        let casts: Vec<String> = long
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let fits = over.get(i).and_then(|v| v.as_u64()).unwrap_or(0) == 0;
                let ty = if fits { "DECIMAL(38,0)" } else { "VARCHAR" };
                format!("CAST({c} AS {ty}) AS {c}")
            })
            .collect();
        format!("SELECT * REPLACE ({}) FROM ({select})", casts.join(", "))
    }

    /// DOUBLE columns of `from` holding whole numbers of 2^53 and more, `upto` a limit.
    pub(crate) fn long_doubles(&self, from: &str, upto: &str) -> Result<Vec<String>> {
        let cols: Vec<String> = self
            .query(&format!("DESCRIBE SELECT * FROM {from}"))?
            .rows
            .iter()
            .filter(|r| r[1].as_str() == Some("DOUBLE"))
            .filter_map(|r| r[0].as_str().map(str::to_owned))
            .collect();
        if cols.is_empty() {
            return Ok(cols);
        }
        let counts: Vec<String> = cols
            .iter()
            .map(|c| {
                let c = quote_ident(c);
                format!("COUNT(*) FILTER (WHERE abs({c}) >= {EXACT} AND abs({c}) <= {upto} AND trunc({c}) = {c})")
            })
            .collect();
        let r = self.query(&format!("SELECT {} FROM {from}", counts.join(", ")))?;
        Ok(cols
            .into_iter()
            .zip(&r.rows[0])
            .filter(|(_, n)| n.as_u64().unwrap_or(0) > 0)
            .map(|(c, _)| c)
            .collect())
    }

    /// How many cells of the text relation `raw` hold a long whole number that a DOUBLE rounds.
    pub(crate) fn count_rounded(&self, raw: &str, cols: &[String]) -> Result<Vec<u64>> {
        let counts: Vec<String> = cols
            .iter()
            .map(|c| {
                let c = format!("trim({})", quote_ident(c));
                format!(
                    "COUNT(*) FILTER (WHERE regexp_full_match({c}, '[+-]?[0-9]{{16,}}(\\.0*)?') AND TRY_CAST({c} AS BIGNUM) <> TRY_CAST(TRY_CAST({c} AS DOUBLE) AS BIGNUM))"
                )
            })
            .collect();
        let r = self.query(&format!("SELECT {} FROM {raw}", counts.join(", ")))?;
        Ok(r.rows[0].iter().map(|v| v.as_u64().unwrap_or(0)).collect())
    }
}

/// `col op number` as SQL, digit for digit where both sides are whole numbers. A DOUBLE alone
/// cannot tell 9007199254740993 from 9007199254740992. `val` is the text the person typed and `n`
/// the same as a number; NULL when a cell is no number.
pub fn compare_sql(col: &str, op: &str, val: &str, n: f64) -> String {
    let approx = format!("TRY_CAST({col} AS DOUBLE) {op} {n}");
    // 9007199254740993.0 is a whole number too.
    let v = match val.trim().split_once('.') {
        Some((whole, zeros)) if zeros.bytes().all(|b| b == b'0') => whole,
        _ => val.trim(),
    };
    let digits = v.strip_prefix(['-', '+']).unwrap_or(v);
    if digits.len() < 16 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return approx;
    }
    // FLOAT and DOUBLE don't show every digit they hold (9007199000000000.0, 1.15e+18); BIGNUM does.
    let d = format!("TRY_CAST({col} AS DOUBLE)");
    let text = format!(
        "trim(CASE WHEN typeof({col}) IN ('FLOAT', 'DOUBLE') AND {d} = trunc({d}) THEN COALESCE(CAST(TRY_CAST({d} AS BIGNUM) AS VARCHAR), CAST({col} AS VARCHAR)) ELSE CAST({col} AS VARCHAR) END)"
    );
    format!(
        "CASE WHEN regexp_full_match({text}, '[+-]?[0-9]+(\\.0*)?') THEN TRY_CAST({text} AS BIGNUM) {op} CAST({} AS BIGNUM) ELSE {approx} END",
        quote_lit(v)
    )
}

pub(crate) fn rounded_warning(table: &str, col: &str, n: u64) -> String {
    format!(
        "table '{table}', column '{col}': {n} long whole numbers were rounded, because the column is read as decimal numbers; if they are identifiers, import the column as text (VARCHAR)"
    )
}

pub(crate) fn text_warning(table: &str, col: &str) -> String {
    format!(
        "table '{table}', column '{col}': holds whole numbers of 39 digits, too long to calculate with; the column is text now and sorts as text"
    )
}

pub(crate) fn json_warning(table: &str, col: &str) -> String {
    format!(
        "table '{table}', column '{col}': whole numbers of 16 digits and more may be rounded; if they are identifiers, put them in quotes in the JSON file"
    )
}
