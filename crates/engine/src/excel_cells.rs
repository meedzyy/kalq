//! What an Excel cell means as a table value, for Kalq's own workbook reader.
//!
//! A workbook stores a date as a number of days plus a cell format. Reading only the number
//! turns 1 July 2026 into 46204, so dates are converted here, for both of Excel's calendars
//! (counting from 1900 or from 1904; calamine keeps the calendar with each value).

use calamine::{Data, ExcelDateTime, ExcelDateTimeType};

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

/// Why a cell stays as Excel stores it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Note {
    /// The format shows a date or a number depending on the value (`[>=45000]yyyy-mm-dd;0.00`).
    Conditional,
    /// Outside the calendar, on Excel's 29 February 1900, or with a time zone.
    NoDate,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Cell {
    pub kind: Kind,
    pub text: String,
    pub note: Option<Note>,
}

fn cell(kind: Kind, text: String) -> Cell {
    Cell {
        kind,
        text,
        note: None,
    }
}

/// The cell's type and its value as text. `None`: the cell is empty. `format` is the cell's
/// number format where the file gives one.
pub(crate) fn read(c: &Data, format: Option<&str>) -> Option<Cell> {
    let conditional = |days: f64| Cell {
        kind: Kind::Num,
        text: number(days),
        note: Some(Note::Conditional),
    };
    let codes = format.map(Codes::of).unwrap_or_default();
    Some(match c {
        Data::Empty => return None,
        Data::Int(v) if codes.changes(*v as f64) => conditional(*v as f64),
        Data::Float(v) if codes.changes(*v) => conditional(*v),
        Data::DateTime(v) if codes.changes(v.as_f64()) => conditional(v.as_f64()),
        Data::Int(v) => cell(Kind::Num, v.to_string()),
        Data::Float(v) => cell(Kind::Num, number(*v)),
        Data::Bool(b) => cell(Kind::Bool, b.to_string()),
        Data::DateTime(v) => when(v, format.map(|_| codes.day)),
        Data::DateTimeIso(s) => match iso(s) {
            Some((kind, text)) => cell(kind, text),
            None => no_date(s.clone()),
        },
        // The result of `=IF(…,"",…)`: it decides nothing about the column.
        Data::String(s) if s.is_empty() => cell(Kind::Unknown, String::new()),
        other => cell(Kind::Text, other.to_string()),
    })
}

fn no_date(text: String) -> Cell {
    Cell {
        kind: Kind::Text,
        text,
        note: Some(Note::NoDate),
    }
}

/// What a number format's letters say, outside quotes, escapes and brackets.
#[derive(Default)]
struct Codes {
    /// `[<…]`, `[>…]` or `[=…]`: the value chooses the section.
    conditional: bool,
    /// Any section shows a year, month, day, hour or second.
    any_date: bool,
    /// The same for each section.
    sections: Vec<bool>,
    /// A year, month or day.
    day: bool,
}

impl Codes {
    fn of(format: &str) -> Codes {
        let mut codes = Codes::default();
        let (mut date, mut month, mut clock) = (false, false, false);
        let mut chars = format.chars().peekable();
        while let Some(c) = chars.next() {
            match c.to_ascii_lowercase() {
                '"' => while chars.next().is_some_and(|c| c != '"') {},
                '\\' | '_' | '*' => {
                    chars.next();
                }
                '[' => {
                    match chars.peek() {
                        Some('<' | '>' | '=') => codes.conditional = true,
                        // `[h]`, `[mm]`, `[s]` count hours, minutes or seconds.
                        Some('h' | 'H' | 'm' | 's' | 'S') => date = true,
                        _ => {}
                    }
                    while chars.next().is_some_and(|c| c != ']') {}
                }
                ';' => codes.sections.push(std::mem::take(&mut date)),
                'y' | 'd' => {
                    codes.day = true;
                    date = true;
                }
                'm' => {
                    let mut run = 1;
                    while chars.next_if(|c| c.eq_ignore_ascii_case(&'m')).is_some() {
                        run += 1;
                    }
                    // Three or more are always the month; one or two can be minutes.
                    codes.day |= run > 2;
                    month = true;
                    date = true;
                }
                'h' | 's' => {
                    clock = true;
                    date = true;
                }
                _ => {}
            }
        }
        codes.sections.push(date);
        codes.any_date = codes.sections.contains(&true);
        codes.day |= month && !clock;
        codes
    }

