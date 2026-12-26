//! UI entry points (all errors use OpError):
//! `list(&Ctx) -> Result<Vec<Dashboard>>`, `get(&Ctx, name: &str) -> Result<Dashboard>`;
//! `put(&Ctx, name: &str, &Dashboard) -> Result<()>`, `delete(&Ctx, name: &str) -> Result<()>`;
//! `render(&Ctx, name: &str, &RenderRequest) -> Result<Value>`;
//! `filter_values(&Ctx, name: &str, filter_id: &str) -> Result<FilterValues>`;
//! `export(&Ctx, name: &str) -> Result<String>` returns offline HTML.
//! Studio serves `kalq_viz::ECHARTS_JS`, which registers the world map automatically.
mod cross;
mod export;
mod params;
mod source;
pub(super) fn references_source(sql: &str, catalog: &str, schema: &str, name: &str) -> bool {
    source::references_relation(sql, catalog, schema, name)
}
pub(super) fn localize_source(sql: &str, relations: &[(String, String, String, String)]) -> String {
    source::localize_all(sql, relations)
}

use super::{validate_read_only_sql, Ctx};
use crate::{error::Result, OpError};
use kalq_core::{Dashboard, DashboardTile, ParamBinding};
use kalq_engine::{quote_ident, quote_lit, DbConn};
use kalq_viz::{ChartSpec, DataTable};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::PathBuf};
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RenderRequest {
    pub dashboard: Option<Dashboard>,
    pub page: Option<String>,
    pub filters: BTreeMap<String, Value>,
    pub cross: Vec<CrossFilter>,
    pub theme: Option<String>,
    /// Parameter values by id (missing -> default). Every value must be an allowed one.
    pub params: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CrossFilter {
    pub field: String,
    pub from: Option<String>,
    #[serde(default)]
    pub values: Vec<Value>,
}
fn path(ctx: &Ctx, name: &str) -> Result<PathBuf> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Err(OpError::invalid("invalid dashboard name"));
    }
    Ok(ctx
        .project
        .dir
        .join("dashboards")
        .join(format!("{name}.yaml")))
}
pub fn list(ctx: &Ctx) -> Result<Vec<Dashboard>> {
    let dir = ctx.project.dir.join("dashboards");
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut paths = std::fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
    paths.sort_by_key(|e| e.path());
    paths
        .into_iter()
        .filter(|e| e.path().extension().is_some_and(|e| e == "yaml"))
        .map(|e| get(ctx, &e.path().file_stem().unwrap().to_string_lossy()))
        .collect()
}
pub fn get(ctx: &Ctx, name: &str) -> Result<Dashboard> {
    let path = path(ctx, name)?;
    let text = std::fs::read_to_string(&path).map_err(|e| storage_error(name, e))?;
    let mut d = Dashboard::from_yaml(&text)?;
    if d.name.is_empty() {
        d.name = name.into()
    }
    Ok(d)
}
pub fn put(ctx: &Ctx, name: &str, d: &Dashboard) -> Result<()> {
    ctx.ensure_writable("save dashboard")?;
    let mut d = d.clone();
    d.name = name.into();
    d.validate()?;
    // Defaults of `values: {sql}` parameters can only be checked against the data.
    params::resolve(ctx, &d)?;
    d.save(&path(ctx, name)?)?;
    Ok(())
}
pub fn delete(ctx: &Ctx, name: &str) -> Result<()> {
    ctx.ensure_writable("delete dashboard")?;
    std::fs::remove_file(path(ctx, name)?).map_err(|e| storage_error(name, e))?;
    Ok(())
}
fn storage_error(name: &str, e: std::io::Error) -> OpError {
    if e.kind() == std::io::ErrorKind::NotFound {
        OpError::new("not_found", format!("dashboard '{name}'"))
    } else {
        e.into()
    }
}
fn db_error(e: kalq_engine::DbError) -> OpError {
    OpError::new("engine", e.to_string())
}
fn query(c: &kalq_engine::Conn, sql: &str) -> Result<DataTable> {
    let mut s = c.prepare(sql).map_err(db_error)?;
    let a = s.query_arrow([]).map_err(db_error)?;
    let columns = a
        .get_schema()
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect();
    let batches: Vec<_> = a.collect();
    Ok(DataTable::new(
        columns,
        kalq_engine::batches_to_rows(&batches),
    ))
}
fn literal(v: &Value) -> Result<String> {
    match v {
        Value::String(s) => Ok(quote_lit(s)),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::Null => Ok("NULL".into()),
        _ => Err(OpError::invalid("filter values must be scalar")),
    }
}
fn predicate(field: &str, value: &Value, range: bool) -> Result<Option<String>> {
    let values = match value {
        Value::Array(v) => v.clone(),
        Value::Null => vec![],
        v => vec![v.clone()],
    };
    if values.is_empty() {
        return Ok(None);
    }
    let f = quote_ident(field);
    if range && values.len() == 2 {
        return Ok(Some(format!(
            "{f} BETWEEN {} AND {}",
            literal(&values[0])?,
            literal(&values[1])?
        )));
    }
    let mut parts = vec![];
    let lits = values
        .iter()
        .filter(|v| !v.is_null())
        .map(literal)
        .collect::<Result<Vec<_>>>()?;
    if !lits.is_empty() {
        parts.push(format!("{f} IN ({})", lits.join(",")))
    }
    if values.iter().any(Value::is_null) {
        parts.push(format!("{f} IS NULL"))
    }
    Ok(Some(format!("({})", parts.join(" OR "))))
}
fn matching_conditions(
    c: &kalq_engine::Conn,
    sql: &str,
    conds: &[(String, String)],
) -> Result<Vec<(String, String)>> {
    if conds.is_empty() {
        return Ok(vec![]);
    }
    let cols = query(c, &format!("SELECT * FROM ({sql}\n) _schema LIMIT 0"))?.columns;
    Ok(conds
        .iter()
        .filter(|(field, _)| cols.iter().any(|c| c.eq_ignore_ascii_case(field)))
        .cloned()
        .collect())
}
fn wrap(sql: &str, conds: &[(String, String)]) -> String {
    if conds.is_empty() {
        sql.to_owned()
    } else {
        format!(
            "SELECT * FROM ({sql}\n) _f WHERE {}",
            conds
                .iter()
                .map(|(_, p)| p.as_str())
                .collect::<Vec<_>>()
                .join(" AND ")
        )
    }
}
fn filtered(c: &kalq_engine::Conn, sql: &str, conds: &[(String, String)]) -> Result<String> {
    Ok(wrap(sql, &matching_conditions(c, sql, conds)?))
}
/// Saved chart spec (`charts/<name>.yaml`) as JSON.
fn load_chart_value(ctx: &Ctx, name: &str) -> Result<Value> {
    let p = path(ctx, name)?;
    let chart = std::path::Path::new("charts").join(p.file_name().unwrap());
    let text = std::fs::read_to_string(super::contain_path(&ctx.project.dir, &chart)?)?;
    Ok(serde_yaml::from_str::<Value>(&text)?)
}
/// Parameter ids a tile references, including inside its saved chart.
fn tile_param_refs(ctx: &Ctx, t: &DashboardTile) -> std::collections::BTreeSet<String> {
    let mut refs = t.referenced_params();
    if let Some(v) = t.chart.as_ref().and_then(|n| load_chart_value(ctx, n).ok()) {
        kalq_core::referenced_params_value(&v, &mut refs);
    }
    refs
}
/// Tile with every placeholder substituted; a saved chart that uses parameters is inlined.
fn substituted_tile(
    ctx: &Ctx,
    t: &DashboardTile,
    bindings: &BTreeMap<String, ParamBinding>,
) -> Result<DashboardTile> {
    if bindings.is_empty() {
        return Ok(t.clone());
    }
    let mut out = t.substituted(bindings);
    if let Some(n) = &t.chart {
        let v = load_chart_value(ctx, n)?;
        let mut refs = Default::default();
        kalq_core::referenced_params_value(&v, &mut refs);
        if refs.iter().any(|r| bindings.contains_key(r)) {
            out.spec = Some(kalq_core::substitute_value(&v, bindings));
            out.chart = None;
        }
    }
    Ok(out)
}
#[derive(Clone)]
struct TileSource {
    spec: Option<ChartSpec>,
    sql: String,
    order: Option<kalq_viz::SortTerm>,
}

