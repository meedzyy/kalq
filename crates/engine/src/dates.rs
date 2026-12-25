//! Text dates in imported files (CSV/TSV text, Excel text cells): day-first (31/12/2026) by
//! default.
//!
//! A text column whose every non-empty value looks like `dd/mm/yyyy` (or `mm/dd/yyyy`,
//! `yyyy/mm/dd`; separators `/`, `-`, `.`; an optional `hh:mm[:ss[.fff]]` time) is converted by
//! Kalq itself, never by DuckDB's sniffer, so the order is the same in every reader path:
//!
//! - `auto` (the default): a column with a first part above 12 (`13/04/2026`) can only be
//!   day-first, one with a second part above 12 (`04/13/2026`) can only be month-first;
//!   ambiguous columns stay day-first. A column holding both kinds stays text.
//! - `dmy` / `mdy` / `ymd`: the table option `date_order` forces the order.
//!
//! ISO `yyyy-mm-dd` dates are DuckDB's own and always work. A column is converted only when
//! every non-empty value converts under the chosen order; otherwise it stays text with a
//! warning. Values are matched and converted with constant patterns and formats; only quoted
//! column names are interpolated.

use crate::{quote_ident, quote_lit, Engine};
use kalq_core::{Error, Result, TableDef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Table option holding the per-import date order (`auto`, `dmy`, `mdy`, `ymd`).
pub const DATE_ORDER_OPTION: &str = "date_order";

/// Rows inspected to find candidate date columns before the whole-column check.
pub(crate) const SAMPLE_ROWS: usize = 2048;
/// Rows of a text source screened (one bounded pass) for columns empty in the first
/// [`SAMPLE_ROWS`]; covers DuckDB's default sniffer sample, so a column the sniffer could type
/// as a date has its values here.
pub(crate) const WINDOW_ROWS: usize = 100_000;

/// `dd/mm/yyyy`-shaped text (day and month order unknown), optional time.
const DMY_SHAPE: &str =
    r"^(\d{1,2})[/.\-](\d{1,2})[/.\-](\d{4}|\d{2})([ T]\d{1,2}:\d{2}(:\d{2}(\.\d{1,9})?)?)?$";
/// `yyyy/mm/dd` with `/` or `.` (ISO dashes are DuckDB's own), optional time.
const YMD_SHAPE: &str = r"^\d{4}[/.]\d{1,2}[/.]\d{1,2}([ T]\d{1,2}:\d{2}(:\d{2}(\.\d{1,9})?)?)?$";

/// How the day, month and year are ordered in a text date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DateOrder {
    /// Detect per column; ambiguous columns are day-first.
    #[default]
    Auto,
    Dmy,
    Mdy,
    Ymd,
}

impl DateOrder {
    pub fn parse(s: &str) -> Result<DateOrder> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(DateOrder::Auto),
            "dmy" => Ok(DateOrder::Dmy),
            "mdy" => Ok(DateOrder::Mdy),
            "ymd" => Ok(DateOrder::Ymd),
            other => Err(Error::Invalid(format!(
                "unknown date order '{other}': use dmy, mdy, ymd or auto"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DateOrder::Auto => "auto",
            DateOrder::Dmy => "dmy",
            DateOrder::Mdy => "mdy",
            DateOrder::Ymd => "ymd",
        }
    }

    /// Plain-language label, e.g. for an import summary.
    pub fn label(self) -> &'static str {
        match self {
            DateOrder::Auto => "auto (day-first unless a column is clearly month-first)",
            DateOrder::Dmy => "day-first (dd/mm/yyyy)",
            DateOrder::Mdy => "month-first (mm/dd/yyyy)",
            DateOrder::Ymd => "year-first (yyyy/mm/dd)",
        }
    }

    /// The table's `date_order` option (absent: `auto`).
    pub fn of(t: &TableDef) -> Result<DateOrder> {
        match t.options.get(DATE_ORDER_OPTION) {
            None | Some(Value::Null) => Ok(DateOrder::Auto),
            Some(Value::String(s)) => DateOrder::parse(s),
            Some(other) => Err(Error::Invalid(format!(
                "table '{}': date_order must be dmy, mdy, ymd or auto, not {other}",
                t.name
            ))),
        }
    }
}

/// One text column converted to a date (or timestamp) and the order used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateColumn {
    pub column: String,
    pub order: DateOrder,
    /// `DATE`, or `TIMESTAMP` when any value has a time of day.
    #[serde(rename = "type")]
    pub ty: String,
}