    /// Whether the cell shows something else than the format's first section promises, which
    /// is all calamine looks at. Without conditions the sections are for positive numbers,
    /// negative numbers and zero.
    fn changes(&self, value: f64) -> bool {
        if self.conditional {
            return self.any_date;
        }
        let section = match self.sections.len() {
            n if n >= 3 && value == 0.0 => 2,
            n if n >= 2 && value < 0.0 => 1,
            _ => 0,
        };
        self.sections.get(section) != self.sections.first()
    }
}

/// A number the way a person wrote it: 100, not 100.0.
fn number(v: f64) -> String {
    // `{}` never uses an exponent and drops ".0"; it reads back as the same number.
    format!("{v}")
}

/// Serial numbers from here on lie after 31 December 9999 in the 1900 calendar. The 1904
/// calendar starts 1462 days later.
const END_OF_CALENDAR: f64 = 2_958_466.0;

/// `shows_day`: whether the cell's format shows a year or a day, if it is known.
fn when(v: &ExcelDateTime, shows_day: Option<bool>) -> Cell {
    let days = v.as_f64();
    // `[h]:mm` counts hours and is no point in time: Excel's own value, in days.
    if v.is_duration() {
        return cell(Kind::Num, number(days));
    }
    let from_1904 = *v == ExcelDateTime::new(days, ExcelDateTimeType::DateTime, true);
    let end = END_OF_CALENDAR - if from_1904 { 1462.0 } else { 0.0 };
    if !(0.0..end).contains(&days) {
        return no_date(number(days));
    }
    let (y, mo, d, h, mi, s, ms) = v.to_ymd_hms_milli();
    let clock = if ms == 0 {
        format!("{h:02}:{mi:02}:{s:02}")
    } else {
        format!("{h:02}:{mi:02}:{s:02}.{ms:03}")
    };
    let midnight = (h, mi, s, ms) == (0, 0, 0, 0);
    // Below one day there is only a time of day. In the 1904 calendar day 0 is a date too, and
    // only the format tells the two apart.
    if days < 1.0 && !(from_1904 && shows_day.unwrap_or(midnight)) {
        return cell(Kind::Text, clock);
    }
    // Excel's calendar has a 29 February 1900; the real one does not.
    if (y, mo, d) == (1900, 2, 29) {
        return no_date(number(days));
    }
    if midnight {
        cell(Kind::Date, format!("{y:04}-{mo:02}-{d:02}"))
    } else {
        cell(Kind::Stamp, format!("{y:04}-{mo:02}-{d:02} {clock}"))
    }
}