fn chart(ctx: &Ctx, t: &DashboardTile) -> Result<TileSource> {
    let v = if let Some(n) = &t.chart {
        // Contained read (HEAD rule): load_chart_value goes through contain_path.
        load_chart_value(ctx, n)?
    } else {
        t.spec.clone().unwrap_or(Value::Null)
    };
    let mut spec: Option<ChartSpec> = if v.is_null() {
        None
    } else {
        Some(serde_json::from_value(v.clone())?)
    };
    if let Some(s) = &mut spec {
        super::chart_visuals::resolve_visual(ctx, s)?;
        super::measures::resolve_spec_measures(ctx, s)?;
        s.validate().map_err(OpError::invalid)?;
    }
    let (sql, order) = if let Some(s) = &t.sql {
        let sql = if let Some(mname) = s.trim().strip_prefix("measure:") {
            super::measures::kpi_measure_sql(ctx, mname.trim())?
        } else {
            s.clone()
        };
        (sql, None)
    } else if let Some(s) = v.pointer("/source/sql").and_then(Value::as_str) {
        (s.into(), None)
    } else if let Some(s) = v.pointer("/source/table").and_then(Value::as_str) {
        if let Some(spec) = &spec {
            super::model::chart_source_with_order(ctx, s, spec)?
        } else {
            (format!("SELECT * FROM {}", ctx.table_ref(s)), None)
        }
    } else {
        return Err(OpError::invalid("tile needs sql or chart source"));
    };
    validate_read_only_sql(&ctx.engine, &sql)?;
    ctx.engine.check_single_read(&sql)?;
    Ok(TileSource {
        spec,
        sql: sql.trim().trim_end_matches(';').into(),
        order,
    })
}
fn tile(
    c: &kalq_engine::Conn,
    t: &DashboardTile,
    spec: Option<&ChartSpec>,
    sql: &str,
    conds: &[(String, String)],
    source_order: Option<kalq_viz::SortTerm>,
) -> Result<(Value, Vec<String>)> {
    let sql = filtered(c, sql, conds)?;
    // Execution-time guard on the filtered text that runs (it is also embedded in a view).
    kalq_engine::check_single_read_on(c, &sql)?;
    let (data, intent) = if let Some(s) = spec {
        c.execute_batch(&format!(
            "CREATE OR REPLACE TEMP VIEW __dash_source AS {sql}"
        ))
        .map_err(db_error)?;
        let (sql, mut intent) = kalq_viz::sql::chart_query(s, "__dash_source", 10_000);
        if intent.is_empty() {
            intent.extend(source_order);
        }
        (query(c, &sql)?, intent)
    } else {
        (query(c, &sql)?, Vec::new())
    };
    let columns = data.columns.clone();
    let mut out = json!({"id":t.id,"kind":t.kind,"meta":{"rows_plotted":data.rows.len()}});
    if let Some(s) = spec {
        out["option"] = kalq_viz::echarts::to_echarts_option_with_order(s, &data, &intent);
        let e = &s.encodings;
        out["meta"]["fields"] = json!({
            "x": e.x.as_ref().map(|e| &e.field),
            "y": e.y.as_ref().map(|e| &e.field),
            "color": e.color.as_ref().map(|e| &e.field),
            "geo": e.geo.as_ref().map(|e| &e.field),
            "time": e.time.as_ref().map(|e| &e.field)
        });
        out["meta"]["title"] = json!(t.title.as_ref().or(s.title.as_ref()));
        out["mark"] = serde_json::to_value(s.mark)?;
        out["rows"] = json!(data.rows.len());
        out["table"] = serde_json::to_value(&data)?;
    } else if t.kind == "rank" {
        out["rank"] = rank(t, &data);
    } else if t.kind == "kpi" {
        let i = data
            .col_index_ignore_case("v")
            .ok_or_else(|| OpError::invalid("KPI needs column v"))?;
        // A whole number beyond 64 bits arrives as text; the tile shows a rounded amount.
        let number = |v: &Value| match v.as_str().and_then(|s| s.parse::<i128>().ok()) {
            Some(n) if i64::try_from(n).is_err() => json!(n as f64),
            _ => v.clone(),
        };
        let spark: Vec<_> = data.rows.iter().map(|r| number(&r[i])).collect();
        let value = spark.last().and_then(Value::as_f64);
        let prev = spark.iter().rev().nth(1).and_then(Value::as_f64);
        let delta = value.zip(prev).map(|(v, p)| v - p);
        out["kpi"] = json!({"value":value,"delta":delta,"delta_pct":delta.zip(prev).and_then(|(d,p)|if p==0.{None}else{Some(100.*d/p.abs())}),"spark":spark});
    } else {
        out["table"] = serde_json::to_value(data)?
    }
    Ok((out, columns))
}
/// `rank` tiles: `label, value[, sub]` rows (by name, else by position), first `limit` (10).
fn rank(t: &DashboardTile, data: &DataTable) -> Value {
    let named = |n: &str| data.col_index_ignore_case(n);
    let li = named("label").unwrap_or(0);
    let vi = named("value").unwrap_or(if li == 1 { 0 } else { 1 });
    let si = named("sub").or_else(|| (0..data.columns.len()).find(|&i| i != li && i != vi));
    let limit = t.extra.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
    let rows: Vec<Value> = data
        .rows
        .iter()
        .take(limit)
        .map(|r| {
            let cell = |i: usize| r.get(i).cloned().unwrap_or(Value::Null);
            let mut o = json!({"label":cell(li),"value":cell(vi)});
            if let Some(i) = si {
                o["sub"] = cell(i);
            }
            o
        })
        .collect();
    json!({"rows":rows,"total":data.rows.len()})
}
fn render_one(
    c: &kalq_engine::Conn,
    t: &DashboardTile,
    source: Result<Option<TileSource>>,
    plan: Result<cross::TilePlan>,
    theme: Option<&str>,
) -> Result<Value> {
    let cross::TilePlan {
        conds,
        highlights,
        mut notes,
    } = plan?;
    let Some(TileSource {
        mut spec,
        sql,
        order,
    }) = source?
    else {
        return Ok(
            json!({"id":t.id,"kind":t.kind,"markdown":t.markdown,"filter":t.filter,"meta":{}}),
        );
    };
    if let (Some(s), Some(theme)) = (&mut spec, theme) {
        s.theme = serde_json::from_value(json!(theme))?;
    }
    let c = c.try_clone().map_err(db_error)?;
    let mut relations = vec![];
    let mut applied_fields: Vec<String> = vec![];
    // ChartSpec sources are wrapped before the viz SQL compiler aggregates them.
    // KPI/table SQL already contains its aggregation, so wrap its input relations.
    if spec.is_none() && !conds.is_empty() {
        let tables=query(&c,"SELECT table_catalog,table_schema,table_name FROM information_schema.tables WHERE table_schema NOT IN ('information_schema','pg_catalog') AND table_catalog <> 'temp'")?;
        for (index, row) in tables.rows.into_iter().enumerate() {
            let catalog = row[0].as_str().unwrap_or("memory");
            let schema = row[1].as_str().unwrap_or("main");
            let name = row[2].as_str().unwrap_or("");
            if !source::references_relation(&sql, catalog, schema, name) {
                continue;
            }
            let base = format!(
                "SELECT * FROM {}.{}.{}",
                quote_ident(catalog),
                quote_ident(schema),
                quote_ident(name)
            );
            let matching = matching_conditions(&c, &base, &conds)?;
            applied_fields.extend(matching.iter().map(|(f, _)| f.clone()));
            let filtered = wrap(&base, &matching);
            if filtered == base {
                continue;
            }
            let local = format!("__dash_filtered_{index}");
            c.execute_batch(&format!(
                "CREATE TEMP VIEW {} AS {filtered}",
                quote_ident(&local)
            ))
            .map_err(db_error)?;
            relations.push((catalog.into(), schema.into(), name.into(), local));
            if schema == "main" {
                c.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {} AS {filtered}",
                    quote_ident(name)
                ))
                .map_err(db_error)?;
            }
        }
    }
    let sql = source::localize(&sql, &relations);
    let residual: Vec<_> = conds
        .into_iter()
        .filter(|(field, _)| !applied_fields.iter().any(|f| f.eq_ignore_ascii_case(field)))
        .collect();
    let (mut out, columns) = tile(&c, t, spec.as_ref(), &sql, &residual, order)?;
    // Highlight-mode clicks do not filter; the UI dims marks whose field value is not listed.
    let mut marks = vec![];
    for (field, values) in highlights {
        let name = field.rsplit('.').next().unwrap_or(&field);
        match columns.iter().find(|c| c.eq_ignore_ascii_case(name)) {
            Some(col) => marks.push(json!({"field":col,"values":values})),
            None => notes.push(format!(
                "Not highlighted by {field}: column not shown in this tile"
            )),
        }
    }
    if !marks.is_empty() {
        out["highlight"] = json!(marks);
    }
    if !notes.is_empty() {
        out["cross_note"] = json!(notes.join("; "));
    }
    Ok(out)
}

