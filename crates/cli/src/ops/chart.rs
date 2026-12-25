//! Charts and dashboards. A saved chart lives in `charts/<name>.yaml`: the `ChartSpec` fields
//! plus a `source:` key (`{table: T}` or `{sql: "..."}`) so it can be re-rendered later.

use super::{contain_path, validate_read_only_sql, Ctx};
use crate::error::{OpError, Result};
use kalq_core::ChartDef;
use kalq_engine::quote_ident;
use kalq_viz::{Aggregate, ChartSpec, DataTable, Encoding, Mark};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const MAX_MARKS: usize = 10_000;
const SRC_VIEW: &str = "__kalq_chart_src";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ChartSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ChartArgs {
    pub table: Option<String>,
    pub sql: Option<String>,
    /// Chart spec as a YAML/JSON file.
    pub spec_file: Option<PathBuf>,
    /// Inline spec (MCP).
    pub spec: Option<Value>,
    pub mark: Option<String>,
    pub x: Option<String>,
    pub y: Option<String>,
    pub agg: Option<String>,
    pub color: Option<String>,
    pub size: Option<String>,
    pub time: Option<String>,
    pub title: Option<String>,
    pub out: Option<PathBuf>,
    pub save: Option<String>,
    /// Untrusted caller: validate the chart's SQL source even when the project is writable.
    #[serde(skip)]
    pub validate_sql: bool,
    /// Do not write the HTML file; return it in `ChartOut::html` instead.
    #[serde(skip)]
    pub inline: bool,
}

#[derive(Debug, Serialize)]
pub struct ChartOut {
    pub warnings: Vec<String>,
    pub out: Option<String>,
    /// Rendered page for inline requests and read-only contexts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    pub mark: Mark,
    pub rows: usize,
    pub saved: Option<String>,
    pub spec_path: Option<String>,
}

pub fn parse_mark(s: &str) -> Result<Mark> {
    serde_yaml::from_str::<Mark>(&s.to_ascii_lowercase().replace('-', "_"))
        .map_err(|_| OpError::usage(format!("unknown mark '{s}'")))
}

pub fn parse_agg(s: &str) -> Result<Aggregate> {
    let l = s.to_ascii_lowercase();
    let l = match l.as_str() {
        "avg" | "average" => "mean",
        o => o,
    };
    serde_yaml::from_str::<Aggregate>(l)
        .map_err(|_| OpError::usage(format!("unknown aggregate '{s}'")))
}

fn build_spec(a: &ChartArgs) -> Result<(ChartSpec, ChartSource)> {
    let mut src = ChartSource::default();
    let mut spec = if let Some(v) = &a.spec {
        src =
            serde_json::from_value::<ChartSource>(v.get("source").cloned().unwrap_or(Value::Null))
                .unwrap_or_default();
        serde_json::from_value::<ChartSpec>(v.clone())?
    } else if let Some(p) = &a.spec_file {
        let text = std::fs::read_to_string(p)
            .map_err(|e| OpError::new("io", format!("cannot read {}: {e}", p.display())))?;
        #[derive(Deserialize)]
        struct S {
            #[serde(default)]
            source: ChartSource,
        }
        src = serde_yaml::from_str::<S>(&text)?.source;
        serde_yaml::from_str::<ChartSpec>(&text)?
    } else {
        let m = a
            .mark
            .as_deref()
            .ok_or_else(|| OpError::usage("--mark is required (or give --spec)"))?;
        ChartSpec::new(parse_mark(m)?)
    };
    if let (Some(_), true) = (&a.mark, a.spec.is_some() || a.spec_file.is_some()) {
        let previous_mark = spec.mark;
        spec.mark = parse_mark(a.mark.as_deref().unwrap())?;
        if previous_mark != spec.mark && spec.mark.is_scatter_like() && a.agg.is_none() {
            for e in [
                &mut spec.encodings.x,
                &mut spec.encodings.y,
                &mut spec.encodings.z,
                &mut spec.encodings.color,
                &mut spec.encodings.size,
                &mut spec.encodings.opacity,
                &mut spec.encodings.shape,
            ]
            .into_iter()
            .flatten()
            {
                e.aggregate = Aggregate::None;
            }
        }
    }
    let agg = a.agg.as_deref().map(parse_agg).transpose()?;
    if let Some(x) = &a.x {
        spec.encodings.x = Some(Encoding::new(x));
    }
    if let Some(y) = &a.y {
        let mut e = Encoding::new(y);
        if let Some(g) = agg {
            e.aggregate = g;
        }
        spec.encodings.y = Some(e);
    } else if let (Some(g), Some(y)) = (agg, spec.encodings.y.as_mut()) {
        y.aggregate = g;
    }
    if let Some(c) = &a.color {
        spec.encodings.color = Some(Encoding::new(c));
    }
    if let Some(c) = &a.size {
        spec.encodings.size = Some(Encoding::new(c));
    }
    if let Some(c) = &a.time {
        spec.encodings.time = Some(Encoding::new(c));
    }
    if let Some(t) = &a.title {
        spec.title = Some(t.clone());
    }
    if a.table.is_some() || a.sql.is_some() {
        src = ChartSource {
            table: a.table.clone(),
            sql: a.sql.clone(),
        };
    }
    Ok((spec, src))
}