/// Kalq converts text dates for this table: not when the user typed every column (`columns`),
/// asked for text (`all_varchar`), or gave DuckDB date formats of their own.
pub(crate) fn enabled(t: &TableDef) -> bool {
    t.options.get("all_varchar") != Some(&Value::Bool(true))
        && !t.options.contains_key("columns")
        && !t.options.contains_key("dateformat")
        && !t.options.contains_key("timestampformat")
        && !matches!(t.options.get("types"), Some(v) if !v.is_object())
}

/// Columns the user typed explicitly in `options.types`.
pub(crate) fn explicit(t: &TableDef, col: &str) -> bool {
    t.options
        .get("types")
        .and_then(Value::as_object)
        .is_some_and(|m| m.contains_key(col))
}

/// `NULLIF(trim(col), '')` as text.
fn val(col: &str) -> String {
    format!("NULLIF(trim(CAST({} AS VARCHAR)), '')", quote_ident(col))
}

/// Text of a matched value with `/` separators and a space before any time.
fn normalised(v: &str, ymd: bool) -> String {
    let pat = if ymd {
        r"^(\d{4})[/.](\d{1,2})[/.](\d{1,2})[ T]?"
    } else {
        r"^(\d{1,2})[/.\-](\d{1,2})[/.\-](\d{2,4})[ T]?"
    };
    format!(
        "rtrim(regexp_replace({v}, {}, {}))",
        quote_lit(pat),
        quote_lit(r"\1/\2/\3 ")
    )
}

fn formats(date: &str) -> String {
    let list: Vec<String> = ["", " %H:%M", " %H:%M:%S", " %H:%M:%S.%f"]
        .iter()
        .map(|time| quote_lit(&format!("{date}{time}")))
        .collect();
    format!("[{}]", list.join(", "))
}

/// SQL timestamp of the text value `v` under `order` (NULL when it does not convert).
fn convert(v: &str, order: DateOrder) -> String {
    match order {
        DateOrder::Ymd => format!(
            "try_strptime({}, {})",
            normalised(v, true),
            formats("%Y/%m/%d")
        ),
        DateOrder::Dmy | DateOrder::Mdy | DateOrder::Auto => {
            let (long, short) = if order == DateOrder::Mdy {
                ("%m/%d/%Y", "%m/%d/%y")
            } else {
                ("%d/%m/%Y", "%d/%m/%y")
            };
            let n = normalised(v, false);
            format!(
                "CASE WHEN regexp_matches({n}, {}) THEN try_strptime({n}, {}) ELSE try_strptime({n}, {}) END",
                quote_lit(r"^\d{1,2}/\d{1,2}/\d{4}"),
                formats(long),
                formats(short)
            )
        }
    }
}

/// A row sample of a relation: its text columns whose non-empty values all look like text
/// dates, and its text columns with no non-empty value at all in the sample.
#[derive(Debug, Default)]
pub(crate) struct Sampled {
    pub dates: Vec<String>,
    pub empty: Vec<String>,
}

fn shaped(v: &str) -> String {
    format!(
        "(regexp_full_match({v}, {}) OR regexp_full_match({v}, {}))",
        quote_lit(DMY_SHAPE),
        quote_lit(YMD_SHAPE)
    )
}

/// Classify the text columns of `from` (a relation; should be a small row sample).
pub(crate) fn sample_columns(e: &Engine, from: &str) -> Result<Sampled> {
    let cols: Vec<String> = e
        .query(&format!("DESCRIBE SELECT * FROM {from}"))?
        .rows
        .iter()
        .filter(|r| r[1].as_str() == Some("VARCHAR"))
        .filter_map(|r| r[0].as_str().map(str::to_owned))
        .collect();
    classify(e, from, &cols)
}

