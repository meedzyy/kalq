//! Persistent relationship model and SQL planning shared by CLI, MCP, and Studio.
use super::Ctx;
use crate::{OpError, Result};
use kalq_engine::quote_ident;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub use kalq_core::{ModelPosition as Pos, Relationship as Rel, RelationshipEnd as End};
#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    relationships: Vec<Rel>,
    #[serde(default)]
    model_layout: BTreeMap<String, Pos>,
}
fn load(ctx: &Ctx) -> Stored {
    Stored {
        relationships: ctx.project.relationships.clone(),
        model_layout: ctx.project.model_layout.clone(),
    }
}
fn save(ctx: &mut Ctx, s: &Stored) -> Result<()> {
    ctx.ensure_writable("save model")?;
    let mut project = ctx.project.clone();
    project.relationships = s.relationships.clone();
    project.model_layout = s.model_layout.clone();
    project.save()?;
    ctx.project = project;
    Ok(())
}
/// Import the obsolete Studio sidecar once; YAML values take precedence on conflicts.
pub(super) fn migrate(ctx: &mut Ctx) -> Result<()> {
    let path = ctx.project.dir.join(".kalq-model.json");
    if !path.exists() || ctx.read_only {
        return Ok(());
    }
    let old: Stored = serde_json::from_slice(&std::fs::read(&path)?)?;
    let mut s = load(ctx);
    for r in old.relationships {
        if !s.relationships.iter().any(|existing| existing.id == r.id) {
            s.relationships.push(r);
        }
    }
    for (name, position) in old.model_layout {
        s.model_layout.entry(name).or_insert(position);
    }
    save(ctx, &s)?;
    std::fs::remove_file(path)?;
    Ok(())
}

// ------------------------------------------------------------------ tables

struct TableMeta {
    name: String,
    kind: &'static str,
    columns: Vec<(String, String)>,
}

fn type_class(ty: &str) -> &'static str {
    let t = ty.to_ascii_uppercase();
    if t.starts_with("BOOL") {
        "bool"
    } else if t.contains("TIMESTAMP") || t.starts_with("DATE") || t.starts_with("TIME") {
        "date"
    } else if t.starts_with("DECIMAL")
        || t.starts_with("NUMERIC")
        || matches!(
            t.as_str(),
            "BIGINT"
                | "INTEGER"
                | "INT"
                | "SMALLINT"
                | "TINYINT"
                | "HUGEINT"
                | "UBIGINT"
                | "UINTEGER"
                | "USMALLINT"
                | "UTINYINT"
                | "DOUBLE"
                | "FLOAT"
                | "REAL"
        )
    {
        "number"
    } else {
        "text"
    }
}

fn is_float(ty: &str) -> bool {
    let t = ty.to_ascii_uppercase();
    t == "DOUBLE" || t == "FLOAT" || t == "REAL"
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Name heuristic for "looks like a key" columns.
fn key_guess(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "id"
        || n == "code"
        || n == "key"
        || n.ends_with("_id")
        || n.ends_with(" id")
        || n.ends_with("_key")
        || n.ends_with(" key")
        || n.ends_with("_code")
        || n.ends_with(" code")
        || n.ends_with("_sk")
        || n.starts_with("iso")
        || (name.ends_with("ID") && name.len() > 2)
}

fn collect_tables(ctx: &Ctx) -> Result<Vec<TableMeta>> {
    let result=ctx.engine.query("SELECT table_name,column_name,data_type FROM information_schema.columns WHERE table_catalog != 'temp' AND table_schema NOT IN ('information_schema','pg_catalog') ORDER BY table_name,ordinal_position")?;
    let mut tables: BTreeMap<String, TableMeta> = BTreeMap::new();
    for row in result.rows {
        let name = row[0].as_str().unwrap_or("");
        if name.starts_with("__") {
            continue;
        }
        let kind = if ctx.project.tables.iter().any(|t| t.name == name) {
            "table"
        } else if ctx.project.views.iter().any(|v| v.name == name) {
            "view"
        } else {
            "calc"
        };
        tables
            .entry(name.into())
            .or_insert_with(|| TableMeta {
                name: name.into(),
                kind,
                columns: vec![],
            })
            .columns
            .push((
                row[1].as_str().unwrap_or("").into(),
                row[2].as_str().unwrap_or("").into(),
            ));
    }
    Ok(tables.into_values().collect())
}

fn find_table<'a>(tables: &'a [TableMeta], name: &str) -> Option<&'a TableMeta> {
    tables.iter().find(|t| t.name.eq_ignore_ascii_case(name))
}

fn find_col<'a>(t: &'a TableMeta, col: &str) -> Option<&'a (String, String)> {
    t.columns.iter().find(|c| c.0.eq_ignore_ascii_case(col))
}

fn rel_broken(tables: &[TableMeta], r: &Rel) -> bool {
    let ok =
        |e: &End| find_table(tables, &e.table).is_some_and(|t| find_col(t, &e.column).is_some());
    !(ok(&r.from) && ok(&r.to))
}

pub fn model(ctx: &Ctx) -> Result<Value> {
    let tables = collect_tables(ctx)?;
    let st = load(ctx);
    let tj: Vec<Value> = tables
        .iter()
        .map(|t| {
            let cols: Vec<Value> = t
                .columns
                .iter()
                .map(|(n, ty)| {
                    json!({"name": n, "type": ty, "class": type_class(ty), "is_key_guess": key_guess(n) && !is_float(ty)})
                })
                .collect();
            json!({"name": t.name, "kind": t.kind, "rows": ctx.engine.describe(&t.name).ok().map(|i|i.row_count), "columns": cols})
        })
        .collect();
    let rels: Vec<Value> = st
        .relationships
        .iter()
        .map(|r| {
            let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
            if rel_broken(&tables, r) {
                v["broken"] = json!(true);
            }
            v
        })
        .collect();
    Ok(json!({"tables": tj, "relationships": rels, "layout": st.model_layout}))
}

// ------------------------------------------------------------------ analysis

struct Analysis {
    from_rows: u64,
    from_distinct: u64,
    to_rows: u64,
    to_distinct: u64,
    orphans: u64,
    from_nulls: u64,
}

fn analyze_sql(ft: &str, fc: &str, tt: &str, tc: &str) -> String {
    let a = format!("SELECT {} AS k FROM {}", quote_ident(fc), ft);
    let b = format!("SELECT {} AS k FROM {}", quote_ident(tc), tt);
    format!(
        "WITH a AS ({a}), b AS ({b}), bk AS (SELECT DISTINCT k FROM b WHERE k IS NOT NULL) \
         SELECT (SELECT COUNT(k) FROM a), (SELECT COUNT(DISTINCT k) FROM a), \
         (SELECT COUNT(k) FROM b), (SELECT COUNT(DISTINCT k) FROM b), \
         (SELECT COUNT(*) FROM a WHERE k IS NOT NULL AND k NOT IN (SELECT k FROM bk)), \
         (SELECT COUNT(*) FROM a WHERE k IS NULL)"
    )
}

fn analyze(ctx: &Ctx, ft: &str, fc: &str, tt: &str, tc: &str) -> Result<Analysis> {
    analysis_query(
        ctx,
        &analyze_sql(&ctx.table_ref(ft), fc, &ctx.table_ref(tt), tc),
    )
}
fn analysis_query(ctx: &Ctx, sql: &str) -> Result<Analysis> {
    let q = ctx.engine.query(sql)?;
    let row = q
        .rows
        .first()
        .ok_or_else(|| OpError::new("internal", "empty analysis"))?;
    let n = |i: usize| {
        row.get(i)
            .and_then(|v| v.as_u64().or_else(|| v.as_i64().map(|x| x as u64)))
            .unwrap_or(0)
    };
    Ok(Analysis {
        from_rows: n(0),
        from_distinct: n(1),
        to_rows: n(2),
        to_distinct: n(3),
        orphans: n(4),
        from_nulls: n(5),
    })
}

fn detect(a: &Analysis) -> &'static str {
    let fu = a.from_rows == a.from_distinct;
    let tu = a.to_rows == a.to_distinct;
    match (fu, tu) {
        (true, true) => "one_to_one",
        (false, true) => "many_to_one",
        (true, false) => "one_to_many",
        (false, false) => "many_to_many",
    }
}

fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            o.extend(c.to_lowercase());
        } else if !o.ends_with('_') {
            o.push('_');
        }
    }
    o.trim_matches('_').to_string()
}

fn unique_id(st: &Stored, base: &str) -> String {
    let base = if base.is_empty() {
        "rel".to_string()
    } else {
        base.to_string()
    };
    let mut id = base.clone();
    let mut i = 2;
    while st.relationships.iter().any(|r| r.id == id) {
        id = format!("{base}_{i}");
        i += 1;
    }
    id
}

fn canon(tables: &[TableMeta], e: &End) -> Result<(End, String)> {
    let t = find_table(tables, &e.table)
        .ok_or_else(|| OpError::invalid(format!("table '{}' not found", e.table)))?;
    let c = find_col(t, &e.column).ok_or_else(|| {
        OpError::invalid(format!("column '{}' not found in '{}'", e.column, t.name))
    })?;
    Ok((
        End {
            table: t.name.clone(),
            column: c.0.clone(),
        },
        c.1.clone(),
    ))
}

fn check_enums(r: &Rel) -> Result<()> {
    if !["many_to_one", "one_to_one", "many_to_many"].contains(&r.cardinality.as_str()) {
        return Err(OpError::invalid(
            "cardinality must be many_to_one, one_to_one or many_to_many",
        ));
    }
    if !["single", "both"].contains(&r.cross_filter.as_str()) {
        return Err(OpError::invalid("cross_filter must be single or both"));
    }
    Ok(())
}

/// Validate + analyse a candidate relationship. Returns the normalised relationship (possibly
/// re-oriented), the analysis JSON, and any competing active paths. Does not persist.
fn prepare(
    ctx: &Ctx,
    st: &Stored,
    mut r: Rel,
    ignore_id: Option<&str>,
    id_hint: Option<&str>,
) -> Result<(Rel, Value, Vec<Vec<String>>)> {
    check_enums(&r)?;
    r.role = r
        .role
        .take()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let tables = collect_tables(ctx)?;
    let (from, fty) = canon(&tables, &r.from)?;
    let (to, tty) = canon(&tables, &r.to)?;
    if from.table.eq_ignore_ascii_case(&to.table) {
        return Err(OpError::invalid(
            "a relationship must connect two different tables",
        ));
    }
    r.from = from;
    r.to = to;
    let mut warnings: Vec<String> = vec![];
    if type_class(&fty) != type_class(&tty) {
        return Err(OpError::invalid(format!(
            "incompatible column types ({fty} vs {tty})"
        )));
    }
    let mut a = analyze(
        ctx,
        &r.from.table,
        &r.from.column,
        &r.to.table,
        &r.to.column,
    )?;
    let mut detected = detect(&a);
    let mut swapped = false;
    if detected == "one_to_many" {
        // Orient so the "many" side is `from`.
        std::mem::swap(&mut r.from, &mut r.to);
        a = analyze(
            ctx,
            &r.from.table,
            &r.from.column,
            &r.to.table,
            &r.to.column,
        )?;
        detected = detect(&a);
        swapped = true;
        warnings.push("re-oriented so the 'many' side is the source".into());
    }
    if r.cardinality != detected && !(swapped && r.cardinality == "many_to_one") {
        warnings.push(format!(
            "data looks {} but this is set to {}",
            detected.replace('_', " "),
            r.cardinality.replace('_', " ")
        ));
    }
    if r.id.is_empty() {
        let default_base = match r.role.as_deref() {
            Some(role) => format!("{}_{}_{}", r.from.table, r.to.table, role),
            None => format!("{}_{}", r.from.table, r.to.table),
        };
        r.id = unique_id(st, &slug(id_hint.unwrap_or(&default_base)));
    }
    // Multi-hop ambiguity detection over active edges honoring filter direction.
    let others: Vec<_> = st
        .relationships
        .iter()
        .filter(|o| Some(o.id.as_str()) != ignore_id)
        .cloned()
        .collect();
    let mut competing_paths: Vec<Vec<String>> = vec![];
    let mut introduced_ambs: Vec<Value> = vec![];
    if r.active {
        let mut candidate = others.clone();
        candidate.push(r.clone());
        let all_ambs = ambiguities(&candidate);
        for amb in all_ambs {
            let involves_r = amb["paths"].as_array().is_some_and(|ps| {
                ps.iter().any(|p| {
                    p.as_array()
                        .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(&r.id)))
                })
            });
            if involves_r {
                if let Some(ps) = amb["paths"].as_array() {
                    for p in ps {
                        if let Some(ids) = p.as_array() {
                            let path: Vec<String> = ids
                                .iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect();
                            if !path.is_empty() && !competing_paths.contains(&path) {
                                competing_paths.push(path);
                            }
                        }
                    }
                }
                introduced_ambs.push(amb);
            }
        }
    }
    let ambiguous = !competing_paths.is_empty();
    if ambiguous {
        r.active = false;
        let desc = competing_paths
            .iter()
            .map(|p| p.join(" -> "))
            .collect::<Vec<_>>()
            .join(" | ");
        warnings.push(format!(
            "active relationship creates ambiguous path ({desc}); this one is saved inactive"
        ));
    }
    if a.orphans > 0 {
        warnings.push(format!(
            "{} row(s) have a key with no match in {}",
            a.orphans, r.to.table
        ));
    }
    let analysis = json!({
        "detected_cardinality": detected,
        "swapped": swapped,
        "orphans": a.orphans,
        "from_rows": a.from_rows,
        "from_distinct": a.from_distinct,
        "from_nulls": a.from_nulls,
        "to_rows": a.to_rows,
        "to_distinct": a.to_distinct,
        "ambiguous": ambiguous,
        "competing_paths": competing_paths,
        "ambiguities": introduced_ambs,
        "warnings": warnings,
    });
    Ok((r, analysis, competing_paths))
}

pub fn relationship_add(ctx: &mut Ctx, body: &Value) -> Result<Value> {
    let dry = body
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut r: Rel = serde_json::from_value(body.clone())
        .map_err(|e| OpError::invalid(format!("bad relationship: {e}")))?;
    if body.get("cardinality").is_none() {
        // Unspecified: use what the data says.
        let tables = collect_tables(ctx)?;
        let (f, _) = canon(&tables, &r.from)?;
        let (t, _) = canon(&tables, &r.to)?;
        let a = analyze(ctx, &f.table, &f.column, &t.table, &t.column)?;
        r.cardinality = match detect(&a) {
            "one_to_many" => "many_to_one",
            d => d,
        }
        .into();
    }
    let mut st = load(ctx);
    let same = |o: &Rel, r: &Rel| {
        o.from.table.eq_ignore_ascii_case(&r.from.table)
            && o.from.column.eq_ignore_ascii_case(&r.from.column)
            && o.to.table.eq_ignore_ascii_case(&r.to.table)
            && o.to.column.eq_ignore_ascii_case(&r.to.column)
    };
    let existing = st
        .relationships
        .iter()
        .find(|o| same(o, &r))
        .map(|o| o.id.clone());
    let id_hint = body
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    r.id.clear();
    let (r, analysis, competing_paths) = prepare(ctx, &st, r, existing.as_deref(), id_hint)?;
    let existing = existing.or_else(|| {
        st.relationships
            .iter()
            .find(|o| same(o, &r))
            .map(|o| o.id.clone())
    });
    if existing.is_some() && !dry {
        return Err(OpError::invalid("that relationship already exists"));
    }
    if !dry {
        st.relationships.push(r.clone());
        save(ctx, &st)?;
    }
    Ok(json!({
        "relationship": r,
        "analysis": analysis,
        "competing_paths": competing_paths,
        "saved": !dry,
        "exists": existing.is_some(),
    }))
}