pub(super) struct ChartRows {
    pub(super) data: DataTable,
    pub(super) intent: Vec<kalq_viz::SortTerm>,
    source_rows: Option<u64>,
}

/// Aggregate through the engine and return the rows the chart needs.
fn run_chart(ctx: &Ctx, spec: &ChartSpec, src: &ChartSource, validate: bool) -> Result<ChartRows> {
    let mut resolved_spec = spec.clone();
    super::measures::resolve_spec_measures(ctx, &mut resolved_spec)?;
    let spec = &resolved_spec;
    spec.validate().map_err(OpError::invalid)?;
    let (inner, source_order) = if let (Some(table), None) = (&src.table, &src.sql) {
        super::model::chart_source_with_order(ctx, table, spec)?
    } else {
        (
            ctx.source_sql(src.table.as_deref(), src.sql.as_deref())?,
            None,
        )
    };
    if validate || ctx.read_only {
        super::validate_read_only_sql(&ctx.engine, &inner)?;
        // Execution-time guard: the text embedded below is exactly one read statement.
        ctx.engine.check_single_read(&inner)?;
    }
    // A view keeps the source lazy; some statements (dynamic PIVOT) cannot live in a view, so
    // fall back to a temporary table.
    let q = quote_ident(SRC_VIEW);
    if ctx
        .engine
        .exec(&format!("CREATE OR REPLACE TEMP VIEW {q} AS {inner}"))
        .is_err()
    {
        ctx.engine
            .exec(&format!("CREATE OR REPLACE TEMP TABLE {q} AS {inner}"))?;
    }
    // Raw point marks default to a 50,000-row stratified sample for 2D scatter (or spec.max_marks).
    let cap = if spec.mark.is_scatter_like() {
        0
    } else {
        MAX_MARKS
    };
    let (sql, mut intent) = kalq_viz::sql::chart_query(spec, SRC_VIEW, cap);
    if intent.is_empty() {
        intent.extend(source_order);
    }
    let source_rows = ctx
        .engine
        .query(&format!("SELECT COUNT(*) FROM {q}"))
        .ok()
        .and_then(|r| {
            r.rows
                .first()
                .and_then(|r| r.first())
                .and_then(Value::as_u64)
        });
    let r = ctx.engine.query(&sql);
    let _ = ctx.engine.exec(&format!("DROP VIEW IF EXISTS {q}"));
    let _ = ctx.engine.exec(&format!("DROP TABLE IF EXISTS {q}"));
    let r = r?;
    Ok(ChartRows {
        data: DataTable::new(r.columns.iter().map(|c| c.name.clone()).collect(), r.rows),
        intent,
        source_rows,
    })
}

/// Rows shown in the builder's accessible "Chart data" table (the plotted data, by field name).
const TABLE_PREVIEW_ROWS: usize = 200;

#[derive(Debug, Serialize)]
pub struct TablePreview {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub total: usize,
}

fn preview(data: &DataTable) -> TablePreview {
    TablePreview {
        columns: data.columns.clone(),
        rows: data.rows.iter().take(TABLE_PREVIEW_ROWS).cloned().collect(),
        total: data.len(),
    }
}

fn write_text(path: &Path, text: &str) -> Result<()> {
    if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, text)?;
    Ok(())
}