/// One aggregate pass over `from` for `cols`: the columns whose non-empty values all look like
/// text dates, and the columns with no non-empty value at all. Other columns (any non-date
/// value) are in neither list.
pub(crate) fn classify(e: &Engine, from: &str, cols: &[String]) -> Result<Sampled> {
    if cols.is_empty() {
        return Ok(Sampled::default());
    }
    let aggs = cols
        .iter()
        .map(|c| {
            let v = val(c);
            format!("COUNT({v}), COUNT(*) FILTER (WHERE {})", shaped(&v))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let r = e.query(&format!("SELECT {aggs} FROM {from}"))?;
    let row = &r.rows[0];
    let mut out = Sampled::default();
    for (i, c) in cols.iter().enumerate() {
        let n = row[2 * i].as_u64().unwrap_or(0);
        if n == 0 {
            out.empty.push(c.clone());
        } else if row[2 * i + 1].as_u64() == Some(n) {
            out.dates.push(c.clone());
        }
    }
    Ok(out)
}

/// Whole-column counts for one candidate column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Stats {
    /// non-empty values
    pub n: u64,
    /// `dd/mm/yyyy`-shaped values
    pub dmy_shape: u64,
    /// `yyyy/mm/dd`-shaped values
    pub ymd_shape: u64,
    /// shaped values whose first part is above 12 (cannot be month-first)
    pub first_over_12: u64,
    /// shaped values whose second part is above 12 (cannot be day-first)
    pub second_over_12: u64,
    /// values with a time of day
    pub timed: u64,
    /// shaped values that do not convert day-first / month-first / year-first
    pub bad_dmy: u64,
    pub bad_mdy: u64,
    pub bad_ymd: u64,
}

/// What to do with one column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Decision {
    NotDates,
    Convert(DateOrder),
    /// Looks like dates but cannot be converted safely: stays text, with this reason.
    Keep(String),
}

pub(crate) fn decide(setting: DateOrder, s: &Stats) -> Decision {
    if s.n == 0 {
        return Decision::NotDates;
    }
    let invalid = |bad: u64, order: DateOrder| {
        Decision::Keep(format!(
            "{bad} value(s) are not valid {} dates",
            order.label()
        ))
    };
    if s.ymd_shape == s.n {
        return if s.bad_ymd == 0 {
            Decision::Convert(DateOrder::Ymd)
        } else {
            invalid(s.bad_ymd, DateOrder::Ymd)
        };
    }
    if s.dmy_shape != s.n {
        return Decision::NotDates;
    }
    let order = match setting {
        DateOrder::Ymd => {
            return Decision::Keep(
                "the date order is set to year-first but the values are day/month/year or month/day/year"
                    .into(),
            )
        }
        DateOrder::Dmy | DateOrder::Mdy => setting,
        DateOrder::Auto if s.first_over_12 > 0 && s.second_over_12 > 0 => {
            return Decision::Keep(
                "it mixes day-first and month-first values; set the date order (dmy or mdy) to convert it"
                    .into(),
            )
        }
        DateOrder::Auto if s.second_over_12 > 0 => DateOrder::Mdy,
        DateOrder::Auto => DateOrder::Dmy,
    };
    let bad = if order == DateOrder::Mdy {
        s.bad_mdy
    } else {
        s.bad_dmy
    };
    if bad == 0 {
        Decision::Convert(order)
    } else {
        invalid(bad, order)
    }
}

/// Decide every candidate column of `from` (one aggregate pass). Returns the columns to
/// convert and warnings for date-like columns that stay text.
pub(crate) fn plan(
    e: &Engine,
    t: &TableDef,
    from: &str,
    cols: &[String],
) -> Result<(Vec<DateColumn>, Vec<String>)> {
    let setting = DateOrder::of(t)?;
    if cols.is_empty() {
        return Ok((vec![], vec![]));
    }
    e.state.lock().unwrap().date_passes += 1;
    const PER: usize = 9;
    let mut aggs = Vec::with_capacity(cols.len() * PER);
    for c in cols {
        let v = val(c);
        let dmy = format!("regexp_full_match({v}, {})", quote_lit(DMY_SHAPE));
        let ymd = format!("regexp_full_match({v}, {})", quote_lit(YMD_SHAPE));
        let part = |re: &str| {
            format!(
                "TRY_CAST(regexp_extract({v}, {}, 1) AS INTEGER) > 12",
                quote_lit(re)
            )
        };
        aggs.push(format!("COUNT({v})"));
        aggs.push(format!("COUNT(*) FILTER (WHERE {dmy})"));
        aggs.push(format!("COUNT(*) FILTER (WHERE {ymd})"));
        aggs.push(format!(
            "COUNT(*) FILTER (WHERE {dmy} AND {})",
            part(r"^(\d{1,2})")
        ));
        aggs.push(format!(
            "COUNT(*) FILTER (WHERE {dmy} AND {})",
            part(r"^\d{1,2}[/.\-](\d{1,2})")
        ));
        aggs.push(format!("COUNT(*) FILTER (WHERE strpos({v}, ':') > 0)"));
        for (shape, order) in [
            (&dmy, DateOrder::Dmy),
            (&dmy, DateOrder::Mdy),
            (&ymd, DateOrder::Ymd),
        ] {
            aggs.push(format!(
                "COUNT(*) FILTER (WHERE {shape} AND {} IS NULL)",
                convert(&v, order)
            ));
        }
    }
    let r = e.query(&format!("SELECT {} FROM {from}", aggs.join(", ")))?;
    let row = &r.rows[0];
    let at = |i: usize| row[i].as_u64().unwrap_or(0);
    let mut out = vec![];
    let mut warnings = vec![];
    for (i, c) in cols.iter().enumerate() {
        let b = i * PER;
        let s = Stats {
            n: at(b),
            dmy_shape: at(b + 1),
            ymd_shape: at(b + 2),
            first_over_12: at(b + 3),
            second_over_12: at(b + 4),
            timed: at(b + 5),
            bad_dmy: at(b + 6),
            bad_mdy: at(b + 7),
            bad_ymd: at(b + 8),
        };
        match decide(setting, &s) {
            Decision::NotDates => {}
            Decision::Convert(order) => out.push(DateColumn {
                column: c.clone(),
                order,
                ty: if s.timed > 0 { "TIMESTAMP" } else { "DATE" }.into(),
            }),
            Decision::Keep(why) => warnings.push(format!(
                "table '{}', column '{c}': looks like dates but {why}; kept as text",
                t.name
            )),
        }
    }
    Ok((out, warnings))
}