pub fn relationship_update(ctx: &mut Ctx, id: &str, patch: &Value) -> Result<Value> {
    let mut st = load(ctx);
    let idx = st
        .relationships
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| OpError::new("not_found", format!("relationship '{id}' not found")))?;
    let mut cur = serde_json::to_value(&st.relationships[idx]).map_err(OpError::from)?;
    if let (Some(c), Some(p)) = (cur.as_object_mut(), patch.as_object()) {
        for (k, v) in p {
            if matches!(
                k.as_str(),
                "from" | "to" | "cardinality" | "cross_filter" | "active" | "role"
            ) {
                c.insert(k.clone(), v.clone());
            }
        }
    }
    let r: Rel =
        serde_json::from_value(cur).map_err(|e| OpError::invalid(format!("bad patch: {e}")))?;
    let activating = r.active && !st.relationships[idx].active;
    let (r, analysis, competing_paths) = prepare(ctx, &st, r, Some(id), Some(id))?;
    if activating && !r.active {
        let desc = competing_paths
            .iter()
            .map(|p| p.join(" -> "))
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(OpError::invalid(format!(
            "another active relationship path already connects these tables (competing paths: {desc}); deactivate it first"
        )));
    }
    st.relationships[idx] = r.clone();
    save(ctx, &st)?;
    Ok(json!({
        "relationship": r,
        "analysis": analysis,
        "competing_paths": competing_paths,
    }))
}

pub fn relationship_delete(ctx: &mut Ctx, id: &str) -> Result<Value> {
    let mut st = load(ctx);
    let n = st.relationships.len();
    st.relationships.retain(|r| r.id != id);
    if st.relationships.len() == n {
        return Err(OpError::new(
            "not_found",
            format!("relationship '{id}' not found"),
        ));
    }
    save(ctx, &st)?;
    Ok(json!({"deleted": id}))
}

pub fn layout_save(ctx: &mut Ctx, positions: &Value) -> Result<Value> {
    let m = positions
        .as_object()
        .ok_or_else(|| OpError::invalid("layout must be an object of {table: {x, y}}"))?;
    let mut st = load(ctx);
    for (name, p) in m {
        if p.is_null() {
            st.model_layout.remove(name);
            continue;
        }
        let (x, y) = (p["x"].as_f64(), p["y"].as_f64());
        match (x, y) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                st.model_layout.insert(
                    name.clone(),
                    Pos {
                        x: x.round(),
                        y: y.round(),
                    },
                );
            }
            _ => return Err(OpError::invalid(format!("bad position for '{name}'"))),
        }
    }
    save(ctx, &st)?;
    Ok(json!({"layout": st.model_layout}))
}

// ------------------------------------------------------------------ suggestions

struct Samples<'a> {
    ctx: &'a Ctx,
    names: Vec<String>,
}
impl Drop for Samples<'_> {
    fn drop(&mut self) {
        for name in &self.names {
            let _ = self
                .ctx
                .engine
                .exec(&format!("DROP TABLE IF EXISTS {}", quote_ident(name)));
        }
    }
}
pub fn relationships_suggest(ctx: &Ctx) -> Result<Value> {
    let tables = collect_tables(ctx)?;
    let st = load(ctx);
    let mut samples = std::collections::HashMap::new();
    let mut cleanup = Samples { ctx, names: vec![] };
    for t in &tables {
        for c in &t.columns {
            if !key_guess(&c.0) || is_float(&c.1) || type_class(&c.1) == "bool" {
                continue;
            }
            let sample = format!("__kalq_model_sample_{}", cleanup.names.len());
            ctx.engine.exec(&format!("CREATE TEMP TABLE {} AS SELECT {} AS k FROM {} USING SAMPLE 2048 ROWS (reservoir, 42)",quote_ident(&sample),quote_ident(&c.0),ctx.table_ref(&t.name)))?;
            cleanup.names.push(sample.clone());
            let sql = format!(
                "SELECT count(k),count(DISTINCT k),count(*)-count(k) FROM {}",
                quote_ident(&sample)
            );
            let q = ctx.engine.query(&sql)?;
            let row = &q.rows[0];
            let n = |i: usize| row[i].as_u64().unwrap_or(0);
            samples.insert((t.name.clone(), c.0.clone()), (n(0), n(1), n(2), sample));
        }
    }
    let mut out: Vec<(f64, Value)> = vec![];
    let mut seen_pairs: HashSet<(usize, usize, usize, usize)> = HashSet::new();
    for (i, ta) in tables.iter().enumerate() {
        for (j, tb) in tables.iter().enumerate() {
            if j <= i {
                continue;
            }
            for (ci, ca) in ta.columns.iter().enumerate() {
                if is_float(&ca.1) {
                    continue;
                }
                for (cj, cb) in tb.columns.iter().enumerate() {
                    if is_float(&cb.1) || type_class(&ca.1) == "bool" || type_class(&cb.1) == "bool"
                    {
                        continue;
                    }
                    let (na, nb) = (norm(&ca.0), norm(&cb.0));
                    let ta_n = norm(ta.name.trim_end_matches("__calc"));
                    let tb_n = norm(tb.name.trim_end_matches("__calc"));
                    let stem = |t: &str| t.trim_end_matches('s').to_string();
                    // Name score: same name, or `<table>_id` ↔ `id`.
                    let (name_score, reason) = if na == nb && key_guess(&ca.0) {
                        (1.0, format!("same key-like name '{}'", ca.0))
                    } else if na == nb && na.len() > 3 {
                        (0.7, format!("same column name '{}'", ca.0))
                    } else if nb == "id"
                        && na.ends_with("id")
                        && na.len() > 2
                        && stem(&ta_n) != stem(&tb_n)
                        && stem(&na[..na.len() - 2]) == stem(&tb_n)
                    {
                        (0.95, format!("'{}' references {}.id", ca.0, tb.name))
                    } else if na == "id"
                        && nb.ends_with("id")
                        && nb.len() > 2
                        && stem(&nb[..nb.len() - 2]) == stem(&ta_n)
                    {
                        (0.95, format!("'{}' references {}.id", cb.0, ta.name))
                    } else {
                        continue;
                    };
                    if type_class(&ca.1) != type_class(&cb.1) {
                        continue;
                    }
                    if !seen_pairs.insert((i, j, ci, cj)) {
                        continue;
                    }
                    let Some(&(ar, ad, an, _)) = samples.get(&(ta.name.clone(), ca.0.clone()))
                    else {
                        continue;
                    };
                    let Some(&(br, bd, bn, _)) = samples.get(&(tb.name.clone(), cb.0.clone()))
                    else {
                        continue;
                    };
                    if ar == 0
                        || br == 0
                        || ar * 2 < ar + an
                        || br * 2 < br + bn
                        || (ar != ad && br != bd)
                    {
                        continue;
                    }
                    let a = Analysis {
                        from_rows: ar,
                        from_distinct: ad,
                        to_rows: br,
                        to_distinct: bd,
                        orphans: 0,
                        from_nulls: an,
                    };
                    if a.from_rows == 0 || a.to_rows == 0 {
                        continue;
                    }
                    // `from` = many side.
                    let det = detect(&a);
                    let (from, to, a2, card) = match det {
                        "one_to_many" => {
                            let a2 = Analysis {
                                from_rows: br,
                                from_distinct: bd,
                                to_rows: ar,
                                to_distinct: ad,
                                orphans: 0,
                                from_nulls: bn,
                            };
                            ((&tb.name, &cb.0), (&ta.name, &ca.0), a2, "many_to_one")
                        }
                        d => ((&ta.name, &ca.0), (&tb.name, &cb.0), a, d),
                    };
                    // High-null / high-cardinality junk guard.
                    let nn_ratio =
                        a2.from_rows as f64 / (a2.from_rows + a2.from_nulls).max(1) as f64;
                    if nn_ratio < 0.5 {
                        continue;
                    }
                    let (ft, fc) = from;
                    let (tt, tc) = to;
                    let sample = format!(
                        "SELECT k FROM {}",
                        quote_ident(&samples[&(ft.clone(), fc.clone())].3)
                    );
                    let sql=format!("SELECT count(*) FILTER (WHERE k IS NOT NULL),count(*) FILTER (WHERE k IS NOT NULL AND EXISTS (SELECT 1 FROM {} d WHERE d.{} = s.k)) FROM ({sample}) s",ctx.table_ref(tt),quote_ident(tc));
                    let q = ctx.engine.query(&sql)?;
                    let total = q.rows[0][0].as_u64().unwrap_or(0);
                    let matched = q.rows[0][1].as_u64().unwrap_or(0);
                    let containment = matched as f64 / total.max(1) as f64;
                    if containment < 0.9 {
                        continue;
                    }
                    let shape = match card {
                        "many_to_many" => 0.5,
                        _ => 1.0,
                    };
                    let conf = (0.45 * name_score + 0.15 * shape + 0.4 * containment).min(0.99);
                    if conf < 0.5 {
                        continue;
                    }
                    let (ft, fc) = from;
                    let (tt, tc) = to;
                    if st.relationships.iter().any(|o| {
                        (o.from.table == *ft && o.to.table == *tt)
                            || (o.from.table == *tt && o.to.table == *ft)
                    }) {
                        continue;
                    }
                    let reason = format!(
                        "{reason}; {:.0}% of {} values match {}",
                        containment * 100.0,
                        ft,
                        tt
                    );
                    out.push((
                        conf,
                        json!({
                            "relationship": {"id": unique_id(&st, &slug(&format!("{ft}_{tt}"))), "from": {"table": ft, "column": fc},
                                "to": {"table": tt, "column": tc}, "cardinality": card,
                                "cross_filter": "single", "active": true, "detected": true},
                            "confidence": (conf * 100.0).round() / 100.0,
                            "reason": reason,
                            "orphans": total-matched,
                        }),
                    ));
                }
            }
        }
    }
    out.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    // One suggestion per table pair (best only).
    let mut pairs: HashSet<(String, String)> = HashSet::new();
    let list: Vec<Value> = out
        .into_iter()
        .filter_map(|(_, v)| {
            let f = v["relationship"]["from"]["table"].as_str()?.to_string();
            let t = v["relationship"]["to"]["table"].as_str()?.to_string();
            let key = if f < t { (f, t) } else { (t, f) };
            pairs.insert(key).then_some(v)
        })
        .collect();
    let mut m = Map::new();
    m.insert("suggestions".into(), Value::Array(list));
    Ok(Value::Object(m))
}