/// `name` is one plain file name: not empty, no separator, not `.` or `..`, not absolute.
fn plain_file_name(name: &str) -> Result<()> {
    use std::path::Component;
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(n)), None) if n == name && !name.contains(['/', '\\']) => Ok(()),
        _ => Err(OpError::invalid(format!(
            "'{name}' must be a plain file name (no folders, '..' or absolute path)"
        ))),
    }
}

/// `p` (relative to the project) with its folder resolved and confined to the project and its
/// last component kept as written (a plain name, never resolved), for [`write_confined`].
fn confined_leaf(project_dir: &Path, p: &Path) -> Result<PathBuf> {
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| OpError::invalid(format!("'{}' must name a file", p.display())))?;
    plain_file_name(name)?;
    let parent = p.parent().filter(|d| !d.as_os_str().is_empty());
    let dir = contain_path(project_dir, parent.unwrap_or(Path::new(".")))?;
    Ok(dir.join(name))
}

/// Write `text` to `path` (its folder already confined to the project) without following a link at the
/// last component: an existing link or non-file there is refused, and the text goes to a new
/// temp file in the same folder that is renamed over `path`, so a link put there in between is
/// replaced, never written through.
fn write_confined(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| OpError::invalid(format!("'{}' has no folder", path.display())))?;
    std::fs::create_dir_all(parent)?;
    match std::fs::symlink_metadata(path) {
        Ok(m) if !m.file_type().is_file() => {
            return Err(OpError::new(
                "forbidden",
                format!(
                    "'{}' is a link or not a plain file; not writing through it",
                    path.display()
                ),
            ))
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut b = tempfile::Builder::new();
    b.prefix(".kalq-chart-");
    // Same mode as `std::fs::write` (0o666 less the umask), not the temp-file default 0o600.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        b.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let mut tmp = b.tempfile_in(parent)?;
    tmp.write_all(text.as_bytes())?;
    tmp.persist(path).map_err(|e| OpError::from(e.error))?;
    Ok(())
}

fn check_chart_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(OpError::invalid(
            "chart name may only contain letters, digits, '_' and '-'",
        ))
    }
}

fn save_chart_spec(
    ctx: &mut Ctx,
    name: &str,
    spec: &ChartSpec,
    src: &ChartSource,
) -> Result<String> {
    check_chart_name(name)?;
    let rel = format!("charts/{name}.yaml");
    let mut v = serde_yaml::to_value(spec)?;
    if let serde_yaml::Value::Mapping(m) = &mut v {
        m.insert("source".into(), serde_yaml::to_value(src)?);
    }
    write_text(&ctx.project.resolve(&rel), &serde_yaml::to_string(&v)?)?;
    match ctx
        .project
        .charts
        .iter_mut()
        .find(|c| c.name.eq_ignore_ascii_case(name))
    {
        Some(c) => c.spec_path = rel.clone(),
        None => ctx.project.charts.push(ChartDef {
            name: name.to_string(),
            spec_path: rel.clone(),
        }),
    }
    ctx.project.save()?;
    Ok(rel)
}

#[derive(Debug, Serialize)]
pub struct ChartOptionOut {
    pub warnings: Vec<String>,
    pub option: Value,
    pub mark: Mark,
    pub rows: usize,
    /// What was plotted: source rows, sampling, aggregation (the UI discloses this).
    pub meta: kalq_viz::spec::ChartMeta,
    /// The plotted data, one column per field, for the accessible data table.
    pub table: TablePreview,
    pub spec: ChartSpec,
    pub saved: Option<String>,
    pub spec_path: Option<String>,
}

