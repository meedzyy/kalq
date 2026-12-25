//! `TEXT(value, format)` format-string parsing for the common formats.

#[derive(Clone, Debug, PartialEq)]
pub enum TextFmt {
    /// strftime pattern for date/time values.
    Date { strftime: String },
    Num {
        decimals: usize,
        thousands: bool,
        percent: bool,
        min_int_digits: usize,
        prefix: String,
        suffix: String,
    },
}

fn is_date_fmt(f: &str) -> bool {
    let l = f.to_ascii_lowercase();
    let mut in_q = false;
    let mut letters = String::new();
    for c in l.chars() {
        if c == '"' {
            in_q = !in_q;
        } else if !in_q && c.is_ascii_alphabetic() {
            letters.push(c);
        }
    }
    letters.contains('y')
        || letters.contains('d')
        || letters.contains('h')
        || letters.contains('s')
        || letters.contains('m')
}

fn parse_date(f: &str) -> Option<String> {
    let chars: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut last_hour = false;
    while i < chars.len() {
        let c = chars[i];
        let lc = c.to_ascii_lowercase();
        if c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '%' {
                    out.push('%');
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if matches!(lc, 'y' | 'm' | 'd' | 'h' | 's') {
            let mut j = i;
            while j < chars.len() && chars[j].to_ascii_lowercase() == lc {
                j += 1;
            }
            let n = j - i;
            let piece = match (lc, n) {
                ('y', 4) => "%Y",
                ('y', 2) => "%y",
                ('m', 1) => {
                    if last_hour {
                        "%-M"
                    } else {
                        "%-m"
                    }
                }
                ('m', 2) => {
                    if last_hour {
                        "%M"
                    } else {
                        "%m"
                    }
                }
                ('m', 3) => "%b",
                ('m', 4) => "%B",
                ('d', 1) => "%-d",
                ('d', 2) => "%d",
                ('d', 3) => "%a",
                ('d', 4) => "%A",
                ('h', 1) => "%-H",
                ('h', 2) => "%H",
                ('s', 1) => "%-S",
                ('s', 2) => "%S",
                _ => return None,
            };
            out.push_str(piece);
            last_hour = lc == 'h' || (last_hour && lc == 'm');
            i = j;
            continue;
        }
        if c.is_ascii_alphabetic() {
            return None;
        }
        if c == '%' {
            out.push_str("%%");
        } else {
            out.push(c);
        }
        i += 1;
    }
    Some(out)
}

fn parse_num(f: &str) -> Option<TextFmt> {
    let chars: Vec<char> = f.chars().filter(|c| *c != '"').collect();
    let is_pat = |c: &char| matches!(c, '0' | '#' | ',' | '.');
    let first = chars.iter().position(is_pat)?;
    let last = chars.iter().rposition(is_pat)?;
    let prefix: String = chars[..first].iter().collect();
    let suffix: String = chars[last + 1..].iter().collect();
    let core: String = chars[first..=last].iter().collect();
    if core.chars().any(|c| !is_pat(&c)) {
        return None;
    }
    let (int_part, dec_part) = match core.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (core.clone(), String::new()),
    };
    if dec_part.contains(',') || dec_part.contains('#') {
        return None;
    }
    if int_part.contains('.') {
        return None;
    }
    let thousands = int_part.contains(',');
    let min_int_digits = int_part.chars().filter(|c| *c == '0').count();
    let decimals = dec_part.chars().filter(|c| *c == '0').count();
    let percent = prefix.contains('%') || suffix.contains('%');
    if prefix.chars().any(|c| c.is_ascii_alphanumeric())
        || suffix.chars().any(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(TextFmt::Num {
        decimals,
        thousands,
        percent,
        min_int_digits,
        prefix,
        suffix,
    })
}

pub fn parse(fmt: &str) -> Option<TextFmt> {
    if fmt.is_empty() {
        return None;
    }
    if is_date_fmt(fmt) {
        return parse_date(fmt).map(|strftime| TextFmt::Date { strftime });
    }
    parse_num(fmt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_date() {
        assert_eq!(
            parse("yyyy-mm-dd"),
            Some(TextFmt::Date {
                strftime: "%Y-%m-%d".into()
            })
        );
    }
    #[test]
    fn month_names() {
        assert_eq!(
            parse("mmmm yyyy"),
            Some(TextFmt::Date {
                strftime: "%B %Y".into()
            })
        );
        assert_eq!(
            parse("dd-mmm-yy"),
            Some(TextFmt::Date {
                strftime: "%d-%b-%y".into()
            })
        );
    }
    #[test]
    fn time_minutes_after_hour() {
        assert_eq!(
            parse("hh:mm:ss"),
            Some(TextFmt::Date {
                strftime: "%H:%M:%S".into()
            })
        );
    }
    #[test]
    fn weekday_names() {
        assert_eq!(
            parse("dddd"),
            Some(TextFmt::Date {
                strftime: "%A".into()
            })
        );
        assert_eq!(
            parse("ddd"),
            Some(TextFmt::Date {
                strftime: "%a".into()
            })
        );
    }
    #[test]
    fn fixed_decimals() {
        assert_eq!(
            parse("0.00"),
            Some(TextFmt::Num {
                decimals: 2,
                thousands: false,
                percent: false,
                min_int_digits: 1,
                prefix: "".into(),
                suffix: "".into()
            })
        );
    }
    #[test]
    fn thousands() {
        assert_eq!(
            parse("#,##0.00"),
            Some(TextFmt::Num {
                decimals: 2,
                thousands: true,
                percent: false,
                min_int_digits: 1,
                prefix: "".into(),
                suffix: "".into()
            })
        );
        assert!(matches!(
            parse("#,##0"),
            Some(TextFmt::Num {
                decimals: 0,
                thousands: true,
                ..
            })
        ));
    }
    #[test]
    fn percent() {
        assert!(matches!(
            parse("0.0%"),
            Some(TextFmt::Num {
                decimals: 1,
                percent: true,
                ..
            })
        ));
        assert!(matches!(
            parse("0%"),
            Some(TextFmt::Num {
                decimals: 0,
                percent: true,
                ..
            })
        ));
    }
    #[test]
    fn currency_prefix() {
        let Some(TextFmt::Num { prefix, .. }) = parse("$#,##0.00") else {
            panic!()
        };
        assert_eq!(prefix, "$");
    }
    #[test]
    fn leading_zeros() {
        assert!(matches!(
            parse("000"),
            Some(TextFmt::Num {
                min_int_digits: 3,
                ..
            })
        ));
    }
    #[test]
    fn unsupported() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("General"), None);
        assert_eq!(parse("0.0#"), None);
    }
}