pub fn render(ctx: &Ctx, name: &str, r: &RenderRequest) -> Result<Value> {
    let d = match &r.dashboard {
        Some(d) => {
            d.validate()?;
            d.clone()
        }
        None => get(ctx, name)?,
    };
    let page = d
        .pages
        .iter()
        .find(|p| r.page.as_ref().is_none_or(|id| id == &p.id))
        .ok_or_else(|| OpError::invalid("page not found"))?;
    let resolved = params::resolve(ctx, &d)?;
    let (values, bindings) = params::bind(&resolved, &r.params)?;
    // Validate user SQL before dispatch. Workers share a database through cloned
    // connections; each tile gets its own temporary-view namespace.
    let catalog = cross::Lazy::default();
    let jobs: Vec<_> = page
        .tiles
        .iter()
        .map(|t| prepare(ctx, &d, r, t, &resolved, &values, &bindings, &catalog))
        .collect();
    let theme = r.theme.as_deref().unwrap_or(&d.theme);
    let tiles = run_jobs(ctx, &jobs, theme)?;
    Ok(json!({"page":page.id,"params":values,"tiles":tiles}))
}

/// A tile ready to execute: substituted definition, validated source and filter plan.
struct Job {
    t: DashboardTile,
    source: Result<Option<TileSource>>,
    plan: Result<cross::TilePlan>,
    /// Complete output for tiles that run no SQL (gallery).
    ready: Option<Value>,
    /// Fields echoed onto the rendered tile (title, format, on_click).
    decor: serde_json::Map<String, Value>,
}