/// Build an ECharts option JSON from a chart spec (and optionally save the chart YAML).
pub fn chart_option(ctx: &mut Ctx, a: &ChartArgs) -> Result<ChartOptionOut> {
    if a.save.is_some() {
        ctx.ensure_writable("saving charts")?;
    }
    let (mut spec, src) = build_spec(a)?;
    if src.table.is_none() && src.sql.is_none() {
        return Err(OpError::usage("a table name or --sql is required"));
    }
    super::chart_visuals::resolve_visual(ctx, &mut spec)?;
    // Saving writes the SQL into the project, so it is validated like any saved SQL (HEAD rule).
    let ChartRows {
        data,
        intent,
        source_rows,
    } = run_chart(ctx, &spec, &src, a.validate_sql || a.save.is_some())?;
    let (option, meta) = kalq_viz::echarts::to_echarts_option_with_order_and_meta(
        &spec,
        &data,
        &intent,
        source_rows,
    );
    let spec_path = match &a.save {
        Some(name) => Some(save_chart_spec(ctx, name, &spec, &src)?),
        None => None,
    };
    Ok(ChartOptionOut {
        warnings: ctx
            .calc_error_warnings(&ctx.source_sql(src.table.as_deref(), src.sql.as_deref())?),
        option,
        mark: spec.mark,
        rows: data.len(),
        meta,
        table: preview(&data),
        spec,
        saved: a.save.clone(),
        spec_path,
    })
}

/// Render a saved chart into an ECharts option JSON.
pub fn chart_saved_option(ctx: &Ctx, name: &str) -> Result<ChartOptionOut> {
    chart_saved_option_themed(ctx, name, None)
}

/// Like [`chart_saved_option`], but renders for the viewer's theme (`light`/`dark`) so text and
/// axis colours stay legible whatever theme the chart was saved under.
pub fn chart_saved_option_themed(
    ctx: &Ctx,
    name: &str,
    theme: Option<kalq_viz::Theme>,
) -> Result<ChartOptionOut> {
    let (
        mut spec,
        ChartRows {
            data,
            intent,
            source_rows,
        },
        src,
    ) = render_saved_meta(ctx, name)?;
    if let Some(t) = theme {
        spec.theme = t;
    }
    let (option, meta) = kalq_viz::echarts::to_echarts_option_with_order_and_meta(
        &spec,
        &data,
        &intent,
        source_rows,
    );
    let spec_path = ctx
        .project
        .charts
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
        .map(|c| c.spec_path.clone());
    Ok(ChartOptionOut {
        warnings: ctx
            .calc_error_warnings(&ctx.source_sql(src.table.as_deref(), src.sql.as_deref())?),
        option,
        mark: spec.mark,
        rows: data.len(),
        meta,
        table: preview(&data),
        spec,
        saved: Some(name.to_string()),
        spec_path,
    })
}

/// Render a standalone offline HTML dashboard string for saved charts.
pub fn dashboard_html(ctx: &Ctx, charts: Option<&[String]>, title: Option<&str>) -> Result<String> {
    let names: Vec<String> = match charts {
        Some(v) if !v.is_empty() => v.to_vec(),
        _ => ctx.project.charts.iter().map(|c| c.name.clone()).collect(),
    };
    if names.is_empty() {
        return Err(OpError::invalid(
            "no saved charts (create some with `kalq chart ... --save NAME`)",
        ));
    }
    let title = title.unwrap_or(&ctx.project.name);
    Ok(render_saved_dashboard(ctx, &names, title)?.0)
}

/// A saved chart a dashboard could not render; its card shows the message instead.
#[derive(Debug, Clone, Serialize)]
pub struct FailedChart {
    pub chart: String,
    pub code: String,
    pub message: String,
}

/// Render saved charts into one standalone page. A chart that fails gets an error card and the
/// others still render; if every chart fails, the first error is returned.
fn render_saved_dashboard(
    ctx: &Ctx,
    names: &[String],
    title: &str,
) -> Result<(String, Vec<FailedChart>)> {
    let mut rendered = vec![];
    let mut first_err = None;
    let mut warnings = vec![];
    let counts = super::eval::ErrorCounts::default();
    for n in names {
        match render_saved_meta(ctx, n) {
            Ok((spec, rows, src)) => {
                let source = ctx.source_sql(src.table.as_deref(), src.sql.as_deref())?;
                for w in ctx.calc_error_warnings_with(&source, &counts) {
                    warnings.push(format!("{n}: {w}"));
                }
                rendered.push(Ok((spec, rows)))
            }
            Err(e) => {
                rendered.push(Err(FailedChart {
                    chart: n.clone(),
                    code: e.code.clone(),
                    message: e.message.clone(),
                }));
                first_err.get_or_insert(e);
            }
        }
    }
    if let Some(e) = first_err.filter(|_| rendered.iter().all(|r| r.is_err())) {
        return Err(e);
    }
    let items: Vec<kalq_viz::DashboardItem<'_>> = rendered
        .iter()
        .map(|r| match r {
            Ok((spec, rows)) => kalq_viz::DashboardItem::Chart(spec, &rows.data),
            Err(f) => kalq_viz::DashboardItem::Error {
                title: &f.chart,
                message: &f.message,
            },
        })
        .collect();
    let order = rendered.iter().map(|r| {
        r.as_ref()
            .map(|(_, rows)| rows.intent.as_slice())
            .unwrap_or_default()
    });
    let html = html_with_warnings(
        kalq_viz::html::render_dashboard_items_html_with_order(title, &items, order),
        &warnings,
    );
    let failed = rendered.into_iter().filter_map(|r| r.err()).collect();
    Ok((html, failed))
}