/// `A1` for row 0, column 0.
pub(crate) fn address((row, col): (u32, u32)) -> String {
    let mut n = col + 1;
    let mut letters = vec![];
    while n > 0 {
        n -= 1;
        letters.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    letters.iter().rev().collect::<String>() + &(row + 1).to_string()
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
pub(crate) fn headings(row: &[Option<Cell>]) -> (Vec<String>, Vec<(String, String)>) {
    let mut used = std::collections::HashSet::new();
    let mut renamed = vec![];
    let names = row
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let old = match c {
                Some(c) if !c.text.is_empty() => c.text.clone(),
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

    fn pair(c: Option<Cell>) -> (Kind, String) {
        let c = c.unwrap();
        (c.kind, c.text)
    }

    fn at(v: f64, is_1904: bool) -> (Kind, String) {
        pair(read(
            &Data::DateTime(ExcelDateTime::new(v, DateTime, is_1904)),
            None,
        ))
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
            (2957003.0, true, Kind::Date, "9999-12-31"),
            (2957004.0, true, Kind::Text, "2957004"),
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
    fn the_format_decides_where_the_value_cannot() {
        let date = |v, is_1904| Data::DateTime(ExcelDateTime::new(v, DateTime, is_1904));
        let r = |c: &Data, f: &str| {
            let c = read(c, Some(f)).unwrap();
            (c.kind, c.text, c.note)
        };
        let number = |s: &str| (Kind::Num, s.to_string(), Some(Note::Conditional));
        assert_eq!(
            r(&date(42.0, false), "[>=45000]yyyy-mm-dd;0.00"),
            number("42")
        );
        assert_eq!(
            r(&Data::Float(46204.0), "[<100]0.00;yyyy-mm-dd"),
            number("46204")
        );
        let plain = |k, s: &str| (k, s.to_string(), None);
        assert_eq!(
            r(&Data::Float(1500.0), "[>=1000]0.0,\"mm\";[Red]0"),
            plain(Kind::Num, "1500")
        );
        assert_eq!(
            r(&date(46204.0, false), "[$-F800]dddd\\,\\ mmmm\\ dd;@"),
            plain(Kind::Date, "2026-07-01")
        );
        assert_eq!(
            r(&date(0.5, true), "yyyy-mm-dd hh:mm"),
            plain(Kind::Stamp, "1904-01-01 12:00:00")
        );
        assert_eq!(
            r(&date(0.0, true), "hh:mm \"day\""),
            plain(Kind::Text, "00:00:00")
        );
        for (f, want) in [
            ("mmmm", (Kind::Date, "1904-01-01")),
            ("m/yy", (Kind::Date, "1904-01-01")),
            ("mm", (Kind::Date, "1904-01-01")),
            ("mm:ss", (Kind::Text, "00:00:00")),
            ("h:mm AM/PM", (Kind::Text, "00:00:00")),
        ] {
            assert_eq!(r(&date(0.0, true), f), plain(want.0, want.1), "{f}");
        }
        assert_eq!(
            r(&date(0.0, false), "yyyy-mm-dd;[Red]yyyy-mm-dd;0.00"),
            number("0")
        );
        assert_eq!(
            r(&date(46204.0, false), "yyyy-mm-dd;[Red]yyyy-mm-dd;0.00"),
            plain(Kind::Date, "2026-07-01")
        );
        assert_eq!(
            r(&Data::Float(0.0), "#,##0.00;(#,##0.00);\"-\""),
            plain(Kind::Num, "0")
        );
        assert_eq!(
            r(&date(60.0, false), "yyyy-mm-dd"),
            (Kind::Text, "60".into(), Some(Note::NoDate))
        );
        assert_eq!(
            r(&Data::String(String::new()), "0.00"),
            plain(Kind::Unknown, "")
        );
    }

    #[test]
    fn cell_addresses() {
        for (at, want) in [
            ((0, 0), "A1"),
            ((9, 25), "Z10"),
            ((0, 26), "AA1"),
            ((1, 16383), "XFD2"),
        ] {
            assert_eq!(address(at), want);
        }
    }

    #[test]
    fn hours_beyond_a_day_stay_numbers() {
        let c = Data::DateTime(ExcelDateTime::new(1.0625, TimeDelta, false));
        assert_eq!(pair(read(&c, None)), (Kind::Num, "1.0625".into()));
    }

    #[test]
    fn iso_dates_are_checked() {
        let r = |s: &str| pair(read(&Data::DateTimeIso(s.into()), None));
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
        assert_eq!(pair(read(&Data::Float(100.0), None)).1, "100");
        assert_eq!(pair(read(&Data::Float(0.1), None)).1, "0.1");
        assert_eq!(read(&Data::Empty, None), None);
    }

    #[test]
    fn headings_are_unique() {
        let row: Vec<Option<Cell>> = ["Amount", "amount", "", "Amount", "Amount_1", "Total "]
            .iter()
            .map(|s| read(&Data::String(s.to_string()), None))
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