#[allow(clippy::too_many_arguments)]
fn prepare(
    ctx: &Ctx,
    d: &Dashboard,
    r: &RenderRequest,
    t: &DashboardTile,
    resolved: &[params::Resolved],
    values: &BTreeMap<String, Value>,
    bindings: &BTreeMap<String, ParamBinding>,
    catalog: &cross::Lazy,
) -> Job {
    let mut decor = serde_json::Map::new();
    let refs = if resolved.is_empty() {
        Default::default()
    } else {
        tile_param_refs(ctx, t)
    };
    // Field-parameter options may carry a format; the tile's own format overrides it.
    let mut format = serde_json::Map::new();
    for p in resolved.iter().filter(|p| refs.contains(&p.def.id)) {
        if let Some(Value::Object(f)) = values
            .get(&p.def.id)
            .and_then(|v| p.def.option_for(v))
            .and_then(|o| o.format.clone())
        {
            format.extend(f);
        }
    }
    let sub = substituted_tile(ctx, t, bindings);
    let st = sub.as_ref().unwrap_or(t);
    for (k, v) in &st.format {
        format.insert(k.clone(), v.clone());
    }
    if !format.is_empty() {
        decor.insert("format".into(), Value::Object(format));
    }
    if let Some(title) = &st.title {
        decor.insert("title".into(), json!(title));
    }
    if let Some(c) = st.extra.get("on_click") {
        decor.insert("on_click".into(), c.clone());
    }
    let t = st.clone();
    if t.kind == "gallery" {
        let ready = match sub {
            Ok(_) => gallery(ctx, &t, bindings)
                .map(|g| json!({"id":t.id,"kind":t.kind,"meta":{},"gallery":g})),
            Err(e) => Err(e),
        }
        .unwrap_or_else(|e| json!({"id":t.id,"kind":t.kind,"meta":{},"error":e.message}));
        return Job {
            t,
            source: Ok(None),
            plan: Ok(Default::default()),
            ready: Some(ready),
            decor,
        };
    }
    let source = match sub {
        Err(e) => Err(e),
        Ok(_) if matches!(t.kind.as_str(), "text" | "slicer") => Ok(None),
        Ok(_) => chart(ctx, &t).map(Some),
    };
    let sql = source
        .as_ref()
        .ok()
        .and_then(|s| s.as_ref().map(|s| s.sql.as_str()));
    if let Some(sql) = sql {
        let warnings = ctx.calc_error_warnings_with(sql, &catalog.errors);
        if !warnings.is_empty() {
            decor.insert("warnings".into(), json!(warnings));
        }
    }
    let plan = cross::plan(ctx, d, r, &t, sql, catalog, bindings);
    let source = source.and_then(|s| {
        s.map(|mut source| {
            let conds = &plan.as_ref().map_err(Clone::clone)?.conds;
            source.sql = super::model::filter_source(ctx, &source.sql, conds)?;
            Ok(source)
        })
        .transpose()
    });
    Job {
        t,
        source,
        plan,
        ready: None,
        decor,
    }
}