pub fn chart(ctx: &mut Ctx, a: &ChartArgs) -> Result<ChartOut> {
    chart_impl(ctx, a, false)
}

/// Build a chart with its HTML output confined to the project.
pub fn chart_in_project(ctx: &mut Ctx, a: &ChartArgs) -> Result<ChartOut> {
    chart_impl(ctx, a, true)
}

fn chart_impl(ctx: &mut Ctx, a: &ChartArgs, in_project: bool) -> Result<ChartOut> {
    if let Some(name) = &a.save {
        ctx.ensure_writable("saving charts")?;
        check_chart_name(name)?;
    }
    let (mut spec, src) = build_spec(a)?;
    if src.table.is_none() && src.sql.is_none() {
        return Err(OpError::usage("a table name or --sql is required"));
    }
    super::chart_visuals::resolve_visual(ctx, &mut spec)?;
    let ChartRows { data, intent, .. } =
        run_chart(ctx, &spec, &src, a.validate_sql || a.save.is_some())?;
    let warnings =
        ctx.calc_error_warnings(&ctx.source_sql(src.table.as_deref(), src.sql.as_deref())?);
    let html = html_with_warnings(
        kalq_viz::html::render_html_with_order(&spec, &data, &intent),
        &warnings,
    );
    // Paths are built (and folders created) only once the chart has rendered.
    // (path, confined): a confined path is inside the project and its last component is
    // written without following a link (`write_confined`).
    let out_path = if a.inline || ctx.read_only {
        None
    } else {
        Some(match &a.out {
            Some(path) if in_project => (confined_leaf(&ctx.project.dir, path)?, true),
            // An explicit --out outside a studio session is the user's own choice of file.
            Some(path) => (path.clone(), false),
            None => {
                // The file name comes from --save: one plain name, checked before any path
                // is built (check_chart_name already ran for a save; this guards the join).
                let file = format!("{}.html", a.save.as_deref().unwrap_or("chart"));
                plain_file_name(&file)?;
                let dir = if in_project {
                    contain_path(&ctx.project.dir, Path::new("output"))?
                } else {
                    // Without --out the CLI writes into the project's cache, never the working
                    // directory (which may be a repository); the path is printed.
                    super::project_subdir(&ctx.project.dir, &[".cache", "charts"])?
                };
                (dir.join(file), true)
            }
        })
    };
    let mut out = None;
    let mut inline_html = None;
    if let Some((out_path, confined)) = out_path {
        if confined {
            write_confined(&out_path, &html)?;
        } else {
            write_text(&out_path, &html)?;
        }
        out = Some(out_path.display().to_string());
    } else {
        inline_html = Some(html);
    }

    let spec_path = match &a.save {
        Some(name) => Some(save_chart_spec(ctx, name, &spec, &src)?),
        None => None,
    };
    Ok(ChartOut {
        warnings,
        out,
        html: inline_html,
        mark: spec.mark,
        rows: data.len(),
        saved: a.save.clone(),
        spec_path,
    })
}

/// Load a saved chart for access to its rows. Returns (spec, data, source).
/// This omits generated query sort terms. Use `chart_saved_option` or
/// `chart_saved_html` for rendering so ranked legends and axes are retained.
pub fn render_saved(ctx: &Ctx, name: &str) -> Result<(ChartSpec, DataTable, ChartSource)> {
    let (spec, rows, src) = render_saved_meta(ctx, name)?;
    Ok((spec, rows.data, src))
}

