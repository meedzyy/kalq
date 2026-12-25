//! Per-tile condition planning: Power BI style interaction modes (filter/highlight/none)
//! and relationship-aware qualification of unqualified filter/cross fields.
//! Model metadata (relation -> columns) is loaded at most once per render.
use super::{predicate, source, Ctx, RenderRequest};
use crate::error::Result;
use crate::ops::eval::ErrorCounts;
use kalq_core::{Dashboard, DashboardTile, ParamBinding};
use serde_json::{json, Value};
use std::cell::OnceCell;
use std::collections::BTreeMap;

/// Every queryable relation with its lowercase column names.
pub(super) struct Catalog {
    relations: Vec<(String, String, String, Vec<String>)>,
}
impl Catalog {
    fn load(ctx: &Ctx) -> Option<Self> {
        let r = ctx.engine.query("SELECT table_catalog,table_schema,table_name,column_name FROM information_schema.columns WHERE table_catalog <> 'temp' AND table_schema NOT IN ('information_schema','pg_catalog') ORDER BY 1,2,3,ordinal_position").ok()?;
        let mut relations: Vec<(String, String, String, Vec<String>)> = vec![];
        for row in r.rows {
            let s = |i: usize| row[i].as_str().unwrap_or("").to_owned();
            let (c, sc, n) = (s(0), s(1), s(2));
            if n.starts_with("__") {
                continue;
            }
            match relations.last_mut() {
                Some(last) if last.0 == c && last.1 == sc && last.2 == n => {
                    last.3.push(s(3).to_lowercase())
                }
                _ => relations.push((c, sc, n, vec![s(3).to_lowercase()])),
            }
        }
        Some(Self { relations })
    }
    fn inputs(&self, sql: &str) -> Vec<usize> {
        source::referenced_relations(
            sql,
            self.relations
                .iter()
                .map(|(c, s, n, _)| (c.as_str(), s.as_str(), n.as_str())),
        )
    }
    fn has(&self, i: usize, col: &str) -> bool {
        self.relations[i].3.iter().any(|c| c == col)
    }
    fn base(&self, i: usize) -> &str {
        super::super::base_table_name(&self.relations[i].2)
    }
}

/// Work shared by every tile of one request.
#[derive(Default)]
pub(super) struct Lazy {
    catalog: OnceCell<Option<Catalog>>,
    pub(super) errors: ErrorCounts,
}

#[derive(Debug, Clone, Default)]
pub(super) struct TilePlan {
    pub conds: Vec<(String, String)>,
    pub highlights: Vec<(String, Vec<Value>)>,
    pub notes: Vec<String>,
}

/// Interaction of target tile `t` with clicks on `from`: per-source key, then `*`, then filter.
pub(super) fn mode<'a>(t: &'a DashboardTile, from: Option<&str>) -> &'a str {
    let Some(map) = t.extra.get("interactions").and_then(Value::as_object) else {
        return "filter";
    };
    from.and_then(|f| map.get(f))
        .or_else(|| map.get("*"))
        .and_then(Value::as_str)
        .unwrap_or("filter")
}

enum Resolved {
    Keep,
    Qualified(String),
    Note(String),
}

struct TileInfo<'a> {
    sql: &'a str,
    inputs: OnceCell<Vec<usize>>,
    outputs: OnceCell<Vec<String>>,
}

