//! Human-friendly rendering: aligned, width-truncated tables and value trees.

use serde_json::Value;

pub fn terminal_width() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|w| *w >= 20)
        .unwrap_or(120)
}

pub fn fmt_cell(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::String(s) => s.replace(['\n', '\r', '\t'], " "),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn truncate(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n <= w {
        s.to_string()
    } else if w <= 1 {
        s.chars().take(w).collect()
    } else {
        let mut t: String = s.chars().take(w - 1).collect();
        t.push('…');
        t
    }
}

/// Render an aligned table; numbers right-aligned, everything else left-aligned.
pub fn table(columns: &[String], rows: &[Vec<Value>], max_width: usize) -> String {
    if columns.is_empty() {
        return String::new();
    }
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            (0..columns.len())
                .map(|i| r.get(i).map(fmt_cell).unwrap_or_default())
                .collect()
        })
        .collect();
    let mut widths: Vec<usize> = columns.iter().map(|c| c.chars().count()).collect();
    for r in &cells {
        for (i, c) in r.iter().enumerate() {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    // cap any single column, then shrink widest columns until the line fits
    for w in widths.iter_mut() {
        *w = (*w).min(60);
    }
    let sep = 2;
    let total = |w: &[usize]| w.iter().sum::<usize>() + sep * w.len().saturating_sub(1);
    while total(&widths) > max_width {
        let (i, &m) = widths.iter().enumerate().max_by_key(|(_, w)| **w).unwrap();
        if m <= 6 {
            break;
        }
        widths[i] = m - 1;
    }
    let numeric: Vec<bool> = (0..columns.len())
        .map(|i| {
            rows.iter()
                .filter_map(|r| r.get(i))
                .filter(|v| !v.is_null())
                .all(|v| v.is_number())
                && rows.iter().any(|r| r.get(i).is_some_and(|v| v.is_number()))
        })
        .collect();
    let line = |vals: &[String], align_num: bool| -> String {
        let parts: Vec<String> = vals
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let t = truncate(v, widths[i]);
                let pad = widths[i].saturating_sub(t.chars().count());
                if align_num && numeric[i] {
                    format!("{}{}", " ".repeat(pad), t)
                } else {
                    format!("{}{}", t, " ".repeat(pad))
                }
            })
            .collect();
        parts.join("  ").trim_end().to_string()
    };
    let mut out = String::new();
    out.push_str(&line(columns, true));
    out.push('\n');
    out.push_str(
        &widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("  "),
    );
    out.push('\n');
    for r in &cells {
        out.push_str(&line(r, true));
        out.push('\n');
    }
    out
}

/// Generic pretty printer for result structs (key: value tree; arrays of objects as tables).
pub fn tree(v: &Value) -> String {
    let mut out = String::new();
    write_tree(v, 0, &mut out);
    out
}

fn scalar_str(v: &Value) -> String {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => format!("{}", (f * 1e9).round() / 1e9),
            _ => n.to_string(),
        },
        other => fmt_cell(other),
    }
}

fn write_tree(v: &Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                match val {
                    Value::Object(_) => {
                        out.push_str(&format!("{pad}{k}:\n"));
                        write_tree(val, indent + 2, out);
                    }
                    Value::Array(a) if a.iter().all(|x| x.is_object()) && !a.is_empty() => {
                        out.push_str(&format!("{pad}{k}:\n"));
                        write_tree(val, indent + 2, out);
                    }
                    Value::Array(a) if a.iter().all(|x| x.is_array()) && !a.is_empty() => {
                        out.push_str(&format!("{pad}{k}:\n"));
                        write_tree(val, indent + 2, out);
                    }
                    Value::Array(a) => {
                        let items: Vec<String> = a.iter().map(scalar_str).collect();
                        out.push_str(&format!("{pad}{k}: [{}]\n", items.join(", ")));
                    }
                    other => out.push_str(&format!("{pad}{k}: {}\n", scalar_str(other))),
                }
            }
        }
        Value::Array(a) if !a.is_empty() && a.iter().all(|x| x.is_object()) => {
            let cols: Vec<String> = a[0].as_object().unwrap().keys().cloned().collect();
            let rows: Vec<Vec<Value>> = a
                .iter()
                .map(|o| {
                    cols.iter()
                        .map(|c| match o.get(c) {
                            Some(Value::Number(n)) if n.is_f64() => {
                                Value::from((n.as_f64().unwrap() * 1e6).round() / 1e6)
                            }
                            Some(x) => x.clone(),
                            None => Value::Null,
                        })
                        .collect()
                })
                .collect();
            for l in table(&cols, &rows, terminal_width().saturating_sub(indent)).lines() {
                out.push_str(&format!("{pad}{l}\n"));
            }
        }
        Value::Array(a) => {
            for x in a {
                if x.is_array() {
                    let items: Vec<String> = x.as_array().unwrap().iter().map(scalar_str).collect();
                    out.push_str(&format!("{pad}[{}]\n", items.join(", ")));
                } else {
                    out.push_str(&format!("{pad}{}\n", scalar_str(x)));
                }
            }
        }
        other => out.push_str(&format!("{pad}{}\n", scalar_str(other))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aligns_numbers_right() {
        let t = table(
            &["name".into(), "n".into()],
            &[vec![json!("a"), json!(5)], vec![json!("bbb"), json!(100)]],
            80,
        );
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines[0], "name    n");
        assert_eq!(lines[2], "a       5");
        assert_eq!(lines[3], "bbb   100");
    }

    #[test]
    fn truncates_to_width() {
        let long = "x".repeat(200);
        let t = table(&["c".into()], &[vec![json!(long)]], 30);
        assert!(t.lines().all(|l| l.chars().count() <= 30));
        assert!(t.contains('…'));
    }

    #[test]
    fn null_renders() {
        assert_eq!(fmt_cell(&Value::Null), "NULL");
    }

    #[test]
    fn tree_prints_nested() {
        let s = tree(&json!({"a": 1, "b": {"c": [1,2]}}));
        assert!(s.contains("a: 1"));
        assert!(s.contains("  c: [1, 2]"));
    }
}
