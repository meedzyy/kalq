//! Dashboard parameters: resolve allowed values (running `values: {sql}` once per request),
//! validate viewer-provided values, and build the substitution bindings.
use super::{validate_read_only_sql, Ctx};
use crate::{error::Result, OpError};
use kalq_core::{Dashboard, DashboardParameter, ParamBinding};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Most values a `values: {sql}` parameter may list.
const MAX_VALUES: usize = 10_000;

#[derive(Debug, Clone)]
pub(super) struct Resolved {
    pub def: DashboardParameter,
    pub allowed: Vec<Value>,
    /// Display labels parallel to `allowed` (second column of `values: {sql}`), if any.
    pub labels: Option<Vec<String>>,
    pub default: Value,
}
impl Resolved {
    fn label_of(&self, v: &Value) -> Option<&str> {
        let labels = self.labels.as_ref()?;
        let i = self.allowed.iter().position(|a| a == v)?;
        labels.get(i).map(String::as_str)
    }
    /// Binding with `{{id.label}}` taken from the label column when there is one.
    pub fn binding(&self, v: &Value) -> ParamBinding {
        let mut b = self.def.binding(v);
        if self.labels.is_some() {
            b.label = match v {
                Value::Array(a) => a
                    .iter()
                    .map(|x| {
                        self.label_of(x)
                            .map_or_else(|| kalq_core::value_text(x), str::to_owned)
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                x => self.label_of(x).map_or(b.label, str::to_owned),
            };
        }
        b
    }
}

pub(super) fn resolve(ctx: &Ctx, d: &Dashboard) -> Result<Vec<Resolved>> {
    d.parameters
        .iter()
        .map(|p| {
            let (allowed, labels) = match (p.static_choices(), p.values_sql()) {
                (Some(a), _) => (a, None),
                (None, Some(sql)) => run_values(ctx, &p.id, sql)?,
                (None, None) => (vec![], None),
            };
            let default = p
                .resolve_default(&allowed)
                .map_err(|e| OpError::invalid(kalq_core::invalid_message(e)))?;
            Ok(Resolved {
                def: p.clone(),
                allowed,
                labels,
                default,
            })
        })
        .collect()
}

/// Distinct non-null values of the first column, in query order; a second column, when
/// present, supplies display labels.
fn run_values(ctx: &Ctx, id: &str, sql: &str) -> Result<(Vec<Value>, Option<Vec<String>>)> {
    let sql = sql.trim().trim_end_matches(';');
    validate_read_only_sql(&ctx.engine, sql)
        .map_err(|e| OpError::invalid(format!("parameter '{id}' values: {}", e.message)))?;
    let r = ctx
        .engine
        .query_checked(&format!(
            "SELECT * FROM ({sql}\n) _values LIMIT {}",
            MAX_VALUES + 1
        ))
        .map_err(|e| OpError::invalid(format!("parameter '{id}' values: {e}")))?;
    if r.rows.len() > MAX_VALUES {
        return Err(OpError::invalid(format!(
            "parameter '{id}' values query returns more than {MAX_VALUES} rows"
        )));
    }
    let labelled = r.columns.len() > 1;
    let mut out: Vec<Value> = Vec::with_capacity(r.rows.len());
    let mut labels = vec![];
    let mut seen = std::collections::HashSet::new();
    for row in r.rows {
        let mut cells = row.into_iter();
        let Some(v) = cells.next().filter(|v| !v.is_null()) else {
            continue;
        };
        if seen.insert(v.to_string()) {
            if labelled {
                let l = cells.next().unwrap_or(Value::Null);
                labels.push(if l.is_null() {
                    kalq_core::value_text(&v)
                } else {
                    kalq_core::value_text(&l)
                });
            }
            out.push(v)
        }
    }
    Ok((out, labelled.then_some(labels)))
}

/// Canonical values (provided or default) and their substitution bindings.
pub(super) fn bind(
    resolved: &[Resolved],
    provided: &BTreeMap<String, Value>,
) -> Result<(BTreeMap<String, Value>, BTreeMap<String, ParamBinding>)> {
    if let Some(k) = provided
        .keys()
        .find(|k| !resolved.iter().any(|r| &r.def.id == *k))
    {
        return Err(OpError::invalid(format!(
            "unknown parameter '{k}' for this dashboard"
        )));
    }
    let mut values = BTreeMap::new();
    let mut bindings = BTreeMap::new();
    for r in resolved {
        let v = match provided.get(&r.def.id) {
            Some(v) if !v.is_null() => r
                .def
                .bind(&r.allowed, Some(v))
                .map_err(|e| OpError::invalid(kalq_core::invalid_message(e)))?,
            _ => r.default.clone(),
        };
        bindings.insert(r.def.id.clone(), r.binding(&v));
        values.insert(r.def.id.clone(), v);
    }
    Ok((values, bindings))
}

/// `GET /api/dashboards/{name}/params` shape.
pub(super) fn describe(resolved: &[Resolved]) -> Vec<Value> {
    resolved
        .iter()
        .map(|r| {
            let p = &r.def;
            json!({
                "id": p.id,
                "label": p.display_label(),
                "kind": if p.kind.is_empty() { "select" } else { &p.kind },
                "values": if p.options.is_some() { Value::Null } else { json!(r.allowed) },
                "labels": r.labels,
                "options": p.options,
                "default": r.default,
                "play": p.play,
                "max": p.max,
            })
        })
        .collect()
}