pub(super) fn plan(
    ctx: &Ctx,
    d: &Dashboard,
    r: &RenderRequest,
    t: &DashboardTile,
    sql: Option<&str>,
    catalog: &Lazy,
    bindings: &BTreeMap<String, ParamBinding>,
) -> Result<TilePlan> {
    let mut out = TilePlan::default();
    let mut items: Vec<(&str, Value, bool, Option<&str>)> = vec![];
    for f in &d.filters {
        if let Some(ids) = f.scope.as_array() {
            if !ids.iter().any(|id| id.as_str() == Some(&t.id)) {
                continue;
            }
        }
        let v = r.filters.get(&f.id).unwrap_or(&f.default);
        let range = matches!(f.kind.as_str(), "range" | "date_range");
        items.push((&f.field, v.clone(), range, None));
    }
    for f in &r.cross {
        if !d.cross_filter || f.from.as_deref() == Some(&t.id) {
            continue;
        }
        match mode(t, f.from.as_deref()) {
            "none" => continue,
            "highlight" => {
                if !f.values.is_empty() {
                    out.highlights.push((f.field.clone(), f.values.clone()));
                }
                continue;
            }
            _ => items.push((&f.field, json!(f.values), false, f.from.as_deref())),
        }
    }
    let info = sql.map(|sql| TileInfo {
        sql,
        inputs: OnceCell::new(),
        outputs: OnceCell::new(),
    });
    for (field, value, range, from) in items {
        let Some(p) = predicate(field, &value, range)? else {
            continue;
        };
        let resolved = match &info {
            Some(info) if !field.contains('.') => {
                resolve(ctx, d, r, info, field, from, catalog, bindings)
            }
            _ => Resolved::Keep,
        };
        match resolved {
            Resolved::Keep => out.conds.push((field.to_owned(), p)),
            Resolved::Qualified(q) => {
                if let Some(p) = predicate(&q, &value, range)? {
                    out.conds.push((q, p))
                }
            }
            Resolved::Note(n) => out.notes.push(n),
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn resolve(
    ctx: &Ctx,
    d: &Dashboard,
    r: &RenderRequest,
    info: &TileInfo,
    field: &str,
    from: Option<&str>,
    catalog: &Lazy,
    bindings: &BTreeMap<String, ParamBinding>,
) -> Resolved {
    let Some(cat) = catalog.catalog.get_or_init(|| Catalog::load(ctx)) else {
        return Resolved::Keep;
    };
    let col = field.to_lowercase();
    let inputs = info.inputs.get_or_init(|| cat.inputs(info.sql));
    if inputs.iter().any(|&i| cat.has(i, &col)) {
        return Resolved::Keep;
    }
    let outputs = info.outputs.get_or_init(|| {
        ctx.engine
            .query(&format!("SELECT * FROM ({}\n) _cols LIMIT 0", info.sql))
            .map(|r| {
                r.columns
                    .into_iter()
                    .map(|c| c.name.to_lowercase())
                    .collect()
            })
            .unwrap_or_default()
    });
    if outputs.iter().any(|c| c == &col) {
        return Resolved::Keep;
    }
    let note = |why: String| Resolved::Note(format!("Not filtered by {field}: {why}"));
    let mut own: Vec<&str> = inputs.iter().map(|&i| cat.base(i)).collect();
    own.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    if own.is_empty() {
        return note("this tile reads no model table".into());
    }
    // 1) the clicked tile's own input table(s) holding the column: the tile on the rendered
    // page (as `render` picks it), with this request's parameter values substituted.
    let page = d
        .pages
        .iter()
        .find(|p| r.page.as_ref().is_none_or(|id| id == &p.id));
    let from_source: Vec<&str> = from
        .and_then(|id| page.and_then(|p| p.tiles.iter().find(|t| t.id == id)))
        .and_then(|t| super::substituted_tile(ctx, t, bindings).ok())
        .and_then(|t| super::chart(ctx, &t).ok())
        .map(|source| {
            cat.inputs(&source.sql)
                .into_iter()
                .filter(|&i| cat.has(i, &col))
                .map(|i| cat.base(i))
                .collect()
        })
        .unwrap_or_default();
    // 2) any model table holding the column.
    let model_wide: Vec<&str> = (0..cat.relations.len())
        .filter(|&i| cat.has(i, &col))
        .map(|i| cat.base(i))
        .collect();
    let rels = &ctx.project.relationships;
    let mut errors = vec![];
    let mut tried: Vec<&str> = vec![];
    for candidates in [dedup(from_source, &own), dedup(model_wide, &own)] {
        if candidates.is_empty() {
            continue;
        }
        let reachable: Vec<&str> = candidates
            .iter()
            .copied()
            .filter(|c| {
                own.iter().any(
                    |o| match super::super::model::filter_reachable(rels, o, c) {
                        Ok(r) => r,
                        Err(e) => {
                            errors.push(e.message);
                            false
                        }
                    },
                )
            })
            .collect();
        match reachable.as_slice() {
            [one] => return Resolved::Qualified(format!("{one}.{field}")),
            [] if tried.is_empty() => tried = candidates,
            [] => {}
            many => {
                return note(format!(
                    "ambiguous, several related tables have it ({})",
                    many.join(", ")
                ))
            }
        }
    }
    if let Some(e) = errors.first() {
        return note(e.clone());
    }
    if tried.is_empty() {
        return note("no model table has this column".into());
    }
    if tried.len() > 3 {
        return note(format!(
            "no relationship to {} or {} other tables",
            tried[..2].join(", "),
            tried.len() - 2
        ));
    }
    note(format!("no relationship to {}", tried.join(", ")))
}

/// Case-insensitive dedup that also drops the tile's own input tables.
fn dedup<'a>(mut v: Vec<&'a str>, own: &[&str]) -> Vec<&'a str> {
    let mut seen: Vec<String> = vec![];
    v.retain(|n| {
        let k = n.to_lowercase();
        let fresh = !seen.contains(&k) && !own.iter().any(|o| o.eq_ignore_ascii_case(n));
        seen.push(k);
        fresh
    });
    v
}