/// Standalone offline HTML for one saved chart (`kalq_viz::render_html`).
pub fn chart_saved_html(ctx: &Ctx, name: &str) -> Result<String> {
    let (spec, rows, src) = render_saved_meta(ctx, name)?;
    let html = kalq_viz::html::render_html_with_order(&spec, &rows.data, &rows.intent);
    Ok(html_with_warnings(
        html,
        &ctx.calc_error_warnings(&ctx.source_sql(src.table.as_deref(), src.sql.as_deref())?),
    ))
}

pub(super) fn render_saved_meta(
    ctx: &Ctx,
    name: &str,
) -> Result<(ChartSpec, ChartRows, ChartSource)> {
    let def = ctx
        .project
        .charts
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| OpError::new("not_found", format!("saved chart '{name}'")))?;
    let a = ChartArgs {
        spec_file: Some(contain_path(&ctx.project.dir, Path::new(&def.spec_path))?),
        ..Default::default()
    };
    let (mut spec, src) = build_spec(&a)?;
    super::chart_visuals::resolve_visual(ctx, &mut spec)?;
    // A saved spec is a file in the project folder, which may come from someone else.
    let rows = run_chart(ctx, &spec, &src, true)?;
    Ok((spec, rows, src))
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DashboardArgs {
    pub charts: Option<Vec<String>>,
    pub out: PathBuf,
    pub title: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DashboardOut {
    pub out: String,
    pub charts: Vec<String>,
    /// Charts that could not be rendered; each shows its error in its card.
    pub failed: Vec<FailedChart>,
}

pub fn dashboard(ctx: &Ctx, a: &DashboardArgs) -> Result<DashboardOut> {
    let names: Vec<String> = match &a.charts {
        Some(v) if !v.is_empty() => v.clone(),
        _ => ctx.project.charts.iter().map(|c| c.name.clone()).collect(),
    };
    if names.is_empty() {
        return Err(OpError::invalid(
            "no saved charts (create some with `kalq chart ... --save NAME`)",
        ));
    }
    let title = a.title.clone().unwrap_or_else(|| ctx.project.name.clone());
    let (html, failed) = render_saved_dashboard(ctx, &names, &title)?;
    write_text(&a.out, &html)?;
    Ok(DashboardOut {
        out: a.out.display().to_string(),
        charts: names,
        failed,
    })
}

pub fn chart_list(ctx: &Ctx) -> Vec<String> {
    ctx.project.charts.iter().map(|c| c.name.clone()).collect()
}

// ---------------------------------------------------------------- saved SQL views
//
// A notebook result becomes a chart source by saving its SQL as a named view. Views live in
// `project.yaml` under `views:` (`- {name, sql}`), are registered in the engine on open, and are
// addressable like tables (`SELECT * FROM my_view`, `kalq chart --table my_view`).

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ViewArgs {
    pub name: String,
    pub sql: String,
}

#[derive(Debug, Serialize)]
pub struct ViewOut {
    pub name: String,
    pub sql: String,
    pub columns: Vec<kalq_engine::Column>,
    pub row_count: u64,
}

fn check_view_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(OpError::invalid(
            "view name must start with a letter or '_' and contain only letters, digits and '_'",
        ))
    }
}

/// Create (or replace) a persistent SQL view from a read-only query.
pub fn view_save(ctx: &mut Ctx, a: &ViewArgs) -> Result<ViewOut> {
    ctx.ensure_writable("saving views")?;
    check_view_name(&a.name)?;
    let sql = a.sql.trim().trim_end_matches(';').trim().to_string();
    super::validate_saved_sql(ctx, &sql)?;
    let is_view = ctx
        .project
        .views
        .iter()
        .any(|v| v.name.eq_ignore_ascii_case(&a.name));
    if !is_view && ctx.engine.table_columns(None, &a.name).is_some() {
        return Err(OpError::invalid(format!(
            "'{}' is already a table; choose another view name",
            a.name
        )));
    }
    let q = quote_ident(&a.name);
    ctx.engine
        .exec(&format!("CREATE OR REPLACE VIEW {q} AS {sql}"))?;
    let info = match ctx.engine.describe_in(None, &a.name) {
        Ok(i) => i,
        Err(e) => {
            let _ = ctx.engine.exec(&format!("DROP VIEW IF EXISTS {q}"));
            return Err(e.into());
        }
    };
    match ctx
        .project
        .views
        .iter_mut()
        .find(|v| v.name.eq_ignore_ascii_case(&a.name))
    {
        Some(v) => {
            v.name = a.name.clone();
            v.sql = sql.clone();
        }
        None => ctx.project.views.push(kalq_core::ViewDef {
            name: a.name.clone(),
            sql: sql.clone(),
        }),
    }
    ctx.project.save()?;
    Ok(ViewOut {
        name: a.name.clone(),
        sql,
        columns: info.columns,
        row_count: info.row_count,
    })
}