/// Execute prepared tiles on up to four cloned connections, preserving order.
fn run_jobs(ctx: &Ctx, jobs: &[Job], theme: &str) -> Result<Vec<Value>> {
    std::thread::scope(|scope| {
        let mut handles = vec![];
        for chunk in jobs.chunks(jobs.len().div_ceil(4).max(1)) {
            let c = ctx.engine.read_conn()?;
            handles.push(scope.spawn(move || {
                chunk
                    .iter()
                    .map(|j| {
                        let mut out = match &j.ready {
                            Some(v) => v.clone(),
                            None => render_one(
                                &c,
                                &j.t,
                                j.source.clone(),
                                j.plan.clone(),
                                Some(theme),
                            )
                            .unwrap_or_else(
                                |e| json!({"id":j.t.id,"kind":j.t.kind,"meta":{},"error":e.message}),
                            ),
                        };
                        if let Value::Object(o) = &mut out {
                            o.extend(j.decor.clone());
                        }
                        out
                    })
                    .collect::<Vec<_>>()
            }));
        }
        let mut tiles = vec![];
        for h in handles {
            tiles.extend(
                h.join()
                    .map_err(|_| OpError::invalid("tile worker panicked"))?,
            );
        }
        Ok::<_, OpError>(tiles)
    })
}