#[derive(Clone, Debug)]
pub struct JoinStep {
    pub table: String,
    pub from_column: String,
    pub to_column: String,
}

#[derive(Clone, Debug)]
struct RichStep {
    rel_id: String,
    from_table: String,
    table: String,
    from_column: String,
    to_column: String,
    cardinality: String,
    cross_filter: String,
    role: Option<String>,
    /// True when traversing this hop can multiply base rows (`one -> many` or `many_to_many`).
    fans_out: bool,
    /// True when traversing this hop collapses multiplicity (`many -> one` or `many_to_many`).
    fans_in: bool,
}

impl From<&RichStep> for JoinStep {
    fn from(s: &RichStep) -> Self {
        Self {
            table: s.table.clone(),
            from_column: s.from_column.clone(),
            to_column: s.to_column.clone(),
        }
    }
}

fn rel_role(r: &Rel) -> Option<&str> {
    r.role.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn filter_node_key(table: &str, role: Option<&str>) -> String {
    match role {
        Some(role) => format!("{}@{}", table.to_lowercase(), role.to_lowercase()),
        None => table.to_lowercase(),
    }
}

fn filter_node_display(table: &str, role: Option<&str>) -> String {
    match role {
        Some(role) => format!("{table}@{role}"),
        None => table.to_string(),
    }
}

/// Detect multi-hop filter-propagation ambiguities via BFS over active relationships.
/// Honors filter direction: `single` = `one -> many` (`to -> from`) only; `both` = undirected.
/// Returns `[{ "from": table, "to": table, "paths": [[rel_id, ...], ...] }]`.
pub fn ambiguities(rels: &[Rel]) -> Vec<Value> {
    let mut nodes: BTreeMap<String, String> = BTreeMap::new();
    let mut adj: HashMap<String, Vec<(String, String)>> = HashMap::new();

    for r in rels.iter().filter(|r| r.active) {
        let from_key = r.from.table.to_lowercase();
        let role = rel_role(r);
        let to_key = filter_node_key(&r.to.table, role);
        nodes
            .entry(from_key.clone())
            .or_insert_with(|| r.from.table.clone());
        nodes
            .entry(to_key.clone())
            .or_insert_with(|| filter_node_display(&r.to.table, role));
        // Filter propagates from `one` (`to`) -> `many` (`from`).
        adj.entry(to_key.clone())
            .or_default()
            .push((from_key.clone(), r.id.clone()));
        if r.cross_filter == "both" {
            adj.entry(from_key)
                .or_default()
                .push((to_key, r.id.clone()));
        }
    }
    for edges in adj.values_mut() {
        edges.sort();
    }

    const MAX_PATHS_PER_PAIR: usize = 8;
    const MAX_EXPANSIONS: usize = 4096;

    let mut out = vec![];
    for (start_key, start_disp) in &nodes {
        let mut queue: VecDeque<(String, Vec<String>, HashSet<String>)> = VecDeque::new();
        let mut init_seen = HashSet::new();
        init_seen.insert(start_key.clone());
        queue.push_back((start_key.clone(), vec![], init_seen));

        let mut found: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
        let mut expansions = 0usize;

        while let Some((cur, path, seen)) = queue.pop_front() {
            expansions += 1;
            if expansions > MAX_EXPANSIONS {
                break;
            }
            let Some(edges) = adj.get(&cur) else {
                continue;
            };
            for (next, rel_id) in edges {
                if seen.contains(next) {
                    continue;
                }
                let mut next_path = path.clone();
                next_path.push(rel_id.clone());
                let entry = found.entry(next.clone()).or_default();
                if entry.len() < MAX_PATHS_PER_PAIR && !entry.contains(&next_path) {
                    entry.push(next_path.clone());
                }
                if entry.len() <= MAX_PATHS_PER_PAIR {
                    let mut next_seen = seen.clone();
                    next_seen.insert(next.clone());
                    queue.push_back((next.clone(), next_path, next_seen));
                }
            }
        }

        for (target_key, paths) in found {
            if paths.len() >= 2 {
                let target_disp = nodes.get(&target_key).cloned().unwrap_or(target_key);
                out.push(json!({
                    "from": start_disp,
                    "to": target_disp,
                    "paths": paths,
                }));
            }
        }
    }
    out
}

fn step_forward(r: &Rel) -> RichStep {
    let fans_out = r.cardinality == "many_to_many";
    let fans_in = r.cardinality == "many_to_one" || r.cardinality == "many_to_many";
    RichStep {
        rel_id: r.id.clone(),
        from_table: r.from.table.clone(),
        table: r.to.table.clone(),
        from_column: r.from.column.clone(),
        to_column: r.to.column.clone(),
        cardinality: r.cardinality.clone(),
        cross_filter: r.cross_filter.clone(),
        role: rel_role(r).map(String::from),
        fans_out,
        fans_in,
    }
}

fn step_reverse(r: &Rel) -> RichStep {
    let fans_out = r.cardinality == "many_to_one" || r.cardinality == "many_to_many";
    let fans_in = r.cardinality == "many_to_many";
    RichStep {
        rel_id: r.id.clone(),
        from_table: r.to.table.clone(),
        table: r.from.table.clone(),
        from_column: r.to.column.clone(),
        to_column: r.from.column.clone(),
        cardinality: r.cardinality.clone(),
        cross_filter: r.cross_filter.clone(),
        role: rel_role(r).map(String::from),
        fans_out,
        fans_in,
    }
}

fn reverse_rich_path(steps: &[RichStep]) -> Vec<RichStep> {
    steps
        .iter()
        .rev()
        .map(|s| {
            // Reversing a forward `many_to_one` step yields `fans_out=true, fans_in=false`,
            // and reversing a reverse `many_to_one` step yields `fans_out=false, fans_in=true`.
            let (fans_out, fans_in) = match s.cardinality.as_str() {
                "many_to_many" => (true, true),
                "one_to_one" => (false, false),
                _ => (s.fans_in, s.fans_out),
            };
            RichStep {
                rel_id: s.rel_id.clone(),
                from_table: s.table.clone(),
                table: s.from_table.clone(),
                from_column: s.to_column.clone(),
                to_column: s.from_column.clone(),
                cardinality: s.cardinality.clone(),
                cross_filter: s.cross_filter.clone(),
                role: s.role.clone(),
                fans_out,
                fans_in,
            }
        })
        .collect()
}

fn rich_paths_bfs(rels: &[Rel], from: &str, to: &str, filters: bool) -> Vec<Vec<RichStep>> {
    if from.eq_ignore_ascii_case(to) {
        return vec![vec![]];
    }
    const MAX_PATHS: usize = 8;
    const MAX_EXPANSIONS: usize = 4096;

    let target = to.to_lowercase();
    let mut queue: VecDeque<(String, Vec<RichStep>, HashSet<String>)> = VecDeque::new();
    let mut init = HashSet::new();
    init.insert(from.to_lowercase());
    queue.push_back((from.to_string(), vec![], init));

    let mut found: Vec<Vec<RichStep>> = vec![];
    let mut expansions = 0usize;

    while let Some((at, path, seen)) = queue.pop_front() {
        expansions += 1;
        if expansions > MAX_EXPANSIONS || found.len() >= MAX_PATHS {
            break;
        }
        for r in rels.iter().filter(|r| r.active && rel_role(r).is_none()) {
            let step = if r.from.table.eq_ignore_ascii_case(&at) {
                Some(step_forward(r))
            } else if r.to.table.eq_ignore_ascii_case(&at) && (!filters || r.cross_filter == "both")
            {
                Some(step_reverse(r))
            } else {
                None
            };
            let Some(step) = step else {
                continue;
            };
            let next_key = step.table.to_lowercase();
            if seen.contains(&next_key) {
                continue;
            }
            let mut next_path = path.clone();
            next_path.push(step);
            if next_key == target {
                found.push(next_path);
                if found.len() >= MAX_PATHS {
                    break;
                }
            } else {
                let mut next_seen = seen.clone();
                next_seen.insert(next_key.clone());
                queue.push_back((
                    next_path.last().unwrap().table.clone(),
                    next_path,
                    next_seen,
                ));
            }
        }
    }

    found.sort_by(|a, b| {
        a.len().cmp(&b.len()).then_with(|| {
            let ka: Vec<&str> = a.iter().map(|s| s.rel_id.as_str()).collect();
            let kb: Vec<&str> = b.iter().map(|s| s.rel_id.as_str()).collect();
            ka.cmp(&kb)
        })
    });
    found
}

fn format_competing_paths(paths: &[Vec<RichStep>]) -> String {
    paths
        .iter()
        .map(|p| {
            p.iter()
                .map(|s| s.rel_id.as_str())
                .collect::<Vec<_>>()
                .join(" -> ")
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn check_unique_path(
    from: &str,
    to: &str,
    mut paths: Vec<Vec<RichStep>>,
) -> Result<Option<Vec<RichStep>>> {
    match paths.len() {
        0 => Ok(None),
        1 => Ok(Some(paths.remove(0))),
        _ => Err(OpError::invalid(format!(
            "ambiguous relationship path from {from} to {to}; competing paths: {}",
            format_competing_paths(&paths)
        ))),
    }
}

/// Traverse active edges. For filters traversal is opposite the propagation direction:
/// from a tile's source towards the table supplying its filter values.
pub fn relationship_path(
    rels: &[Rel],
    from: &str,
    to: &str,
    filters: bool,
) -> Option<Vec<JoinStep>> {
    rich_paths_bfs(rels, from, to, filters)
        .into_iter()
        .next()
        .map(|p| p.iter().map(JoinStep::from).collect())
}

/// Like [`relationship_path`], but returns `OpError::invalid` naming the competing paths when
/// more than one active path exists between `from` and `to`.
pub fn relationship_path_checked(
    rels: &[Rel],
    from: &str,
    to: &str,
    filters: bool,
) -> Result<Option<Vec<JoinStep>>> {
    Ok(
        check_unique_path(from, to, rich_paths_bfs(rels, from, to, filters))?
            .map(|p| p.iter().map(JoinStep::from).collect()),
    )
}

fn parse_target_ref(rels: &[Rel], target_spec: &str) -> (String, Option<String>) {
    if let Some((tbl, role)) = target_spec.split_once('@') {
        let role = role.trim();
        return (
            tbl.trim().to_string(),
            (!role.is_empty()).then(|| role.to_string()),
        );
    }
    let is_known_table = rels.iter().any(|r| {
        r.from.table.eq_ignore_ascii_case(target_spec)
            || r.to.table.eq_ignore_ascii_case(target_spec)
    });
    if !is_known_table {
        if let Some(r) = rels.iter().find(|r| {
            r.active && rel_role(r).is_some_and(|ro| ro.eq_ignore_ascii_case(target_spec))
        }) {
            return (r.to.table.clone(), rel_role(r).map(String::from));
        }
    }
    (target_spec.to_string(), None)
}

fn resolve_unqualified_path(
    rels: &[Rel],
    from: &str,
    to: &str,
    filters: bool,
) -> Result<Option<Vec<RichStep>>> {
    if filters {
        return check_unique_path(from, to, rich_paths_bfs(rels, from, to, true));
    }
    // Prefer monotone `many -> one` lookup paths (and detect ambiguity among them).
    let up = rich_paths_bfs(rels, from, to, true);
    if !up.is_empty() {
        return check_unique_path(from, to, up);
    }
    // Next try monotone `one -> many` paths (reverse of `to -> from` with `filters = true`).
    let down = rich_paths_bfs(rels, to, from, true);
    if !down.is_empty() {
        let reversed: Vec<Vec<RichStep>> = down.iter().map(|p| reverse_rich_path(p)).collect();
        return check_unique_path(from, to, reversed);
    }
    // Fall back to full undirected paths (e.g. fact1 -> shared_dim -> fact2).
    check_unique_path(from, to, rich_paths_bfs(rels, from, to, false))
}

fn resolve_path_with_role(
    rels: &[Rel],
    from: &str,
    target_spec: &str,
    filters: bool,
) -> Result<Option<Vec<RichStep>>> {
    let (target_table, role) = parse_target_ref(rels, target_spec);
    let Some(role_name) = role else {
        return resolve_unqualified_path(rels, from, &target_table, filters);
    };
    let mut candidates: Vec<Vec<RichStep>> = vec![];
    for r in rels
        .iter()
        .filter(|r| r.active && rel_role(r).is_some_and(|ro| ro.eq_ignore_ascii_case(&role_name)))
    {
        if r.to.table.eq_ignore_ascii_case(&target_table) {
            if let Some(mut prefix) = resolve_unqualified_path(rels, from, &r.from.table, filters)?
            {
                prefix.push(step_forward(r));
                candidates.push(prefix);
            }
        } else if r.from.table.eq_ignore_ascii_case(&target_table)
            && (!filters || r.cross_filter == "both")
        {
            if let Some(mut prefix) = resolve_unqualified_path(rels, from, &r.to.table, filters)? {
                prefix.push(step_reverse(r));
                candidates.push(prefix);
            }
        }
    }
    check_unique_path(from, target_spec, candidates)
}

fn chart_field_encodings(spec: &kalq_viz::ChartSpec) -> Vec<(String, kalq_viz::Aggregate)> {
    let e = &spec.encodings;
    let all = [
        e.geo.as_ref(),
        e.longitude.as_ref(),
        e.latitude.as_ref(),
        e.x.as_ref(),
        e.y.as_ref(),
        e.z.as_ref(),
        e.color.as_ref(),
        e.size.as_ref(),
        e.shape.as_ref(),
        e.opacity.as_ref(),
        e.facet_row.as_ref(),
        e.facet_col.as_ref(),
        e.time.as_ref(),
    ]
    .into_iter()
    .flatten()
    .chain(e.tooltip.iter());

    let mut by_field: BTreeMap<String, kalq_viz::Aggregate> = BTreeMap::new();
    for enc in all {
        if enc.field.is_empty() {
            continue;
        }
        by_field
            .entry(enc.field.clone())
            .and_modify(|cur| {
                if !cur.is_aggregated() && enc.aggregate.is_aggregated() {
                    *cur = enc.aggregate;
                }
            })
            .or_insert(enc.aggregate);
    }
    by_field.into_iter().collect()
}

fn cte_agg_expr(
    agg: kalq_viz::Aggregate,
    col_ref: &str,
    tables: &[TableMeta],
    leaf_table: &str,
    col_name: &str,
) -> String {
    use kalq_viz::Aggregate;
    match agg {
        Aggregate::Sum => format!("SUM({col_ref})"),
        Aggregate::Mean => format!("AVG({col_ref})"),
        Aggregate::Count => format!("COUNT({col_ref})"),
        Aggregate::Min => format!("MIN({col_ref})"),
        Aggregate::Max => format!("MAX({col_ref})"),
        Aggregate::Median => format!("MEDIAN({col_ref})"),
        Aggregate::None => {
            let is_num = find_table(tables, leaf_table)
                .and_then(|t| find_col(t, col_name))
                .is_some_and(|(_, ty)| type_class(ty) == "number");
            if is_num {
                format!("SUM({col_ref})")
            } else {
                format!("ANY_VALUE({col_ref})")
            }
        }
    }
}

pub(super) fn chart_source_with_order(
    ctx: &Ctx,
    table: &str,
    spec: &kalq_viz::ChartSpec,
) -> Result<(String, Option<kalq_viz::SortTerm>)> {
    // Our table and relationship queries do not declare a ranking.
    Ok((
        chart_source(ctx, table, spec)?,
        kalq_viz::sql::natural_x_order(spec),
    ))
}

/// Resolve related chart fields into grain-safe SQL with reused aliases per `(table, role)`
/// and pre-aggregated CTEs for `one -> many` fan-out / chasm branches.
pub fn chart_source(ctx: &Ctx, table: &str, spec: &kalq_viz::ChartSpec) -> Result<String> {
    let field_specs = chart_field_encodings(spec);
    let tables = collect_tables(ctx).unwrap_or_default();

    let mut select = vec!["__model_base.*".to_string()];
    let mut dim_aliases: HashMap<(String, String, Option<String>, String, String), String> =
        HashMap::new();
    let mut dim_joins: Vec<String> = vec![];

    struct CtePlan {
        alias: String,
        anchor_alias: String,
        anchor_col: String,
        anchor_has_fans_in: bool,
        steps: Vec<RichStep>,
        measures: Vec<(String, String, kalq_viz::Aggregate)>,
    }
    type CteKey = (String, Vec<(String, Option<String>, String, String)>);
    let mut cte_map: HashMap<CteKey, usize> = HashMap::new();
    let mut ctes: Vec<CtePlan> = vec![];

    let ensure_dim_chain =
        |steps: &[RichStep],
         dim_aliases: &mut HashMap<(String, String, Option<String>, String, String), String>,
         dim_joins: &mut Vec<String>|
         -> String {
            let mut prev = "__model_base".to_string();
            for step in steps {
                let key = (
                    prev.clone(),
                    step.table.to_lowercase(),
                    step.role.as_ref().map(|r| r.to_lowercase()),
                    step.from_column.to_lowercase(),
                    step.to_column.to_lowercase(),
                );
                let alias = if let Some(existing) = dim_aliases.get(&key) {
                    existing.clone()
                } else {
                    let alias = format!("__m_{}", dim_aliases.len());
                    dim_joins.push(format!(
                        " LEFT JOIN {} AS {alias} ON {prev}.{} = {alias}.{}",
                        ctx.table_ref(&step.table),
                        quote_ident(&step.from_column),
                        quote_ident(&step.to_column)
                    ));
                    dim_aliases.insert(key, alias.clone());
                    alias
                };
                prev = alias;
            }
            prev
        };

    for (field, agg) in field_specs {
        let Some((target_spec, column)) = field.split_once('.') else {
            continue;
        };
        let path = resolve_path_with_role(&ctx.project.relationships, table, target_spec, false)?
            .ok_or_else(|| {
            OpError::invalid(format!(
                "no active relationship path from {table} to {target_spec}"
            ))
        })?;
        if path.is_empty() {
            select.push(format!(
                "__model_base.{} AS {}",
                quote_ident(column),
                quote_ident(&field)
            ));
            continue;
        }

        let split_idx = path.iter().position(|s| s.fans_out);
        match split_idx {
            None => {
                // Pure `many -> one` / `one -> one` chain: reuse ONE alias per `(table, role)`.
                let alias = ensure_dim_chain(&path, &mut dim_aliases, &mut dim_joins);
                let has_fans_in = path.iter().any(|s| s.fans_in);
                if has_fans_in && agg.is_aggregated() {
                    // Fan-trap guard: deduplicate `one`-side measure when base table is `many` side.
                    let key_col = quote_ident(&path.last().unwrap().to_column);
                    select.push(format!(
                        "CASE WHEN ROW_NUMBER() OVER (PARTITION BY {alias}.{key_col}) = 1 THEN {alias}.{} ELSE NULL END AS {}",
                        quote_ident(column),
                        quote_ident(&field)
                    ));
                } else {
                    select.push(format!(
                        "{alias}.{} AS {}",
                        quote_ident(column),
                        quote_ident(&field)
                    ));
                }
            }
            Some(k) => {
                // Traverses a `one -> many` hop at `k`: pre-aggregate the fact branch in a CTE
                // at the join-key grain so base rows are never multiplied (fan/chasm trap guard).
                let anchor_alias = ensure_dim_chain(&path[..k], &mut dim_aliases, &mut dim_joins);
                let anchor_has_fans_in = path[..k].iter().any(|s| s.fans_in);
                let branch = &path[k..];
                let branch_key: Vec<(String, Option<String>, String, String)> = branch
                    .iter()
                    .map(|s| {
                        (
                            s.table.to_lowercase(),
                            s.role.as_ref().map(|r| r.to_lowercase()),
                            s.from_column.to_lowercase(),
                            s.to_column.to_lowercase(),
                        )
                    })
                    .collect();
                let cte_key = (anchor_alias.clone(), branch_key);
                let idx = if let Some(&idx) = cte_map.get(&cte_key) {
                    idx
                } else {
                    let idx = ctes.len();
                    ctes.push(CtePlan {
                        alias: format!("__cte_{idx}"),
                        anchor_alias,
                        anchor_col: branch[0].from_column.clone(),
                        anchor_has_fans_in,
                        steps: branch.to_vec(),
                        measures: vec![],
                    });
                    cte_map.insert(cte_key, idx);
                    idx
                };
                let col_owned = column.to_string();
                ctes[idx].measures.push((field, col_owned, agg));
            }
        }
    }

    let mut cte_defs: Vec<String> = vec![];
    let mut cte_joins = String::new();
    for cte in &ctes {
        let first = &cte.steps[0];
        let mut from = format!("{} AS __c0", ctx.table_ref(&first.table));
        let mut leaf = "__c0".to_string();
        for (i, step) in cte.steps.iter().enumerate().skip(1) {
            let alias = format!("__c{i}");
            from.push_str(&format!(
                " JOIN {} AS {alias} ON {leaf}.{} = {alias}.{}",
                ctx.table_ref(&step.table),
                quote_ident(&step.from_column),
                quote_ident(&step.to_column)
            ));
            leaf = alias;
        }
        let leaf_table = &cte.steps.last().unwrap().table;
        let key_col = quote_ident(&first.to_column);
        let mut cte_select = vec![format!("__c0.{key_col} AS \"__k\"")];
        for (mi, (field, col, agg)) in cte.measures.iter().enumerate() {
            let col_alias = format!("__v{mi}");
            let expr = cte_agg_expr(
                *agg,
                &format!("{leaf}.{}", quote_ident(col)),
                &tables,
                leaf_table,
                col,
            );
            cte_select.push(format!("{expr} AS {col_alias}"));
            if cte.anchor_has_fans_in {
                select.push(format!(
                    "CASE WHEN ROW_NUMBER() OVER (PARTITION BY {}.{}) = 1 THEN {}.{col_alias} ELSE NULL END AS {}",
                    cte.anchor_alias,
                    quote_ident(&cte.anchor_col),
                    cte.alias,
                    quote_ident(field)
                ));
            } else {
                select.push(format!(
                    "{}.{col_alias} AS {}",
                    cte.alias,
                    quote_ident(field)
                ));
            }
        }
        cte_defs.push(format!(
            "{} AS (SELECT {} FROM {from} GROUP BY __c0.{key_col})",
            cte.alias,
            cte_select.join(", ")
        ));
        cte_joins.push_str(&format!(
            " LEFT JOIN {} ON {}.{} = {}.\"__k\"",
            cte.alias,
            cte.anchor_alias,
            quote_ident(&cte.anchor_col),
            cte.alias
        ));
    }

    let base_select = format!(
        "SELECT {} FROM {} AS __model_base{}{cte_joins}",
        select.join(", "),
        ctx.table_ref(&ctx.display_table(table)),
        dim_joins.concat()
    );
    if cte_defs.is_empty() {
        Ok(base_select)
    } else {
        Ok(format!("WITH {} {base_select}", cte_defs.join(", ")))
    }
}

/// Whether a dashboard filter on `target` reaches input relation `from` the way
/// [`filter_source`] propagates it; errors name competing (ambiguous) paths.
pub fn filter_reachable(rels: &[Rel], from: &str, target: &str) -> Result<bool> {
    Ok(resolve_path_with_role(rels, super::base_table_name(from), target, true)?.is_some())
}

/// Apply qualified dashboard filters to input relations before their aggregation.
pub fn filter_source(ctx: &Ctx, sql: &str, conds: &[(String, String)]) -> Result<String> {
    let mut sql = sql.to_string();
    let tables=ctx.engine.query("SELECT table_catalog,table_schema,table_name FROM information_schema.tables WHERE table_schema NOT IN ('information_schema','pg_catalog')")?;
    for (index, row) in tables.rows.iter().enumerate() {
        let catalog = row[0].as_str().unwrap_or("memory");
        let schema = row[1].as_str().unwrap_or("main");
        let name = row[2].as_str().unwrap_or("");
        if !super::dashboards::references_source(&sql, catalog, schema, name) {
            continue;
        }
        let mut predicates = vec![];
        for (field, predicate) in conds {
            let Some((target, column)) = field.split_once('.') else {
                continue;
            };
            let Some(path) = resolve_path_with_role(
                &ctx.project.relationships,
                super::base_table_name(name),
                target,
                true,
            )?
            else {
                continue;
            };
            if path.is_empty() {
                predicates.push(predicate.replace(
                    &quote_ident(field),
                    &format!("__model_base.{}", quote_ident(column)),
                ));
                continue;
            }
            let first = &path[0];
            let mut from = format!("{} AS __mf0", ctx.table_ref(&first.table));
            let mut prev = "__mf0".to_string();
            for (i, step) in path.iter().enumerate().skip(1) {
                let alias = format!("__mf{i}");
                from.push_str(&format!(
                    " JOIN {} AS {alias} ON {prev}.{} = {alias}.{}",
                    ctx.table_ref(&step.table),
                    quote_ident(&step.from_column),
                    quote_ident(&step.to_column)
                ));
                prev = alias;
            }
            let pred = predicate.replace(
                &quote_ident(field),
                &format!("{prev}.{}", quote_ident(column)),
            );
            predicates.push(format!(
                "EXISTS (SELECT 1 FROM {from} WHERE __model_base.{} = __mf0.{} AND ({pred}))",
                quote_ident(&first.from_column),
                quote_ident(&first.to_column)
            ));
        }
        if predicates.is_empty() {
            continue;
        }
        let local = format!("__model_filter_{index}");
        let base = format!(
            "SELECT * FROM {}.{}.{} AS __model_base WHERE {}",
            quote_ident(catalog),
            quote_ident(schema),
            quote_ident(name),
            predicates.join(" AND ")
        );
        let localized = super::dashboards::localize_source(
            &sql,
            &[(catalog.into(), schema.into(), name.into(), local.clone())],
        );
        sql = format!(
            "WITH {} AS ({base}) SELECT * FROM ({localized}) __model_filtered",
            quote_ident(&local)
        );
    }
    Ok(sql)
}

/// Explain the active join path between two tables, including per-hop match rate,
/// orphan counts, generated SQL, and up to 5 joined sample rows.
pub fn explain_path(ctx: &Ctx, from: &str, to: &str) -> Result<Value> {
    let path =
        resolve_path_with_role(&ctx.project.relationships, from, to, false)?.ok_or_else(|| {
            OpError::invalid(format!("no active relationship path from {from} to {to}"))
        })?;
    let mut hops: Vec<Value> = vec![];
    let mut select_parts = vec!["__h0.*".to_string()];
    let mut joins = String::new();
    let mut prev = "__h0".to_string();

    for (i, step) in path.iter().enumerate() {
        let rel = ctx
            .project
            .relationships
            .iter()
            .find(|r| r.id == step.rel_id);
        let (match_rate, orphans) = if let Some(r) = rel {
            let a = analyze(
                ctx,
                &r.from.table,
                &r.from.column,
                &r.to.table,
                &r.to.column,
            )?;
            let rate = if a.from_rows == 0 {
                1.0
            } else {
                (((a.from_rows.saturating_sub(a.orphans)) as f64 / a.from_rows as f64) * 10_000.0)
                    .round()
                    / 10_000.0
            };
            (rate, a.orphans)
        } else {
            (1.0, 0)
        };
        let mut hop = json!({
            "id": step.rel_id,
            "from": {"table": step.from_table, "column": step.from_column},
            "to": {"table": step.table, "column": step.to_column},
            "cardinality": step.cardinality,
            "cross_filter": step.cross_filter,
            "match_rate": match_rate,
            "orphans": orphans,
        });
        if let Some(role) = &step.role {
            hop["role"] = json!(role);
        }
        hops.push(hop);

        let alias = format!("__h{}", i + 1);
        joins.push_str(&format!(
            " LEFT JOIN {} AS {alias} ON {prev}.{} = {alias}.{}",
            ctx.table_ref(&step.table),
            quote_ident(&step.from_column),
            quote_ident(&step.to_column)
        ));
        select_parts.push(format!("{alias}.*"));
        prev = alias;
    }

    let sql = format!(
        "SELECT {} FROM {} AS __h0{joins}",
        select_parts.join(", "),
        ctx.table_ref(&ctx.display_table(from))
    );
    let sample_q = ctx
        .engine
        .query(&format!("SELECT * FROM ({sql}) AS __explain LIMIT 5"))?;
    let sample_rows: Vec<Value> = sample_q
        .rows
        .into_iter()
        .map(|row| {
            let mut obj = Map::new();
            for (idx, (col, val)) in sample_q.columns.iter().zip(row).enumerate() {
                let key = if obj.contains_key(&col.name) {
                    format!("{}_{idx}", col.name)
                } else {
                    col.name.clone()
                };
                obj.insert(key, val);
            }
            Value::Object(obj)
        })
        .collect();

    Ok(json!({
        "from": from,
        "to": to,
        "hops": hops,
        "sql": sql,
        "sample_rows": sample_rows,
    }))
}

/// Continuously check every relationship's "one"-side uniqueness and anti-join orphan counts.
pub fn health(ctx: &Ctx) -> Result<Value> {
    let tables = collect_tables(ctx)?;
    let st = load(ctx);
    let mut results: Vec<Value> = Vec::with_capacity(st.relationships.len());

    for r in &st.relationships {
        let from_meta = find_table(&tables, &r.from.table);
        let to_meta = find_table(&tables, &r.to.table);
        let from_col = from_meta.and_then(|t| find_col(t, &r.from.column));
        let to_col = to_meta.and_then(|t| find_col(t, &r.to.column));

        if from_col.is_none() || to_col.is_none() {
            let msg = if from_meta.is_none() {
                format!("table '{}' not found", r.from.table)
            } else if from_col.is_none() {
                format!("column '{}' not found in '{}'", r.from.column, r.from.table)
            } else if to_meta.is_none() {
                format!("table '{}' not found", r.to.table)
            } else {
                format!("column '{}' not found in '{}'", r.to.column, r.to.table)
            };
            results.push(json!({
                "id": r.id,
                "status": "broken",
                "one_side_dupes": 0,
                "orphans": 0,
                "orphan_pct": 0.0,
                "message": msg,
            }));
            continue;
        }

        let (_, fty) = from_col.unwrap();
        let (_, tty) = to_col.unwrap();
        if type_class(fty) != type_class(tty) {
            results.push(json!({
                "id": r.id,
                "status": "broken",
                "one_side_dupes": 0,
                "orphans": 0,
                "orphan_pct": 0.0,
                "message": format!("incompatible column types ({fty} vs {tty})"),
            }));
            continue;
        }

        let ft = ctx.table_ref(&r.from.table);
        let tt = ctx.table_ref(&r.to.table);
        let fc = quote_ident(&r.from.column);
        let tc = quote_ident(&r.to.column);
        let sql = format!(
            "WITH a AS (SELECT {fc} AS k FROM {ft}), b AS (SELECT {tc} AS k FROM {tt}) \
             SELECT \
               (SELECT COUNT(*) FROM a), \
               (SELECT COUNT(k) FROM a), \
               (SELECT COUNT(DISTINCT k) FROM a), \
               (SELECT COUNT(*) FROM b), \
               (SELECT COUNT(DISTINCT k) FROM b), \
               (SELECT COUNT(*) FROM a WHERE a.k IS NOT NULL AND NOT EXISTS (SELECT 1 FROM b WHERE b.k = a.k))"
        );
        let q = ctx.engine.query(&sql)?;
        let row = q
            .rows
            .first()
            .ok_or_else(|| OpError::new("internal", "empty health check"))?;
        let n = |i: usize| {
            row.get(i)
                .and_then(|v| v.as_u64().or_else(|| v.as_i64().map(|x| x as u64)))
                .unwrap_or(0)
        };
        let from_total = n(0);
        let from_non_null = n(1);
        let from_distinct = n(2);
        let to_total = n(3);
        let to_distinct = n(4);
        let orphans = n(5);

        let one_side_dupes = match r.cardinality.as_str() {
            "many_to_one" => to_total.saturating_sub(to_distinct),
            "one_to_one" => {
                to_total.saturating_sub(to_distinct) + from_total.saturating_sub(from_distinct)
            }
            _ => 0,
        };
        let orphan_pct = if from_non_null == 0 {
            0.0
        } else {
            ((orphans as f64 * 100.0 / from_non_null as f64) * 100.0).round() / 100.0
        };

        let (status, message) = if one_side_dupes > 0 {
            let mut msg = format!(
                "one-side '{}' is not unique ({one_side_dupes} duplicate key(s))",
                r.to.table
            );
            if orphans > 0 {
                msg.push_str(&format!("; {orphans} orphan row(s) ({orphan_pct:.2}%)"));
            }
            ("broken", msg)
        } else if orphans > 0 {
            (
                "warning",
                format!(
                    "{orphans} orphan row(s) ({orphan_pct:.2}%) in '{}' with no match in '{}'",
                    r.from.table, r.to.table
                ),
            )
        } else {
            ("ok", "ok".to_string())
        };

        results.push(json!({
            "id": r.id,
            "status": status,
            "one_side_dupes": one_side_dupes,
            "orphans": orphans,
            "orphan_pct": orphan_pct,
            "message": message,
        }));
    }

    Ok(json!({"relationships": results}))
}

pub(super) struct ModelCatalog<'a> {
    pub ctx: &'a Ctx,
}
impl kalq_formula::Catalog for ModelCatalog<'_> {
    fn row_formula(&self, table: &str, column: &str) -> Option<String> {
        self.ctx
            .project
            .formulas
            .iter()
            .find(|f| {
                f.syntax == kalq_core::Syntax::Excel
                    && f.name.eq_ignore_ascii_case(column)
                    && f.table
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(table))
            })
            .map(|f| f.expr.clone())
    }

    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<kalq_formula::TableInfo> {
        crate::catalog::EngineCatalog::new(&self.ctx.engine, &self.ctx.udfs)
            .resolve_table(file, table)
    }
    fn udf(&self, name: &str) -> Option<kalq_formula::UdfSig> {
        crate::catalog::EngineCatalog::new(&self.ctx.engine, &self.ctx.udfs).udf(name)
    }
    fn relationship_path(
        &self,
        from: &str,
        to: &str,
    ) -> Option<Vec<kalq_formula::RelationshipJoin>> {
        formula_path(self.ctx, from, to, None)
    }
}
pub(super) fn formula_path(
    ctx: &Ctx,
    from: &str,
    to: &str,
    host: Option<(&str, &str)>,
) -> Option<Vec<kalq_formula::RelationshipJoin>> {
    use kalq_formula::Catalog;
    let cat = crate::catalog::EngineCatalog::new(&ctx.engine, &ctx.udfs);
    let resolve = |sql: &str| -> Option<String> {
        if let Some((name, relation)) = host {
            if sql == relation {
                return Some(name.into());
            }
        }
        for r in &ctx.project.relationships {
            for name in [&r.from.table, &r.to.table] {
                let physical = ctx.display_table(name);
                if cat
                    .resolve_table(None, name)
                    .is_some_and(|t| t.sql_name == sql)
                    || cat
                        .resolve_table(None, &physical)
                        .is_some_and(|t| t.sql_name == sql)
                {
                    return Some(name.clone());
                }
            }
        }
        None
    };
    let from = resolve(from)?;
    let to = resolve(to)?;
    relationship_path(&ctx.project.relationships, &from, &to, false)?
        .into_iter()
        .map(|s| {
            Some(kalq_formula::RelationshipJoin {
                table: cat.resolve_table(None, &s.table)?.sql_name,
                from_column: s.from_column,
                to_column: s.to_column,
            })
        })
        .collect()
}

#[derive(clap::Subcommand, Debug)]
pub enum ModelCmd {
    Show {
        #[arg(long)]
        mermaid: bool,
    },
    Relate {
        from: String,
        to: String,
        #[arg(long)]
        both: bool,
        #[arg(long)]
        one_to_one: bool,
        #[arg(long)]
        role: Option<String>,
    },
    Suggest {
        #[arg(long)]
        accept_all: bool,
        #[arg(long, default_value_t = 0.9)]
        min_confidence: f64,
    },
    Unrelate {
        id: String,
    },
    Explain {
        from: String,
        to: String,
    },
    Health,
}
pub fn model_command(ctx: &mut Ctx, cmd: &ModelCmd) -> Result<Value> {
    match cmd {
        ModelCmd::Show { mermaid } => {
            let value = model(ctx)?;
            if !mermaid {
                return Ok(value);
            }
            let mut diagram = "erDiagram\n".to_string();
            for r in &ctx.project.relationships {
                diagram.push_str(&format!(
                    "    {} }}o--|| {} : {}\n",
                    r.from.table, r.to.table, r.id
                ));
            }
            Ok(json!({"mermaid":diagram}))
        }
        ModelCmd::Relate {
            from,
            to,
            both,
            one_to_one,
            role,
        } => {
            let end = |s: &str| -> Result<Value> {
                let (table, column) = s
                    .rsplit_once('.')
                    .ok_or_else(|| OpError::usage("expected table.column"))?;
                Ok(json!({"table":table,"column":column}))
            };
            let mut body = json!({"from":end(from)?,"to":end(to)?,"cross_filter":if *both{"both"}else{"single"}});
            if *one_to_one {
                body["cardinality"] = json!("one_to_one");
            }
            if let Some(role) = role {
                body["role"] = json!(role);
            }
            relationship_add(ctx, &body)
        }
        ModelCmd::Suggest {
            accept_all,
            min_confidence,
        } => {
            if !min_confidence.is_finite() || !(0.0..=1.0).contains(min_confidence) {
                return Err(OpError::usage("min-confidence must be between 0 and 1"));
            }
            let suggestions = relationships_suggest(ctx)?;
            if !accept_all {
                return Ok(suggestions);
            }
            let mut accepted = vec![];
            for s in suggestions["suggestions"].as_array().into_iter().flatten() {
                if s["confidence"].as_f64().unwrap_or(0.) >= *min_confidence {
                    accepted.push(relationship_add(ctx, &s["relationship"])?);
                }
            }
            Ok(json!({"accepted":accepted}))
        }
        ModelCmd::Unrelate { id } => relationship_delete(ctx, id),
        ModelCmd::Explain { from, to } => explain_path(ctx, from, to),
        ModelCmd::Health => health(ctx),
    }
}
