//! Resolve qualified relation references to connection-local filtered views.
//! Token spans preserve user SQL verbatim, including comments and string literals.
#[derive(Debug)]
struct Token {
    start: usize,
    end: usize,
    word: String,
}
fn tokens(sql: &str) -> Vec<Token> {
    let b = sql.as_bytes();
    let mut i = 0;
    let mut out = vec![];
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"--") {
            while i < b.len() && b[i] != b'\n' {
                i += 1
            }
            continue;
        }
        if b[i..].starts_with(b"/*") {
            i += 2;
            let mut depth = 1;
            while i < b.len() && depth > 0 {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2
                } else {
                    i += 1
                }
            }
            continue;
        }
        let start = i;
        if b[i] == b'\'' || b[i] == b'"' {
            let quote = b[i];
            i += 1;
            while i < b.len() {
                if b[i] == quote {
                    i += 1;
                    if i < b.len() && b[i] == quote {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1
            }
            let word = if quote == b'"' {
                sql[start + 1..i - 1].replace("\"\"", "\"").to_lowercase()
            } else {
                String::new()
            };
            out.push(Token {
                start,
                end: i,
                word,
            });
            continue;
        }
        if b[i] == b'$' {
            let mut end = i + 1;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                end += 1
            }
            if end < b.len() && b[end] == b'$' {
                let delimiter = &sql[i..=end];
                if let Some(close) = sql[end + 1..].find(delimiter) {
                    i = end + 1 + close + delimiter.len();
                    out.push(Token {
                        start,
                        end: i,
                        word: String::new(),
                    });
                    continue;
                }
            }
        }
        if b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] >= 128 {
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] >= 128) {
                i += 1
            }
        } else {
            i += 1
        }
        out.push(Token {
            start,
            end: i,
            word: sql[start..i].to_lowercase(),
        });
    }
    out
}
/// (catalog, schema, original relation name, local view name).
pub(super) fn localize(sql: &str, relations: &[(String, String, String, String)]) -> String {
    localize_impl(sql, relations, false)
}
pub(super) fn localize_all(sql: &str, relations: &[(String, String, String, String)]) -> String {
    localize_impl(sql, relations, true)
}
fn localize_impl(sql: &str, relations: &[(String, String, String, String)], bare: bool) -> String {
    let t = tokens(sql);
    let mut edits = vec![];
    let mut i = 0;
    while i < t.len() {
        let mut found = false;
        for (catalog, schema, name, local) in relations {
            let mut choices = vec![
                vec![catalog.as_str(), schema.as_str(), name.as_str()],
                vec![schema.as_str(), name.as_str()],
            ];
            if bare {
                choices.push(vec![name.as_str()]);
            }
            for parts in choices {
                let len = parts.len() * 2 - 1;
                if i + len > t.len() {
                    continue;
                }
                if !parts.iter().enumerate().all(|(j, p)| {
                    t[i + j * 2].word.eq_ignore_ascii_case(p)
                        && (j == 0 || t[i + j * 2 - 1].word == ".")
                }) {
                    continue;
                }
                let before = i.checked_sub(1).map(|j| t[j].word.as_str()).unwrap_or("");
                let after = t.get(i + len).map(|t| t.word.as_str()).unwrap_or("");
                if after == "." {
                    edits.push((
                        t[i].start,
                        t[i + len - 1].end,
                        kalq_engine::quote_ident(name),
                    ));
                } else if matches!(before, "from" | "join" | ",") {
                    let alias = after != "as"
                        && (after.is_empty()
                            || matches!(
                                after,
                                "where"
                                    | "group"
                                    | "order"
                                    | "having"
                                    | "qualify"
                                    | "limit"
                                    | "offset"
                                    | "join"
                                    | "inner"
                                    | "left"
                                    | "right"
                                    | "full"
                                    | "cross"
                                    | "on"
                                    | "using"
                                    | "union"
                                    | "except"
                                    | "intersect"
                                    | ")"
                                    | ","
                                    | ";"
                                    | "pivot"
                                    | "unpivot"
                                    | "window"
                                    | "sample"
                                    | "tablesample"
                            ));
                    let replacement = if alias {
                        format!(
                            "{} AS {}",
                            kalq_engine::quote_ident(local),
                            kalq_engine::quote_ident(name)
                        )
                    } else {
                        kalq_engine::quote_ident(local)
                    };
                    edits.push((t[i].start, t[i + len - 1].end, replacement));
                } else {
                    continue;
                }
                i += len;
                found = true;
                break;
            }
            if found {
                break;
            }
        }
        if !found {
            i += 1
        }
    }
    let mut out = sql.to_string();
    for (start, end, replacement) in edits.into_iter().rev() {
        out.replace_range(start..end, &replacement)
    }
    out
}

pub(super) fn references_relation(sql: &str, catalog: &str, schema: &str, name: &str) -> bool {
    references_in(&tokens(sql), catalog, schema, name)
}
/// Indices of `relations` (catalog, schema, name) referenced by `sql`; tokenizes once.
pub(super) fn referenced_relations<'a>(
    sql: &str,
    relations: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<usize> {
    let t = tokens(sql);
    relations
        .enumerate()
        .filter(|(_, (c, s, n))| references_in(&t, c, s, n))
        .map(|(i, _)| i)
        .collect()
}
fn references_in(t: &[Token], catalog: &str, schema: &str, name: &str) -> bool {
    t.iter().enumerate().any(|(i, token)| {
        if !matches!(token.word.as_str(), "from" | "join" | ",") {
            return false;
        }
        [vec![name], vec![schema, name], vec![catalog, schema, name]]
            .iter()
            .any(|parts| {
                parts.iter().enumerate().all(|(j, p)| {
                    t.get(i + 1 + j * 2)
                        .is_some_and(|t| t.word.eq_ignore_ascii_case(p))
                        && (j == 0 || t.get(i + j * 2).is_some_and(|t| t.word == "."))
                }) && !t.get(i + parts.len() * 2).is_some_and(|t| t.word == ".")
            })
    })
}