/// Gallery entries `{name,title,group,mark}`. `groups` is a map (alphabetical) or an ordered
/// list of one-key maps `[{Label: [names]}]`; `charts` lists ungrouped names; neither = all.
fn gallery(
    ctx: &Ctx,
    t: &DashboardTile,
    bindings: &BTreeMap<String, ParamBinding>,
) -> Result<Vec<Value>> {
    let mut items: Vec<(String, Option<String>)> = vec![];
    let mut add_group = |label: Option<&str>, names: &Value| {
        for n in names
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            items.push((n.to_owned(), label.map(str::to_owned)));
        }
    };
    match t.extra.get("groups") {
        Some(Value::Object(m)) => m.iter().for_each(|(k, v)| add_group(Some(k), v)),
        Some(Value::Array(a)) => {
            for g in a {
                if let Some(m) = g.as_object() {
                    m.iter().for_each(|(k, v)| add_group(Some(k), v));
                }
            }
        }
        _ => {}
    }
    if let Some(c) = t.extra.get("charts") {
        add_group(None, c);
    }
    if !t.extra.contains_key("groups") && !t.extra.contains_key("charts") {
        let mut names: Vec<_> = ctx.project.charts.iter().map(|c| c.name.clone()).collect();
        names.sort();
        items.extend(names.into_iter().map(|n| (n, None)));
    }
    items
        .into_iter()
        .map(|(name, group)| {
            let v = load_chart_value(ctx, &name)
                .map_err(|e| OpError::invalid(format!("gallery chart '{name}': {}", e.message)))?;
            let title = v
                .get("title")
                .and_then(Value::as_str)
                .map(|s| kalq_core::substitute(s, bindings));
            Ok(json!({"name":name,"title":title,"group":group,"mark":v.get("mark")}))
        })
        .collect()
}

