//! Shared table analyses for CLI, MCP and HTTP. All surfaces use this contract.
use super::Ctx;
use crate::error::{OpError, Result};
use kalq_analysis::interactive as pure;
use kalq_engine::{quote_ident as qi, quote_lit as ql};
use kalq_viz::spec::{ChartSpec, Encoding, Mark};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};
fn linear() -> String {
    "linear".into()
}
fn sum() -> String {
    "sum".into()
}
fn robust() -> String {
    "robust_z".into()
}
fn ten() -> f64 {
    10.
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridInput {
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub steps: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum AnalysisRequest {
    Forecast {
        table: String,
        date: String,
        value: String,
        horizon: usize,
        #[serde(default)]
        group: Option<String>,
        #[serde(default)]
        season: Option<usize>,
    },
    Trend {
        table: String,
        x: String,
        y: String,
        #[serde(default = "linear")]
        kind: String,
        #[serde(default)]
        group: Option<String>,
    },
    ColumnProfileDeep {
        table: String,
        column: String,
    },
    Decompose {
        table: String,
        measure: String,
        #[serde(default = "sum")]
        agg: String,
        dims: Vec<String>,
        #[serde(default)]
        filters: BTreeMap<String, Option<String>>,
    },
    Anomalies {
        table: String,
        date: String,
        value: String,
        #[serde(default = "robust")]
        method: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default)]
        season: Option<usize>,
    },
    GoalSeek {
        formula: String,
        variable: String,
        target: f64,
        lower: f64,
        upper: f64,
    },
    #[serde(rename = "data_table_1d")]
    DataTable1d {
        formula: String,
        inputs: Vec<GridInput>,
    },
    #[serde(rename = "data_table_2d")]
    DataTable2d {
        formula: String,
        inputs: Vec<GridInput>,
    },
    Tornado {
        formula: String,
        baseline: BTreeMap<String, f64>,
        #[serde(default = "ten")]
        percent: f64,
    },
    KeyDrivers {
        table: String,
        target: String,
        candidates: Vec<String>,
    },
}
fn num(v: &Value) -> Result<f64> {
    v.as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| OpError::usage("expected finite numeric data"))
}
fn json_list(v: &Value) -> Result<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Array(a)) => Ok(a),
            _ => Err(OpError::usage("expected list")),
        },
        _ => Err(OpError::usage("expected list")),
    }
}
fn array(v: &Value) -> Result<Vec<f64>> {
    json_list(v)?.iter().map(num).collect()
}
fn group_sql(group: &Option<String>) -> String {
    group
        .as_ref()
        .map(|g| format!("CAST({} AS VARCHAR)", qi(g)))
        .unwrap_or("NULL::VARCHAR".into())
}
fn table_sql(ctx: &Ctx, table: &str) -> String {
    ctx.table_ref(&ctx.display_table(table))
}
fn model_lists(relation_sql: &str, x: &str, y: &str, group: &Option<String>) -> String {
    format!("WITH b AS (SELECT {} g,TRY_CAST({} AS DOUBLE) x,TRY_CAST({} AS DOUBLE) y FROM {}) SELECT g,CAST(to_json(list(x)) AS VARCHAR),CAST(to_json(list(y)) AS VARCHAR) FROM b WHERE isfinite(x) AND isfinite(y) GROUP BY g",group_sql(group),qi(x),qi(y),relation_sql)
}
fn sql_value(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Bool(v) => v.to_string(),
        Value::Number(v) => v.to_string(),
        Value::String(v) => ql(v),
        _ => format!("{}::JSON", ql(&v.to_string())),
    }
}
fn values_sql(columns: &[&str], rows: &[Vec<Value>]) -> String {
    format!(
        "SELECT * FROM (VALUES {}) AS result({})",
        rows.iter()
            .map(|r| format!(
                "({})",
                r.iter().map(sql_value).collect::<Vec<_>>().join(",")
            ))
            .collect::<Vec<_>>()
            .join(","),
        columns.iter().map(|c| qi(c)).collect::<Vec<_>>().join(",")
    )
}
/// No files are written. Results are session tables and are chainable from SQL.
pub fn execute(ctx: &Ctx, request: &AnalysisRequest) -> Result<Value> {
    let mut sql = Vec::<String>::new();
    let mut metadata = json!({});
    let (result_sql, mark, xfield, yfield) = match request {
        AnalysisRequest::Forecast {
            table,
            date,
            value,
            horizon,
            group,
            season,
        } => {
            if !(1..=10000).contains(horizon) {
                return Err(OpError::usage("horizon must be 1..10000"));
            }
            // Duplicate time keys are averaged before fitting. Native numeric periods or epoch seconds.
            let t = format!(
                "coalesce(TRY_CAST({0} AS DOUBLE),epoch(TRY_CAST({0} AS TIMESTAMP)))",
                qi(date)
            );
            let q=format!("WITH b AS (SELECT {} g,{} t,TRY_CAST({} AS DOUBLE) y FROM {}), buckets AS (SELECT g,t,avg(y) y FROM b WHERE t IS NOT NULL AND isfinite(y) GROUP BY g,t) SELECT g,CAST(to_json(list(t ORDER BY t)) AS VARCHAR),CAST(to_json(list(y ORDER BY t)) AS VARCHAR) FROM buckets GROUP BY g",group_sql(group),t,qi(value),table_sql(ctx,table));
            let r = ctx.engine.query(&q)?;
            sql.push(q);
            let mut rows = Vec::new();
            for row in r.rows {
                let t = array(&row[1])?;
                let y = array(&row[2])?;
                if t.len() < 8 {
                    return Err(OpError::usage(
                        "forecast needs at least 8 buckets per group",
                    ));
                }
                let step = t[1] - t[0];
                if step <= 0.
                    || t.windows(2)
                        .any(|w| ((w[1] - w[0]) - step).abs() > step.abs() * 1e-8)
                {
                    return Err(OpError::usage("forecast requires equally spaced periods; aggregate or fill missing periods first"));
                }
                let f = pure::forecast(&y, *horizon, *season)?;
                for (&t, &y) in t.iter().zip(&y) {
                    rows.push(vec![
                        row[0].clone(),
                        json!(t),
                        json!(y),
                        Value::Null,
                        Value::Null,
                        Value::Null,
                        Value::Null,
                        json!(false),
                    ]);
                }
                for (i, p) in f.iter().enumerate() {
                    rows.push(vec![
                        row[0].clone(),
                        json!(t[t.len() - 1] + step * (i + 1) as f64),
                        json!(p.yhat),
                        json!(p.lo80),
                        json!(p.hi80),
                        json!(p.lo95),
                        json!(p.hi95),
                        json!(true),
                    ]);
                }
            }
            if rows.is_empty() {
                return Err(OpError::usage("no usable series"));
            }
            metadata = json!({"time_axis":"numeric periods, or epoch seconds for timestamps","bucket_aggregation":"mean","intervals":[0.8,0.95],"method":if season.is_some(){"MSTL + AutoETS"}else{"AutoETS"}});
            (
                values_sql(
                    &[
                        "group",
                        "t",
                        "yhat",
                        "lo80",
                        "hi80",
                        "lo95",
                        "hi95",
                        "is_forecast",
                    ],
                    &rows,
                ),
                Mark::Line,
                "t",
                "yhat",
            )
        }
        AnalysisRequest::Trend {
            table,
            x,
            y,
            kind,
            group,
        } => {
            let q = model_lists(&table_sql(ctx, table), x, y, group);
            let r = ctx.engine.query(&q)?;
            sql.push(q);
            let mut rows = Vec::new();
            let mut fits = Vec::new();
            for row in r.rows {
                let t = pure::trend(&array(&row[1])?, &array(&row[2])?, kind)?;
                for p in &t.points {
                    rows.push(vec![
                        row[0].clone(),
                        json!(p[0]),
                        json!(p[1]),
                        json!(t.equation),
                        json!(t.coefficients),
                        json!(t.r2),
                        json!(t.p_values),
                        json!(t.residual_se),
                    ]);
                }
                fits.push(json!({"group":row[0],"fit":t}));
            }
            if rows.is_empty() {
                return Err(OpError::usage("no complete numeric pairs"));
            }
            metadata = json!({"fits":fits});
            (
                values_sql(
                    &[
                        "group",
                        "x",
                        "yhat",
                        "equation",
                        "coefficients",
                        "r2",
                        "p_values",
                        "residual_se",
                    ],
                    &rows,
                ),
                Mark::Line,
                "x",
                "yhat",
            )
        }
        AnalysisRequest::ColumnProfileDeep { table, column } => {
            let q = format!(
                "SELECT CAST(to_json(list(v)) AS VARCHAR) FROM (SELECT TRY_CAST({} AS DOUBLE) v FROM {}) WHERE isfinite(v)",
                qi(column),
                table_sql(ctx, table)
            );
            let r = ctx.engine.query(&q)?;
            sql.push(q);
            let p = pure::profile(&array(&r.rows[0][0])?)?;
            metadata = serde_json::to_value(&p)?;
            let hist = serde_json::to_value(&p.histogram)?;
            let rows = vec![vec![
                json!(column),
                json!(p.description.count),
                json!(p.description.mean),
                hist,
                json!(p.description),
                json!(p.normality_statistic),
                json!(p.normality_p),
                json!(p.iqr_outliers),
                json!(p.robust_z_outliers),
                json!(p.outlier_sample),
                json!(p.fits),
            ]];
            (
                values_sql(
                    &[
                        "column",
                        "count",
                        "mean",
                        "histogram",
                        "quantiles_and_moments",
                        "jb",
                        "normality_p",
                        "iqr_outliers",
                        "robust_z_outliers",
                        "outlier_sample",
                        "distribution_fits",
                    ],
                    &rows,
                ),
                Mark::Bar,
                "column",
                "mean",
            )
        }
        AnalysisRequest::Decompose {
            table,
            measure,
            agg,
            dims,
            filters,
        } => (
            pure::decomposition_sql_from(&table_sql(ctx, table), measure, agg, dims, filters)?,
            Mark::Bar,
            "member",
            "contribution",
        ),
        AnalysisRequest::Anomalies {
            table,
            date,
            value,
            method,
            group,
            season,
        } => {
            let rel = table_sql(ctx, table);
            if method == "stl_resid" {
                let q=format!("WITH b AS (SELECT {} g,{} t,TRY_CAST({} AS DOUBLE) v FROM {}) SELECT g,CAST(to_json(list(t ORDER BY t)) AS VARCHAR),CAST(to_json(list(v ORDER BY t)) AS VARCHAR) FROM b WHERE isfinite(v) AND t IS NOT NULL GROUP BY g",group_sql(group),qi(date),qi(value),rel);
                let r = ctx.engine.query(&q)?;
                sql.push(q);
                let mut rows = Vec::new();
                for row in r.rows {
                    let vals = array(&row[2])?;
                    let scores = pure::anomaly_scores(&vals, method, *season)?;
                    let times = json_list(&row[1])?;
                    for (i, a) in scores.iter().enumerate().filter(|(_, a)| a.flagged) {
                        rows.push(vec![
                            row[0].clone(),
                            times[i].clone(),
                            json!(vals[i]),
                            json!(a.score),
                        ]);
                    }
                }
                let q = if rows.is_empty() {
                    "SELECT NULL::VARCHAR AS \"group\",NULL::VARCHAR t,NULL::DOUBLE value,NULL::DOUBLE score WHERE FALSE".into()
                } else {
                    values_sql(&["group", "t", "value", "score"], &rows)
                };
                (q, Mark::Scatter, "t", "value")
            } else {
                if !matches!(method.as_str(), "robust_z" | "iqr") {
                    return Err(OpError::usage("unknown anomaly method"));
                }
                let center = if method == "iqr" { "(q1+q3)/2" } else { "med" };
                let scale = if method == "iqr" {
                    "q3-q1"
                } else {
                    "mad/0.6744897501960817"
                };
                let threshold = if method == "iqr" { 2. } else { 3.5 };
                let q=format!("WITH b AS MATERIALIZED (SELECT {} g,{} t,TRY_CAST({} AS DOUBLE) v FROM {}), clean AS (SELECT * FROM b WHERE isfinite(v)), centers AS (SELECT g,median(v) med,quantile_cont(v,0.25) q1,quantile_cont(v,0.75) q3 FROM clean GROUP BY g), dispersions AS (SELECT g,any_value(med) med,any_value(q1) q1,any_value(q3) q3,median(abs(v-med)) mad FROM clean JOIN centers USING(g) GROUP BY g), scores AS (SELECT c.g AS \"group\",t,v AS value,CASE WHEN ({scale})>0 THEN abs(v-({center}))/({scale}) WHEN abs(v-({center}))=0 THEN 0 ELSE 1.7976931348623157e308 END score FROM clean c JOIN dispersions d ON c.g IS NOT DISTINCT FROM d.g) SELECT * FROM scores WHERE score>{threshold} ORDER BY \"group\",t",group_sql(group),qi(date),qi(value),rel);
                // Null group keys must participate in median/MAD joins.
                let q = q
                    .replace(
                        "FROM clean JOIN centers USING(g)",
                        "FROM clean c JOIN centers s ON c.g IS NOT DISTINCT FROM s.g",
                    )
                    .replace("SELECT g,any_value(med)", "SELECT c.g g,any_value(med)")
                    .replace("GROUP BY g), scores", "GROUP BY c.g), scores");
                (q, Mark::Scatter, "t", "value")
            }
        }
        AnalysisRequest::GoalSeek {
            formula,
            variable,
            target,
            lower,
            upper,
        } => {
            let r = pure::goal_seek(formula, variable, *target, *lower, *upper)?;
            (
                values_sql(
                    &["variable", "root", "residual", "iterations"],
                    &[vec![
                        json!(variable),
                        json!(r.root),
                        json!(r.residual),
                        json!(r.iterations),
                    ]],
                ),
                Mark::Bar,
                "variable",
                "root",
            )
        }
        AnalysisRequest::DataTable1d { formula, inputs }
        | AnalysisRequest::DataTable2d { formula, inputs } => {
            let dim = if matches!(request, AnalysisRequest::DataTable1d { .. }) {
                1
            } else {
                2
            };
            if inputs.len() != dim {
                return Err(OpError::usage("wrong number of grid inputs"));
            }
            let mut size = 1usize;
            for g in inputs {
                if g.steps < 2 || !g.start.is_finite() || !g.end.is_finite() {
                    return Err(OpError::usage(
                        "each grid requires finite bounds and >=2 steps",
                    ));
                }
                size = size.saturating_mul(g.steps);
            }
            if size > 1000000 {
                return Err(OpError::usage("grid exceeds 1M cells"));
            }
            let names: Vec<_> = inputs.iter().map(|g| g.name.clone()).collect();
            if names.len() == 2 && names[0] == names[1] {
                return Err(OpError::usage("duplicate grid variable"));
            }
            let expr = pure::formula_sql(formula, &names)?;
            let grids:Vec<_>=inputs.iter().enumerate().map(|(i,g)|format!("(SELECT ({:e}+i*{:e})::DOUBLE AS {} FROM generate_series(0,{}) s(i)) grid{}",g.start,(g.end-g.start)/(g.steps-1) as f64,qi(&g.name),g.steps-1,i)).collect();
            (
                format!(
                    "SELECT *,({expr})::DOUBLE AS result FROM {}",
                    grids.join(" CROSS JOIN ")
                ),
                Mark::Line,
                "input",
                "result",
            )
        }
        AnalysisRequest::Tornado {
            formula,
            baseline,
            percent,
        } => {
            if baseline.is_empty() || !percent.is_finite() || *percent <= 0. || *percent > 100. {
                return Err(OpError::usage("baseline and percent in (0,100] required"));
            }
            let names: Vec<_> = baseline.keys().cloned().collect();
            let values: Vec<_> = baseline.values().copied().collect();
            if values.iter().any(|v| !v.is_finite()) {
                return Err(OpError::usage("finite baseline required"));
            }
            let ast = kalq_analysis::expression::parse_model(formula, &names)?;
            let base = ast.eval(&values);
            let mut rows = Vec::new();
            for (i, name) in names.iter().enumerate() {
                let mut v = values.clone();
                v[i] *= 1. - percent / 100.;
                let low = ast.eval(&v);
                v[i] = values[i] * (1. + percent / 100.);
                let high = ast.eval(&v);
                if !base.is_finite() || !low.is_finite() || !high.is_finite() {
                    return Err(OpError::usage("nonfinite sensitivity result"));
                }
                rows.push(vec![
                    json!(name),
                    json!(low),
                    json!(base),
                    json!(high),
                    json!((high - low).abs()),
                ]);
            }
            rows.sort_by(|a, b| {
                b[4].as_f64()
                    .unwrap_or_default()
                    .total_cmp(&a[4].as_f64().unwrap_or_default())
            });
            (
                values_sql(&["driver", "low", "baseline", "high", "swing"], &rows),
                Mark::Bar,
                "driver",
                "swing",
            )
        }
        AnalysisRequest::KeyDrivers {
            table,
            target,
            candidates,
        } => {
            if candidates.is_empty() || candidates.len() > 64 {
                return Err(OpError::usage("need 1..64 candidates"));
            }
            let rel = table_sql(ctx, table);
            let mut drivers = Vec::new();
            for candidate in candidates {
                if candidate == target {
                    continue;
                }
                let desc =
                    ctx.engine
                        .query(&format!("DESCRIBE SELECT {} FROM {}", qi(candidate), rel))?;
                let ty = desc.rows[0][1].as_str().unwrap_or("");
                let numeric = [
                    "INT", "DOUBLE", "FLOAT", "DECIMAL", "REAL", "HUGEINT", "UBIGINT",
                ]
                .iter()
                .any(|t| ty.contains(t));
                if numeric {
                    let q=format!("WITH b AS (SELECT TRY_CAST({} AS DOUBLE) x,TRY_CAST({} AS DOUBLE) y FROM {}), c AS (SELECT * FROM b WHERE isfinite(x) AND isfinite(y)), ranked AS (SELECT *,rank() OVER(ORDER BY x)+(count(*) OVER(PARTITION BY x)-1)/2.0 rx,rank() OVER(ORDER BY y)+(count(*) OVER(PARTITION BY y)-1)/2.0 ry FROM c) SELECT corr(x,y),corr(rx,ry),count(*) FROM ranked",qi(candidate),qi(target),rel);
                    let r = ctx.engine.query(&q)?;
                    sql.push(q);
                    if let (Some(effect), Some(spearman)) =
                        (r.rows[0][0].as_f64(), r.rows[0][1].as_f64())
                    {
                        drivers.push(vec![json!(candidate),json!("numeric"),json!(effect.abs()),json!(effect),json!(spearman),json!(format!("A one standard deviation increase in {candidate} is associated with {effect:.3} standard deviations in {target}; Spearman correlation {spearman:.3}."))]);
                    }
                } else {
                    let q=format!("WITH b AS MATERIALIZED (SELECT CAST({} AS VARCHAR) g,TRY_CAST({} AS DOUBLE) y FROM {}), c AS (SELECT * FROM b WHERE isfinite(y) AND g IS NOT NULL), totals AS (SELECT avg(y) mean,var_pop(y)*count(*) ss FROM c), groups AS (SELECT g,count(*) n,avg(y) mean FROM c GROUP BY g) SELECT sum(n*pow(groups.mean-totals.mean,2))/nullif(any_value(ss),0),max(groups.mean)-min(groups.mean),count(*) FROM groups CROSS JOIN totals",qi(candidate),qi(target),rel);
                    let r = ctx.engine.query(&q)?;
                    sql.push(q);
                    if let Some(eta) = r.rows[0][0].as_f64() {
                        drivers.push(vec![json!(candidate),json!("categorical"),json!(eta.sqrt()),json!(eta),r.rows[0][1].clone(),json!(format!("{candidate} explains {:.1}% of variation in {target}; group means span {:.3}. Association does not establish causation.",eta*100.,r.rows[0][1].as_f64().unwrap_or_default()))]);
                    }
                }
            }
            if drivers.is_empty() {
                return Err(OpError::usage("no nonconstant usable drivers"));
            }
            drivers.sort_by(|a, b| {
                b[2].as_f64()
                    .unwrap_or_default()
                    .total_cmp(&a[2].as_f64().unwrap_or_default())
            });
            metadata = json!({"ranking":"abs standardized slope for numeric; sqrt(eta²) for categorical","numeric_detail":"Spearman","categorical_detail":"range of group means","causal":false});
            (
                values_sql(
                    &[
                        "driver",
                        "type",
                        "effect_size",
                        "signed_slope_or_eta2",
                        "spearman_or_mean_range",
                        "sentence",
                    ],
                    &drivers,
                ),
                Mark::Bar,
                "driver",
                "effect_size",
            )
        }
    };
    const MAX_SESSION_TABLES: u64 = 32;
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    if id > MAX_SESSION_TABLES {
        let old = format!("analysis_{}", id - MAX_SESSION_TABLES);
        let _ = ctx
            .engine
            .exec(&format!("DROP TABLE IF EXISTS {}", qi(&old)));
    }
    let name = format!("analysis_{id}");
    sql.push(result_sql.clone());
    ctx.engine.exec(&format!(
        "CREATE TEMP TABLE {} AS {}",
        qi(&name),
        result_sql
    ))?;
    let result = ctx.engine.query(&format!("SELECT * FROM {}", qi(&name)))?;
    let mut viz = ChartSpec::new(mark);
    viz.encodings.x = Some(Encoding::new(xfield));
    viz.encodings.y = Some(Encoding::new(yfield));
    if matches!(
        request,
        AnalysisRequest::DataTable1d { .. } | AnalysisRequest::DataTable2d { .. }
    ) {
        if let AnalysisRequest::DataTable1d { inputs, .. }
        | AnalysisRequest::DataTable2d { inputs, .. } = request
        {
            viz.encodings.x = Some(Encoding::new(&inputs[0].name));
            if inputs.len() == 2 {
                viz.mark = Mark::Heatmap;
                viz.encodings.y = Some(Encoding::new(&inputs[1].name));
                viz.encodings.color = Some(Encoding::new("result"));
            }
        }
    }
    if matches!(
        request,
        AnalysisRequest::Forecast { .. }
            | AnalysisRequest::Trend { .. }
            | AnalysisRequest::Anomalies { .. }
    ) {
        viz.encodings.color = Some(Encoding::new("group"));
    }
    Ok(
        json!({"result_table":{"name":name,"columns":result.columns,"rows":result.rows,"scope":"session"},"viz_spec":viz,"metadata":metadata,"provenance":{"inputs":request,"method":serde_json::to_value(request)?["op"],"params":request,"sql":sql,"seed":null,"crate_version":env!("CARGO_PKG_VERSION"),"sample_fraction":1.0}}),
    )
}
