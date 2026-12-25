//! What an Excel cell means as a table value, for Kalq's own workbook reader.
//!
//! A workbook stores a date as a number of days plus a cell format. Reading only the number
//! turns 1 July 2026 into 46204, so dates are converted here, for both of Excel's calendars
//! (counting from 1900 or from 1904; calamine keeps the calendar with each value).

use calamine::{Data, ExcelDateTime};

/// The type of one cell, and of a whole column once its cells are merged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Unknown,
    Num,
    Bool,
    Date,
    Stamp,
    Text,
}

impl Kind {
    pub fn sql(self) -> &'static str {
        match self {
            Kind::Num => "DOUBLE",
            Kind::Bool => "BOOLEAN",
            Kind::Date => "DATE",
            Kind::Stamp => "TIMESTAMP",
            Kind::Unknown | Kind::Text => "VARCHAR",
        }
    }

    pub fn merge(self, other: Kind) -> Kind {
        match (self, other) {
            (Kind::Unknown, k) | (k, Kind::Unknown) => k,
            (a, b) if a == b => a,
            (Kind::Date, Kind::Stamp) | (Kind::Stamp, Kind::Date) => Kind::Stamp,
            _ => Kind::Text,
        }
    }
}

/// The cell's type and its value as text. `None`: the cell is empty.
pub(crate) fn read(c: &Data) -> Option<(Kind, String)> {
    Some(match c {
        Data::Empty => return None,
        Data::Int(v) => (Kind::Num, v.to_string()),
        Data::Float(v) => (Kind::Num, number(*v)),
        Data::Bool(b) => (Kind::Bool, b.to_string()),
        Data::DateTime(v) => when(v),
        Data::DateTimeIso(s) => iso(s).unwrap_or_else(|| (Kind::Text, s.clone())),
        other => (Kind::Text, other.to_string()),
    })
}

/// A number the way a person wrote it: 100, not 100.0.
fn number(v: f64) -> String {
    // `{}` never uses an exponent and drops ".0"; it reads back as the same number.
    format!("{v}")
}

/// Serial numbers from here on lie after 31 December 9999.
const END_OF_CALENDAR: f64 = 2_958_466.0;

fn when(v: &ExcelDateTime) -> (Kind, String) {
    let days = v.as_f64();
    // `[h]:mm` counts hours and is no point in time: Excel's own value, in days.
    if v.is_duration() {
        return (Kind::Num, number(days));
    }
    let (y, mo, d, h, mi, s, ms) = v.to_ymd_hms_milli();
    let clock = if ms == 0 {
        format!("{h:02}:{mi:02}:{s:02}")
    } else {
        format!("{h:02}:{mi:02}:{s:02}.{ms:03}")
    };
    let midnight = (h, mi, s, ms) == (0, 0, 0, 0);
    if !(0.0..END_OF_CALENDAR).contains(&days) {
        return (Kind::Text, number(days));
    }
    // Below one day there is no date, only a time of day. In the 1904 calendar day 0 is one.
    if days < 1.0 && !(y == 1904 && midnight) {
        return (Kind::Text, clock);
    }
    // Excel's calendar has a 29 February 1900; the real one does not.
    if (y, mo, d) == (1900, 2, 29) {
        return (Kind::Text, number(days));
    }
    if midnight {
        (Kind::Date, format!("{y:04}-{mo:02}-{d:02}"))
    } else {
        (Kind::Stamp, format!("{y:04}-{mo:02}-{d:02} {clock}"))
    }
}