/// Parameters with resolved value lists (`GET /api/dashboards/{name}/params`).
pub fn params(ctx: &Ctx, name: &str) -> Result<Vec<Value>> {
    let d = get(ctx, name)?;
    Ok(params::describe(&params::resolve(ctx, &d)?))
}
fn observed_values(ctx: &Ctx, name: &str, id: &str, bounds: bool) -> Result<Vec<Value>> {
    let d = get(ctx, name)?;
    let f = d
        .filters
        .iter()
        .find(|f| f.id == id)
        .ok_or_else(|| OpError::new("not_found", "filter not found"))?;
    if let Some(sql) = &f.source {
        validate_read_only_sql(&ctx.engine, sql)?;
        let sql = sql.trim().trim_end_matches(';');
        ctx.engine.check_single_read(sql)?;
        let columns = ctx
            .engine
            .query_checked(&format!("SELECT * FROM ({sql}\n) _s LIMIT 0"))?
            .columns;
        let column = columns
            .first()
            .ok_or_else(|| OpError::invalid("filter source has no columns"))?;
        return select_values(ctx, sql, &column.name, bounds);
    }
    let c = ctx.engine.read_conn()?;
    for p in &d.pages {
        for t in &p.tiles {
            if let Ok(source) = chart(ctx, t) {
                let sql = source.sql;
                let data = query(&c, &format!("SELECT * FROM ({sql}\n) _s LIMIT 0"))?;
                if data
                    .columns
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(&f.field))
                {
                    return select_values(ctx, &sql, &f.field, bounds);
                }
            }
        }
    }
    // A KPI may aggregate the slicer column away. Enumerate it from the underlying
    // project relations rather than from the aggregate output.
    let sources: Vec<String> = d
        .pages
        .iter()
        .flat_map(|p| &p.tiles)
        .filter_map(|t| {
            chart(ctx, t)
                .ok()
                .map(|source| source.sql.to_ascii_lowercase())
        })
        .collect();
    let relations=query(&c,"SELECT table_catalog,table_schema,table_name FROM information_schema.tables WHERE table_schema NOT IN ('information_schema','pg_catalog')")?;
    let mut queries = vec![];
    for row in relations.rows {
        let name = row[2].as_str().unwrap_or("");
        if !sources.iter().any(|s| {
            s.split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| word.eq_ignore_ascii_case(name))
        }) {
            continue;
        }
        let relation = format!(
            "{}.{}.{}",
            quote_ident(row[0].as_str().unwrap_or("memory")),
            quote_ident(row[1].as_str().unwrap_or("main")),
            quote_ident(name)
        );
        let cols = query(&c, &format!("SELECT * FROM {relation} LIMIT 0"))?.columns;
        if cols.iter().any(|c| c.eq_ignore_ascii_case(&f.field)) {
            queries.push(format!(
                "SELECT {} AS value FROM {relation}",
                quote_ident(&f.field)
            ));
        }
    }
    if queries.is_empty() {
        return Ok(vec![]);
    }
    select_values(ctx, &queries.join(" UNION ALL "), "value", bounds)
}