/// `SELECT` over `from` with the planned columns converted (`from` unchanged when none).
pub(crate) fn select(from: &str, cols: &[DateColumn]) -> String {
    if cols.is_empty() {
        return format!("SELECT * FROM {from}");
    }
    let repl = cols
        .iter()
        .map(|d| {
            // Only DATE or TIMESTAMP is ever interpolated as a type.
            let ty = if d.ty == "TIMESTAMP" {
                "TIMESTAMP"
            } else {
                "DATE"
            };
            format!(
                "CAST({} AS {ty}) AS {}",
                convert(&val(&d.column), d.order),
                quote_ident(&d.column)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("SELECT * REPLACE ({repl}) FROM {from}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64, first: u64, second: u64) -> Stats {
        Stats {
            n,
            dmy_shape: n,
            first_over_12: first,
            second_over_12: second,
            ..Default::default()
        }
    }

    #[test]
    fn ambiguous_columns_are_day_first_by_default() {
        assert_eq!(
            decide(DateOrder::Auto, &s(3, 0, 0)),
            Decision::Convert(DateOrder::Dmy)
        );
        assert_eq!(
            decide(DateOrder::Auto, &s(3, 1, 0)),
            Decision::Convert(DateOrder::Dmy)
        );
        assert_eq!(
            decide(DateOrder::Auto, &s(3, 0, 1)),
            Decision::Convert(DateOrder::Mdy)
        );
        assert!(matches!(
            decide(DateOrder::Auto, &s(3, 1, 1)),
            Decision::Keep(_)
        ));
    }

    #[test]
    fn explicit_order_wins_and_invalid_values_keep_text() {
        assert_eq!(
            decide(DateOrder::Mdy, &s(3, 0, 0)),
            Decision::Convert(DateOrder::Mdy)
        );
        let mut st = s(3, 1, 0);
        st.bad_mdy = 1;
        assert!(matches!(decide(DateOrder::Mdy, &st), Decision::Keep(_)));
        assert!(matches!(
            decide(DateOrder::Ymd, &s(3, 0, 0)),
            Decision::Keep(_)
        ));
        let mut partial = s(3, 0, 0);
        partial.dmy_shape = 2;
        assert_eq!(decide(DateOrder::Auto, &partial), Decision::NotDates);
        let ymd = Stats {
            n: 2,
            ymd_shape: 2,
            ..Default::default()
        };
        assert_eq!(
            decide(DateOrder::Dmy, &ymd),
            Decision::Convert(DateOrder::Ymd)
        );
    }

    #[test]
    fn date_order_parses_case_insensitively_and_refuses_others() {
        assert_eq!(DateOrder::parse("DMY").unwrap(), DateOrder::Dmy);
        assert_eq!(DateOrder::parse(" auto ").unwrap(), DateOrder::Auto);
        assert!(DateOrder::parse("dym").is_err());
    }
}