/// `yyyy-mm-dd`, alone or followed by `T` or a space and `hh:mm[:ss[.fff]]`.
fn iso(s: &str) -> Option<(Kind, String)> {
    fn num(s: &str, len: std::ops::RangeInclusive<usize>) -> Option<u32> {
        (len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    }
    let (date, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut p = date.split('-');
    let y = num(p.next()?, 4..=4)?;
    let m = num(p.next()?, 2..=2)?;
    let d = num(p.next()?, 2..=2)?;
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let last = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if p.next().is_some() || y == 0 || !(1..=last).contains(&d) {
        return None;
    }
    let Some(time) = time else {
        return Some((Kind::Date, date.to_string()));
    };
    let mut p = time.split(':');
    let h = num(p.next()?, 2..=2)?;
    let mi = num(p.next()?, 2..=2)?;
    let sec = p.next().unwrap_or("00");
    let (whole, frac) = sec.split_once('.').unwrap_or((sec, "0"));
    let s = num(whole, 2..=2)?;
    num(frac, 1..=6)?;
    if p.next().is_some() || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    Some(
        if (h, mi, s) == (0, 0, 0) && frac.bytes().all(|b| b == b'0') {
            (Kind::Date, date.to_string())
        } else {
            (Kind::Stamp, format!("{date} {h:02}:{mi:02}:{sec}"))
        },
    )
}

/// Column names from the heading row: empty ones get `columnN`, and a name used before gets
/// `_1`, `_2`, … (upper and lower case count as the same, as in DuckDB). The second list holds
/// the renamed ones as (old, new).
pub(crate) fn headings(row: &[Data]) -> (Vec<String>, Vec<(String, String)>) {
    let mut used = std::collections::HashSet::new();
    let mut renamed = vec![];
    let names = row
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let old = match read(c) {
                Some((_, s)) if !s.is_empty() => s,
                _ => format!("column{i}"),
            };
            let mut new = old.clone();
            let mut n = 0;
            while !used.insert(new.to_lowercase()) {
                n += 1;
                new = format!("{old}_{n}");
            }
            if new != old {
                renamed.push((old, new.clone()));
            }
            new
        })
        .collect();
    (names, renamed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::ExcelDateTimeType::{DateTime, TimeDelta};

    fn at(v: f64, is_1904: bool) -> (Kind, String) {
        read(&Data::DateTime(ExcelDateTime::new(v, DateTime, is_1904))).unwrap()
    }

    #[test]
    fn dates_of_both_calendars() {
        for (v, is_1904, kind, want) in [
            (46204.0, false, Kind::Date, "2026-07-01"),
            (1.0, false, Kind::Date, "1900-01-01"),
            (59.0, false, Kind::Date, "1900-02-28"),
            (60.0, false, Kind::Text, "60"), // Excel's 29 February 1900
            (61.0, false, Kind::Date, "1900-03-01"),
            (45351.0, false, Kind::Date, "2024-02-29"),
            (2958465.0, false, Kind::Date, "9999-12-31"),
            (2958466.0, false, Kind::Text, "2958466"),
            (-1.0, false, Kind::Text, "-1"),
            (f64::NAN, false, Kind::Text, "NaN"),
            (0.0, true, Kind::Date, "1904-01-01"),
            (1462.0, true, Kind::Date, "1908-01-02"),
            (24107.0, true, Kind::Date, "1970-01-01"),
            (44742.0, true, Kind::Date, "2026-07-01"),
            (
                46204.354166666664,
                false,
                Kind::Stamp,
                "2026-07-01 08:30:00",
            ),
            (
                46381.583333333336,
                false,
                Kind::Stamp,
                "2026-12-25 14:00:00",
            ),
            (46204.99999999999, false, Kind::Date, "2026-07-02"),
            (0.5, false, Kind::Text, "12:00:00"),
            (0.5, true, Kind::Text, "12:00:00"),
            (0.0, false, Kind::Text, "00:00:00"),
        ] {
            assert_eq!(at(v, is_1904), (kind, want.to_string()), "{v} {is_1904}");
        }
    }

    #[test]
    fn hours_beyond_a_day_stay_numbers() {
        let c = Data::DateTime(ExcelDateTime::new(1.0625, TimeDelta, false));
        assert_eq!(read(&c), Some((Kind::Num, "1.0625".into())));
    }

    #[test]
    fn iso_dates_are_checked() {
        let r = |s: &str| read(&Data::DateTimeIso(s.into())).unwrap();
        assert_eq!(r("2024-02-29"), (Kind::Date, "2024-02-29".into()));
        assert_eq!(r("2026-07-01T00:00:00"), (Kind::Date, "2026-07-01".into()));
        assert_eq!(
            r("2026-07-01T08:30"),
            (Kind::Stamp, "2026-07-01 08:30:00".into())
        );
        assert_eq!(
            r("2026-07-01T08:30:05.25"),
            (Kind::Stamp, "2026-07-01 08:30:05.25".into())
        );
        for s in [
            "2025-02-29",
            "2026-13-01",
            "2026-07-01T25:00",
            "2026-07-01Z",
            "1 July",
        ] {
            assert_eq!(r(s), (Kind::Text, s.to_string()));
        }
    }

    #[test]
    fn whole_numbers_among_text_keep_their_form() {
        assert_eq!(read(&Data::Float(100.0)).unwrap().1, "100");
        assert_eq!(read(&Data::Float(0.1)).unwrap().1, "0.1");
        assert_eq!(read(&Data::Empty), None);
    }

    #[test]
    fn headings_are_unique() {
        let row: Vec<Data> = ["Amount", "amount", "", "Amount", "Amount_1", "Total "]
            .iter()
            .map(|s| Data::String(s.to_string()))
            .collect();
        let (names, renamed) = headings(&row);
        assert_eq!(
            names,
            [
                "Amount",
                "amount_1",
                "column2",
                "Amount_2",
                "Amount_1_1",
                "Total "
            ]
        );
        assert_eq!(renamed.len(), 3);
    }
}