pub fn view_list(ctx: &Ctx) -> Vec<kalq_core::ViewDef> {
    ctx.project.views.clone()
}

pub fn view_remove(ctx: &mut Ctx, name: &str) -> Result<()> {
    ctx.ensure_writable("removing views")?;
    let before = ctx.project.views.len();
    ctx.project
        .views
        .retain(|v| !v.name.eq_ignore_ascii_case(name));
    if ctx.project.views.len() == before {
        return Err(OpError::new("not_found", format!("view '{name}'")));
    }
    let _ = ctx
        .engine
        .exec(&format!("DROP VIEW IF EXISTS {}", quote_ident(name)));
    ctx.project.save()?;
    Ok(())
}

/// Register every saved view in the engine (called when a project is opened).
pub(super) fn register_views(ctx: &mut Ctx) {
    let views = ctx.project.views.clone();
    for v in views {
        // The project file may come from someone else; `exec` would run every statement in it.
        let r = super::validate_saved_sql(ctx, &v.sql).and_then(|()| {
            ctx.engine.exec(&format!(
                "CREATE OR REPLACE VIEW {} AS {}",
                quote_ident(&v.name),
                v.sql
            ))?;
            Ok(())
        });
        if let Err(e) = r {
            ctx.warnings
                .push(format!("view '{}' failed to register: {e}", v.name));
        }
    }
}

// ---------------------------------------------------------------- field probe

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProbeArgs {
    pub table: Option<String>,
    pub sql: Option<String>,
    pub field: String,
}

#[derive(Debug, Serialize)]
pub struct ProbeOut {
    /// Non-null values.
    pub n: u64,
    /// Every non-null value is a whole number (calculated year/period columns qualify).
    pub whole_number: bool,
    pub distinct: u64,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// Cheap stats on one field, used by the builder's Time shelf to accept whole-number columns.
pub fn probe_field(ctx: &Ctx, a: &ProbeArgs, validate: bool) -> Result<ProbeOut> {
    let inner = ctx.source_sql(a.table.as_deref(), a.sql.as_deref())?;
    let checked = validate || ctx.read_only;
    if checked {
        validate_read_only_sql(&ctx.engine, &inner)?;
    }
    let f = quote_ident(&a.field);
    let sql = format!(
        "SELECT COUNT(v), COALESCE(bool_and(v = floor(v)), false), COUNT(DISTINCT v), MIN(v), MAX(v) \
         FROM (SELECT TRY_CAST({f} AS DOUBLE) AS v FROM ({inner}) AS s) AS t"
    );
    let r = if checked {
        ctx.engine.query_checked(&sql)?
    } else {
        ctx.engine.query(&sql)?
    };
    let row = r.rows.first().cloned().unwrap_or_default();
    let get = |i: usize| row.get(i).cloned().unwrap_or(Value::Null);
    Ok(ProbeOut {
        n: get(0).as_u64().unwrap_or(0),
        whole_number: get(1).as_bool().unwrap_or(false),
        distinct: get(2).as_u64().unwrap_or(0),
        min: get(3).as_f64(),
        max: get(4).as_f64(),
    })
}

#[cfg(test)]
#[path = "chart_order_gallery.rs"]
mod order_gallery;

fn html_with_warnings(html: String, warnings: &[String]) -> String {
    if warnings.is_empty() {
        return html;
    }
    let text = warnings
        .iter()
        .map(|w| {
            format!(
                "<p role=\"status\">{}</p>",
                w.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
            )
        })
        .collect::<String>();
    // The last one closes the page; chart data in a script may hold the same letters.
    match html.rsplit_once("</body>") {
        Some((head, tail)) => format!("{head}{text}</body>{tail}"),
        None => html + &text,
    }
}