fn select_values(ctx: &Ctx, sql: &str, field: &str, bounds: bool) -> Result<Vec<Value>> {
    let field = quote_ident(field);
    let projection = if bounds {
        format!("min({field}), max({field})")
    } else {
        format!("DISTINCT {field}")
    };
    let tail = if bounds { "" } else { "ORDER BY 1 LIMIT 10000" };
    let result = ctx.engine.query(&format!(
        "SELECT {projection} FROM ({sql}\n) _values WHERE {field} IS NOT NULL {tail}"
    ))?;
    if bounds {
        Ok(result
            .rows
            .into_iter()
            .next()
            .unwrap_or_else(|| vec![Value::Null, Value::Null]))
    } else {
        Ok(result
            .rows
            .into_iter()
            .filter_map(|r| r.into_iter().next())
            .collect())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FilterValues {
    List { values: Vec<Value> },
    Range { min: Value, max: Value },
}

// Preserve comparisons used by callers of the former list-only return value.
impl PartialEq<Vec<Value>> for FilterValues {
    fn eq(&self, values: &Vec<Value>) -> bool {
        matches!(self, Self::List { values: actual } if actual == values)
    }
}

pub fn filter_values(ctx: &Ctx, name: &str, id: &str) -> Result<FilterValues> {
    let d = get(ctx, name)?;
    let f = d
        .filters
        .iter()
        .find(|f| f.id == id)
        .ok_or_else(|| OpError::new("not_found", "filter not found"))?;
    if matches!(f.kind.as_str(), "range" | "date_range") {
        let values = observed_values(ctx, name, id, true)?;
        Ok(FilterValues::Range {
            min: values.first().cloned().unwrap_or(Value::Null),
            max: values.get(1).cloned().unwrap_or(Value::Null),
        })
    } else {
        Ok(FilterValues::List {
            values: observed_values(ctx, name, id, false)?,
        })
    }
}
/// Offline HTML with the minimal built-in renderer (see [`export_with`]).
pub fn export(ctx: &Ctx, name: &str) -> Result<String> {
    export::export(ctx, name, &OfflineAssets::default())
}
/// Offline HTML using Studio's offline renderer assets when given.
pub fn export_with(ctx: &Ctx, name: &str, assets: &OfflineAssets) -> Result<String> {
    export::export(ctx, name, assets)
}
pub use export::{OfflineAssets, Snapshot};
/// Snapshot payload only (used by tests and size measurements).
pub fn export_payload(ctx: &Ctx, name: &str) -> Result<Snapshot> {
    export::payload(ctx, name)
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    #[test]
    fn draft_cross_origin_and_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        crate::ops::init(tmp.path(), None).unwrap();
        let ctx = Ctx::open(tmp.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        let draft = json!({"pages":[{"id":"main","tiles":[
            {"id":"origin","kind":"chart","spec":{"title":"Draft chart","mark":"bar",
             "source":{"sql":"SELECT * FROM (VALUES ('A',1),('B',2)) t(category,v)"},
             "encoding":{"x":{"field":"category"},"y":{"field":"v"}}}},
            {"id":"other","kind":"table","sql":"SELECT * FROM (VALUES ('A',1),('B',2)) t(category,v)"}
        ]}]});
        let req = serde_json::from_value(json!({"dashboard":draft,"cross":[{"field":"category","values":["A"],"from":"origin"}]})).unwrap();
        let result = render(&ctx, "unsaved", &req).unwrap();
        assert_eq!(result["tiles"][0]["meta"]["fields"]["x"], "category");
        assert_eq!(result["tiles"][0]["meta"]["title"], "Draft chart");
        assert_eq!(
            result["tiles"][0]["option"]["series"][0]["data"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            result["tiles"][1]["table"]["rows"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn range_values_include_full_bounds() {
        let tmp = tempfile::tempdir().unwrap();
        crate::ops::init(tmp.path(), None).unwrap();
        let ctx = Ctx::open(tmp.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        let d = Dashboard::from_yaml(r#"filters:
- {id: n, field: n, kind: range, source: 'SELECT i n FROM range(10002) t(i)'}
- {id: d, field: d, kind: date_range, source: "SELECT DATE '2024-01-01' d UNION ALL SELECT DATE '2024-12-31'"}"#).unwrap();
        put(&ctx, "bounds", &d).unwrap();
        assert_eq!(
            serde_json::to_value(filter_values(&ctx, "bounds", "n").unwrap()).unwrap(),
            json!({"min":0,"max":10001})
        );
        assert_eq!(
            serde_json::to_value(filter_values(&ctx, "bounds", "d").unwrap()).unwrap(),
            json!({"min":"2024-01-01","max":"2024-12-31"})
        );
    }
}
