//! kalq-mcp: Model Context Protocol server over stdio (newline-delimited JSON-RPC 2.0).
//!
//! Hand-rolled (initialize, ping, tools/list, tools/call) so the dependency tree stays small.
//! Every tool is a thin wrapper over `kalq_cli::ops`.
#![forbid(unsafe_code)]

use kalq_cli::ops::{self, AnalyzeSpec, ChartArgs, Ctx, EvalArgs, ExportArgs, ImportArgs};
use kalq_cli::OpError;
use kalq_engine::EngineConfig;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub const PROTOCOL_VERSION: &str = "2025-06-18";
pub const SUPPORTED_VERSIONS: [&str; 2] = ["2025-06-18", "2025-03-26"];

pub struct Server {
    project: PathBuf,
    cfg: EngineConfig,
    read_only: bool,
    ctx: Option<Ctx>,
}

fn schema(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

/// Tool definitions (name, description, JSON schema). Mutating tools are marked.
pub fn tool_defs(read_only: bool) -> Vec<Value> {
    let s = json!({"type": "string"});
    let model_schema = if read_only {
        schema(
            json!({"action":{"type":"string","enum":["show","suggest","explain","health"]},"from":s,"to":s}),
            &[],
        )
    } else {
        schema(
            json!({"action":{"type":"string","enum":["show","suggest","explain","health","relationship_add","relationship_update","relationship_delete","layout_save"]},"id":s,"from":s,"to":s,"relationship":{"type":"object"},"patch":{"type":"object"},"positions":{"type":"object"}}),
            &[],
        )
    };
    let measure_schema = if read_only {
        schema(
            json!({"action":{"type":"string","enum":["list","eval"]},"name":s,"where":s}),
            &["action"],
        )
    } else {
        schema(
            json!({"action":{"type":"string","enum":["list","eval","upsert","delete"]},"name":s,"table":s,"formula":s,"description":s,"folder":s,"where":s}),
            &["action"],
        )
    };
    let mut analyze_props = json!({
        "spec": {"type": "object",
            "properties": {"kind": {"type": "string", "enum": ["describe","corr","regress","ttest","anova","montecarlo","lifetable","chainladder","mack","bf","capecod","fit","pca","svd","leecarter","fit_dist","omori","bvalue","bootstrap","permutation","integrate","empirical_product"]}},
            "required": ["kind"]}
    });
    if !read_only {
        analyze_props["scores_table"] = json!({"type":"string", "description":"Optional output table for PCA scores (requires write access)"});
    }
    let clean_schema = if read_only {
        schema(
            json!({"action":{"type":"string","enum":["profile","suggest","preview","list","get"]},"table":s,"name":s,"sample":{"type":"integer"},"query":{"type":"object"},"upto":{"type":"integer"},"limit":{"type":"integer"}}),
            &["action"],
        )
    } else {
        schema(
            json!({"action":{"type":"string","enum":["profile","suggest","preview","list","get","save","delete"]},"table":s,"name":s,"sample":{"type":"integer"},"query":{"type":"object"},"upto":{"type":"integer"},"limit":{"type":"integer"}}),
            &["action"],
        )
    };
    let grid_input = json!({"type":"object","properties":{"name":s,"start":{"type":"number"},"end":{"type":"number"},"steps":{"type":"integer","minimum":2}},"required":["name","start","end","steps"]});
    let mut tools = vec![
        json!({"name":"kalq_model","description":"Inspect and edit relationships, join paths, health, and diagram layout.","inputSchema":model_schema}),
        json!({"name":"kalq_measure","description":"List, evaluate, and manage first-class semantic measures.","inputSchema":measure_schema}),
        json!({"name":"kalq_formula_explain","description":"Explain a formula in plain English with IR spans, SQL, and sample evaluation.","inputSchema":schema(json!({"table":s,"formula":s,"limit":{"type":"integer","default":5}}), &["formula"])}),
        json!({"name":"kalq_clean","description":"Profile tables, suggest cleansing steps, preview, and manage saved Power Query-style queries.","inputSchema":clean_schema}),
        json!({"name":"kalq_forecast","description":"Forecast a time series (AutoETS or MSTL+AutoETS) with 80%/95% intervals; returns session table, viz spec, and provenance.","inputSchema":schema(json!({"table":s,"date":s,"value":s,"horizon":{"type":"integer","minimum":1},"group":s,"season":{"type":"integer","minimum":2}}), &["table","date","value","horizon"])}),
        json!({"name":"kalq_trend","description":"Fit a trend curve (linear, log, exp, poly2, power) with R² and p-values.","inputSchema":schema(json!({"table":s,"x":s,"y":s,"kind":{"type":"string","enum":["linear","log","exp","poly2","power"]},"group":s}), &["table","x","y"])}),
        json!({"name":"kalq_column_profile_deep","description":"Deep numeric column profile: histogram, quantiles, normality, outliers, and AIC distribution fits.","inputSchema":schema(json!({"table":s,"column":s}), &["table","column"])}),
        json!({"name":"kalq_decompose","description":"SQL decomposition tree ranking dimension splits by variance explained.","inputSchema":schema(json!({"table":s,"measure":s,"agg":{"type":"string","enum":["sum","avg","count","min","max"]},"dims":{"type":"array","items":s},"filters":{"type":"object"}}), &["table","measure","dims"])}),
        json!({"name":"kalq_anomalies","description":"Detect time-series anomalies (robust_z, iqr, stl_resid).","inputSchema":schema(json!({"table":s,"date":s,"value":s,"method":{"type":"string","enum":["robust_z","iqr","stl_resid"]},"group":s,"season":{"type":"integer","minimum":2}}), &["table","date","value"])}),
        json!({"name":"kalq_goal_seek","description":"Solve a formula for a target output using Brent's method.","inputSchema":schema(json!({"formula":s,"variable":s,"target":{"type":"number"},"lower":{"type":"number"},"upper":{"type":"number"}}), &["formula","variable","target","lower","upper"])}),
        json!({"name":"kalq_data_table_1d","description":"1-D what-if sensitivity table over a formula.","inputSchema":schema(json!({"formula":s,"inputs":{"type":"array","items":grid_input,"minItems":1,"maxItems":1}}), &["formula","inputs"])}),
        json!({"name":"kalq_data_table_2d","description":"2-D what-if sensitivity grid over a formula.","inputSchema":schema(json!({"formula":s,"inputs":{"type":"array","items":grid_input,"minItems":2,"maxItems":2}}), &["formula","inputs"])}),
        json!({"name":"kalq_tornado","description":"Tornado sensitivity analysis (±percent around a baseline).","inputSchema":schema(json!({"formula":s,"baseline":{"type":"object"},"percent":{"type":"number"}}), &["formula","baseline"])}),
        json!({"name":"kalq_key_drivers","description":"Rank numeric and categorical drivers of a target column.","inputSchema":schema(json!({"table":s,"target":s,"candidates":{"type":"array","items":s}}), &["table","target","candidates"])}),
        json!({"name":"kalq_formula_catalog","description":"Registry-generated formula signatures, arguments and examples.","inputSchema":schema(json!({}), &[])}),
        json!({"name":"kalq_formula_validate","description":"Validate a formula without executing it.","inputSchema":schema(json!({"table":s,"formula":s}), &["table","formula"])}),
        json!({"name":"kalq_formula_complete","description":"Context-aware columns, criteria, functions and signature help.","inputSchema":schema(json!({"table":s,"text":s,"cursor":{"type":"integer","minimum":0}}), &["table","text","cursor"])}),
        json!({"name":"kalq_formula_from_intent","description":"Suggest formulas from deterministic natural-language patterns.","inputSchema":schema(json!({"table":s,"text":s}), &["table","text"])}),
        json!({"name":"kalq_create_table","description":"Create a live view or materialized Parquet table, with calculated columns and a filter.","inputSchema":schema(json!({"name":s,"from":{"oneOf":[{"type":"object","properties":{"Table":s},"required":["Table"]},{"type":"object","properties":{"Sql":s},"required":["Sql"]},{"type":"object","properties":{"Empty":{"type":"object","properties":{"columns":{"type":"array","items":{"type":"array","items":s,"minItems":2,"maxItems":2}}},"required":["columns"]}},"required":["Empty"]},{"type":"object","properties":{"Paste":{"type":"object","properties":{"csv_text":s},"required":["csv_text"]}},"required":["Paste"]}]},"calc":{"type":"array","items":{"type":"object","properties":{"name":s,"formula":s},"required":["name","formula"]}},"filter":s,"materialize":{"type":"boolean"}}), &["name","from"])}),
        json!({"name":"kalq_dashboard","description":"List or render saved dashboards with slicers and cross filters.","inputSchema":schema(json!({"action":{"type":"string","enum":["list","render"]},"name":s,"page":s,"filters":{"type":"object"},"cross":{"type":"array"},"theme":s}), &["action"])}),
        json!({"name": "kalq_tables", "description": "List the tables in the project.",
               "inputSchema": schema(json!({}), &[])}),
        json!({"name": "kalq_describe", "description": "Schema (column names and types) and row count of a table.",
               "inputSchema": schema(json!({"table": s}), &["table"])}),
        json!({"name": "kalq_head", "description": "First rows of a table.",
               "inputSchema": schema(json!({"table": s, "n": {"type": "integer", "default": 20}}), &["table"])}),
        json!({"name": "kalq_query", "description": "Run one read-only SQL statement (DuckDB dialect) over the project tables.",
               "inputSchema": schema(json!({"sql": s, "limit": {"type": "integer", "default": 1000}}), &["sql"])}),
        json!({"name": "kalq_eval",
               "description": "Evaluate a formula (Excel syntax like =SUMIFS(Sales[Amount], Sales[Cat], \"YES\") or SQL). Scalar formulas return a value; row formulas need `table` and return the first `limit` rows. `save` persists it (disabled in read-only mode).",
               "inputSchema": schema(json!({"formula": s, "table": s,
                   "syntax": {"type": "string", "enum": ["excel", "sql"], "default": "excel"},
                   "show_sql": {"type": "boolean"}, "save": s, "limit": {"type": "integer", "default": 20}}), &["formula"])}),
        json!({"name": "kalq_import", "description": "Register a file or URL as a table (copies into data/ unless link=true).",
               "inputSchema": schema(json!({"path": s, "name": s, "format": s, "namespace": s, "link": {"type": "boolean"},
                   "date_order": {"type": "string", "enum": ["auto", "dmy", "mdy", "ymd"], "description": "Order of text dates like 03/04/2026 (default auto: day-first unless a column is clearly month-first)"}}), &["path"])}),
        json!({"name": "kalq_chart",
               "description": if read_only {
                   "Build a chart and return standalone HTML inline. Give table or sql and chart fields, or a full spec object."
               } else {
                   "Build a chart and return the path to its standalone HTML inside the project. Give table or sql and chart fields, or a full spec object."
               },
               "inputSchema": schema(json!({"table": s, "sql": s,
                   "mark": {"type": "string", "enum": ["bar","line","area","scatter","bubble","pie","donut","heatmap","histogram","boxplot","treemap","sankey","radar","funnel","gauge","candlestick","scatter3d","bar_race"]},
                   "x": s, "y": s,
                   "agg": {"type": "string", "enum": ["sum","mean","count","min","max","median"]},
                   "color": s, "size": s, "time": s, "title": s,
                   "out": {"type": "string", "description": "Output path (default <project>/output/<name>.html)"},
                   "save": {"type": "string", "description": "Store the spec as a named chart"},
                   "spec": {"type": "object"}}), &[])}),
        json!({"name": "kalq_export", "description": "Export a table or SQL result to csv/tsv/parquet/json/ndjson/xlsx/arrow (inferred from the extension).",
               "inputSchema": schema(json!({"table": s, "sql": s, "out": s}), &["out"])}),
        json!({"name": "kalq_analyze",
               "description": "Run an analysis. `spec.kind` is one of describe, corr, regress, ttest, anova, montecarlo, lifetable, chainladder, mack, bf, capecod, fit, pca, svd, leecarter, fit_dist, omori, bvalue, bootstrap, permutation, integrate, empirical_product; remaining fields depend on the kind (e.g. {kind:'describe',table,column}; {kind:'montecarlo',distributions:[{name,dist:'normal',mean,std}],model:'a+b',n,seed,levels}).",
               "inputSchema": schema(analyze_props, &["spec"])}),
        json!({"name": "kalq_run",
               "description": "Run code in a warm language kernel (python, js, r, julia). Project tables listed in `inputs` are available as kalq.tables[\"Name\"] (pandas DataFrames in Python); return a value with kalq.result(x) and tables with kalq.output(\"name\", df). Returns stdout, the value and output tables. `save_output` persists output tables as Parquet and registers them. Executes arbitrary code: unavailable in read-only mode.",
               "inputSchema": schema(json!({
                   "lang": {"type": "string", "enum": ["python", "js", "r", "julia"]},
                   "code": s,
                   "inputs": {"type": "array", "items": s, "description": "Table names, or file!table"},
                   "save_output": s,
                   "timeout_secs": {"type": "integer", "default": 120}}), &["lang", "code"])}),
        json!({"name": "kalq_bundle", "description": "Write a reproducible project bundle (zip) with saved charts rendered. The path must be inside the project; existing files are only replaced with overwrite=true.",
               "inputSchema": schema(json!({"out": s, "overwrite": {"type": "boolean", "default": false}}), &["out"])}),
    ];
    if read_only {
        tools.retain(|t| {
            !matches!(
                t["name"].as_str(),
                Some(
                    "kalq_create_table"
                        | "kalq_import"
                        | "kalq_export"
                        | "kalq_bundle"
                        | "kalq_run"
                )
            )
        });
    }
    tools
}

fn invalid_params(msg: impl Into<String>) -> OpError {
    OpError::new("invalid_params", msg)
}

fn arg<T: serde::de::DeserializeOwned>(a: &Value) -> Result<T, OpError> {
    serde_json::from_value(a.clone()).map_err(|e| invalid_params(format!("invalid arguments: {e}")))
}

fn req_str(a: &Value, k: &str) -> Result<String, OpError> {
    field(a, k)
}

fn field<T: serde::de::DeserializeOwned>(a: &Value, key: &str) -> Result<T, OpError> {
    serde_json::from_value(a[key].clone())
        .map_err(|e| invalid_params(format!("invalid argument '{key}': {e}")))
}

/// `a[key]`, which must be a JSON object.
fn object<'a>(a: &'a Value, key: &str) -> Result<&'a Value, OpError> {
    let v = &a[key];
    if v.is_object() {
        Ok(v)
    } else {
        Err(invalid_params(format!(
            "argument '{key}' must be an object"
        )))
    }
}

/// The `query` object, or the arguments themselves when `query` is absent.
fn query_arg(a: &Value) -> Result<&Value, OpError> {
    match a.get("query") {
        None => Ok(a),
        Some(_) => object(a, "query"),
    }
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

impl Server {
    pub fn new(project: PathBuf, cfg: EngineConfig, read_only: bool) -> Server {
        Server {
            project,
            cfg,
            read_only,
            ctx: None,
        }
    }

    fn ctx(&mut self) -> Result<&mut Ctx, OpError> {
        if self.ctx.is_none() {
            self.ctx = Some(Ctx::open(&self.project, &self.cfg, self.read_only)?);
        }
        Ok(self.ctx.as_mut().unwrap())
    }

    /// Execute one tool; returns the data payload.
    pub fn call_tool(&mut self, name: &str, a: &Value) -> Result<Value, OpError> {
        let read_only = self.read_only;
        let ser = |v: Result<Value, serde_json::Error>| v.map_err(OpError::from);
        match name {
            "kalq_dashboard" => match req_str(a, "action")?.as_str() {
                "list" => ser(serde_json::to_value(ops::dashboards::list(self.ctx()?)?)),
                "render" => {
                    let name = req_str(a, "name")?;
                    let request = arg::<ops::dashboards::RenderRequest>(a)?;
                    ops::dashboards::render(self.ctx()?, &name, &request)
                }
                _ => Err(invalid_params("dashboard action must be list or render")),
            },
            "kalq_model" => match field::<Option<String>>(a, "action")?
                .as_deref()
                .unwrap_or("show")
            {
                "show" => ops::model::model(self.ctx()?),
                "suggest" => ops::model::relationships_suggest(self.ctx()?),
                "explain" => {
                    let from = req_str(a, "from")?;
                    let to = req_str(a, "to")?;
                    ops::model::explain_path(self.ctx()?, &from, &to)
                }
                "health" => ops::model::health(self.ctx()?),
                "relationship_add" => {
                    if read_only {
                        return Err(OpError::read_only("relationship_add"));
                    }
                    let relationship = object(a, "relationship")?;
                    ops::model::relationship_add(self.ctx()?, relationship)
                }
                "relationship_update" => {
                    if read_only {
                        return Err(OpError::read_only("relationship_update"));
                    }
                    let id = req_str(a, "id")?;
                    let patch = object(a, "patch")?;
                    ops::model::relationship_update(self.ctx()?, &id, patch)
                }
                "relationship_delete" => {
                    if read_only {
                        return Err(OpError::read_only("relationship_delete"));
                    }
                    let id = req_str(a, "id")?;
                    ops::model::relationship_delete(self.ctx()?, &id)
                }
                "layout_save" => {
                    if read_only {
                        return Err(OpError::read_only("layout_save"));
                    }
                    let positions = object(a, "positions")?;
                    ops::model::layout_save(self.ctx()?, positions)
                }
                _ => Err(invalid_params("unknown model action")),
            },
            "kalq_measure" => match req_str(a, "action")?.as_str() {
                "list" => ser(serde_json::to_value(ops::measures::measure_list(
                    self.ctx()?,
                ))),
                "eval" => {
                    let name = req_str(a, "name")?;
                    let filter: Option<String> = field(a, "where")?;
                    ops::measures::measure_eval(self.ctx()?, &name, filter.as_deref())
                }
                "upsert" => {
                    if read_only {
                        return Err(OpError::read_only("measure upsert"));
                    }
                    let def = kalq_core::MeasureDef {
                        name: req_str(a, "name")?,
                        table: req_str(a, "table")?,
                        formula: req_str(a, "formula")?,
                        description: field(a, "description")?,
                        folder: field(a, "folder")?,
                        format: None,
                    };
                    ops::measures::measure_upsert(self.ctx()?, def)
                }
                "delete" => {
                    if read_only {
                        return Err(OpError::read_only("measure delete"));
                    }
                    let name = req_str(a, "name")?;
                    ops::measures::measure_delete(self.ctx()?, &name)
                }
                _ => Err(invalid_params("unknown measure action")),
            },
            "kalq_formula_explain" => {
                let table = field::<Option<String>>(a, "table")?.unwrap_or_default();
                let formula = req_str(a, "formula")?;
                let limit = field::<Option<usize>>(a, "limit")?.unwrap_or(5);
                ops::formula_explain(self.ctx()?, &table, &formula, limit)
            }
            "kalq_clean" => match req_str(a, "action")?.as_str() {
                "profile" => {
                    let t = req_str(a, "table")?;
                    let sample = field(a, "sample")?;
                    ops::cleanse::profile(self.ctx()?, &t, sample)
                }
                "suggest" => {
                    let t = req_str(a, "table")?;
                    ops::cleanse::suggest_steps(self.ctx()?, &t)
                }
                "preview" => {
                    let q = query_arg(a)?;
                    let upto = field(a, "upto")?;
                    let limit = field::<Option<usize>>(a, "limit")?.unwrap_or(200);
                    ops::cleanse::query_preview(self.ctx()?, q, upto, limit, false)
                }
                "list" => Ok(Value::Array(ops::cleanse::query_list(self.ctx()?)?)),
                "get" => {
                    let n = req_str(a, "name")?;
                    ops::cleanse::query_get(self.ctx()?, &n)
                }
                "save" => {
                    if read_only {
                        return Err(OpError::read_only("clean save"));
                    }
                    let n = req_str(a, "name")?;
                    let q = query_arg(a)?;
                    ops::cleanse::query_save(self.ctx()?, &n, q)
                }
                "delete" => {
                    if read_only {
                        return Err(OpError::read_only("clean delete"));
                    }
                    let n = req_str(a, "name")?;
                    ops::cleanse::query_delete(self.ctx()?, &n)
                }
                _ => Err(invalid_params("unknown clean action")),
            },
            "kalq_forecast"
            | "kalq_trend"
            | "kalq_column_profile_deep"
            | "kalq_decompose"
            | "kalq_anomalies"
            | "kalq_goal_seek"
            | "kalq_data_table_1d"
            | "kalq_data_table_2d"
            | "kalq_tornado"
            | "kalq_key_drivers" => {
                let op = name.strip_prefix("kalq_").unwrap();
                let mut body = a.clone();
                if let Some(m) = body.as_object_mut() {
                    m.insert("op".into(), Value::String(op.into()));
                }
                let req: ops::analysis::AnalysisRequest = arg(&body)?;
                ops::analysis::execute(self.ctx()?, &req)
            }
            "kalq_tables" => ser(serde_json::to_value(ops::tables(self.ctx()?)?)),
            "kalq_describe" => {
                let t = req_str(a, "table")?;
                ser(serde_json::to_value(ops::describe(self.ctx()?, &t)?))
            }
            "kalq_head" => {
                let t = req_str(a, "table")?;
                let n = field::<Option<usize>>(a, "n")?.unwrap_or(20);
                ser(serde_json::to_value(ops::head(self.ctx()?, &t, n)?))
            }
            "kalq_query" => {
                let sql = req_str(a, "sql")?;
                let limit = field(a, "limit")?;
                // Validated, then run only through the engine's checked execution.
                let r = ops::query_checked(
                    self.ctx()?,
                    &ops::QueryArgs {
                        sql,
                        limit,
                        out: None,
                    },
                )?;
                ser(serde_json::to_value(r))
            }
            "kalq_formula_catalog" => ser(serde_json::to_value(ops::formula_catalog())),
            "kalq_formula_validate" => {
                let table = req_str(a, "table")?;
                let formula = req_str(a, "formula")?;
                ser(serde_json::to_value(ops::formula_validate(
                    self.ctx()?,
                    &table,
                    &formula,
                )))
            }
            "kalq_formula_complete" => {
                let table = req_str(a, "table")?;
                let text = req_str(a, "text")?;
                let cursor = field(a, "cursor")?;
                ser(serde_json::to_value(ops::formula_complete(
                    self.ctx()?,
                    &table,
                    &text,
                    cursor,
                )))
            }
            "kalq_formula_from_intent" => {
                let table = req_str(a, "table")?;
                let text = req_str(a, "text")?;
                ser(serde_json::to_value(ops::formula_from_intent(
                    self.ctx()?,
                    &table,
                    &text,
                )))
            }
            "kalq_create_table" => {
                if read_only {
                    return Err(OpError::read_only("create table"));
                }
                let def: ops::tables::CreateTable = arg(a)?;
                ser(serde_json::to_value(ops::create_table(self.ctx()?, def)?))
            }
            "kalq_eval" => {
                let mut e: EvalArgs = arg(a)?;
                if read_only && e.save.is_some() {
                    return Err(OpError::read_only("saving formulas"));
                }
                e.limit = e.limit.or(Some(20));
                ser(serde_json::to_value(ops::eval(self.ctx()?, &e)?))
            }
            "kalq_import" => {
                if read_only {
                    return Err(OpError::read_only("import"));
                }
                let i: ImportArgs = arg(a)?;
                ser(serde_json::to_value(ops::import(self.ctx()?, &i)?))
            }
            "kalq_chart" => {
                let mut c: ChartArgs = arg(a)?;
                if a.get("spec_file").is_some() {
                    return Err(invalid_params(
                        "'spec_file' is not available over MCP; use 'spec'",
                    ));
                }
                c.validate_sql = true;
                if read_only && c.save.is_some() {
                    return Err(OpError::read_only("saving charts"));
                }
                let r = ops::chart_in_project(self.ctx()?, &c)?;
                let mut v = serde_json::to_value(&r)?;
                v["path"] = v["out"].clone();
                Ok(v)
            }
            "kalq_export" => {
                if read_only {
                    return Err(OpError::read_only("export"));
                }
                let mut e: ExportArgs = arg(a)?;
                let ctx = self.ctx()?;
                // `ops::export` validates the SQL itself.
                e.out = ops::contain_path(&ctx.project.dir, &e.out)?;
                ser(serde_json::to_value(ops::export(ctx, &e)?))
            }
            "kalq_analyze" => {
                let spec: AnalyzeSpec = arg(a.get("spec").unwrap_or(&Value::Null))?;
                let scores_table: Option<String> = field(a, "scores_table")?;
                let result = ops::analyze(self.ctx()?, &spec)?;
                if let Some(name) = scores_table {
                    ops::save_pca_scores(self.ctx()?, &name, &result)?;
                }
                Ok(result)
            }
            "kalq_run" => {
                if read_only {
                    return Err(OpError::read_only("kalq_run (code execution)"));
                }
                let r: ops::RunArgs = arg(a)?;
                ser(serde_json::to_value(ops::run(self.ctx()?, &r)?))
            }
            "kalq_bundle" => {
                if read_only {
                    return Err(OpError::read_only("bundle"));
                }
                let out = req_str(a, "out")?;
                let overwrite = field::<Option<bool>>(a, "overwrite")?.unwrap_or(false);
                let ctx = self.ctx()?;
                let out = ops::contain_path(&ctx.project.dir, Path::new(&out))?;
                ser(serde_json::to_value(ops::bundle_with_overwrite(
                    ctx, &out, overwrite,
                )?))
            }
            other => Err(OpError::new(
                "unknown_tool",
                format!("unknown tool '{other}'"),
            )),
        }
    }

    /// Handle one JSON-RPC message; `None` for notifications.
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let err_resp = |id, code, message: &str| Some(rpc_error(id, code, message));
        let Some(obj) = msg.as_object() else {
            return err_resp(Value::Null, -32600, "invalid request: expected an object");
        };
        let id = obj.get("id").cloned();
        let id_ok = matches!(&id, None | Some(Value::String(_)) | Some(Value::Number(_)));
        if !id_ok {
            return err_resp(
                Value::Null,
                -32600,
                "invalid request: id must be a string or number",
            );
        }
        let echo = id.clone().unwrap_or(Value::Null);
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return err_resp(echo, -32600, "invalid request: jsonrpc must be \"2.0\"");
        }
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return err_resp(echo, -32600, "invalid request: method must be a string");
        };
        let params = match obj.get("params") {
            None => Value::Null,
            Some(p @ (Value::Object(_) | Value::Array(_))) => p.clone(),
            Some(_) => {
                return err_resp(
                    echo,
                    -32600,
                    "invalid request: params must be an object or array",
                )
            }
        };
        // notifications (notifications/initialized, cancelled, ...) get no response
        id.as_ref()?;
        let reply =
            |result: Value| Some(json!({"jsonrpc": "2.0", "id": echo.clone(), "result": result}));
        match method {
            "initialize" => {
                let Some(requested) = params.get("protocolVersion").and_then(Value::as_str) else {
                    return err_resp(
                        echo,
                        -32602,
                        "invalid params: 'protocolVersion' must be a string",
                    );
                };
                let ver = if SUPPORTED_VERSIONS.contains(&requested) {
                    requested
                } else {
                    PROTOCOL_VERSION
                };
                reply(json!({
                    "protocolVersion": ver,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "kalq-mcp", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "kalq data platform. Start with kalq_tables / kalq_describe, then kalq_query or kalq_eval."
                }))
            }
            "ping" => reply(json!({})),
            "tools/list" => reply(json!({"tools": tool_defs(self.read_only)})),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return err_resp(
                        echo.clone(),
                        -32602,
                        "invalid params: 'name' must be a string",
                    );
                };
                let args = match params.get("arguments") {
                    None => json!({}),
                    Some(a @ Value::Object(_)) => a.clone(),
                    Some(_) => {
                        return err_resp(
                            echo.clone(),
                            -32602,
                            "invalid params: 'arguments' must be an object",
                        )
                    }
                };
                if !tool_defs(self.read_only).iter().any(|t| t["name"] == name) {
                    return if tool_defs(false).iter().any(|t| t["name"] == name) {
                        reply(tool_result(&Err(OpError::read_only(name))))
                    } else {
                        err_resp(echo.clone(), -32602, &format!("unknown tool '{name}'"))
                    };
                }
                match self.call_tool(name, &args) {
                    Err(e) if e.code == "invalid_params" => {
                        err_resp(echo.clone(), -32602, &e.message)
                    }
                    r => reply(tool_result(&r)),
                }
            }
            _ => err_resp(echo.clone(), -32601, &format!("method not found: {method}")),
        }
    }

    /// Serve until stdin closes.
    pub fn serve<R: BufRead, W: Write>(&mut self, input: R, mut output: W) -> std::io::Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let resp = match serde_json::from_str::<Value>(&line) {
                Ok(Value::Array(items)) if items.is_empty() => Some(rpc_error(
                    Value::Null,
                    -32600,
                    "invalid request: empty batch",
                )),
                Ok(Value::Array(items)) => {
                    let rs: Vec<Value> = items.iter().filter_map(|m| self.handle(m)).collect();
                    if rs.is_empty() {
                        None
                    } else {
                        Some(Value::Array(rs))
                    }
                }
                Ok(msg) => self.handle(&msg),
                Err(e) => Some(rpc_error(Value::Null, -32700, &format!("parse error: {e}"))),
            };
            if let Some(r) = resp {
                writeln!(output, "{r}")?;
                output.flush()?;
            }
        }
        Ok(())
    }
}

fn tool_result(r: &Result<Value, OpError>) -> Value {
    let (env, is_err) = match r {
        Ok(d) => (kalq_cli::envelope_ok(d), false),
        Err(e) => (kalq_cli::envelope_err(e), true),
    };
    json!({"content": [{"type": "text", "text": env.to_string()}], "isError": is_err})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_message_without_id_returns_invalid_request() {
        let mut server = Server::new(PathBuf::new(), EngineConfig::default(), false);
        for message in [
            json!({"method": "ping"}),
            json!({"jsonrpc": "2.0"}),
            json!({"jsonrpc": "2.0", "method": "ping", "params": false}),
        ] {
            let reply = server.handle(&message).expect("invalid request reply");
            assert_eq!(reply["error"]["code"], -32600, "{reply}");
            assert_eq!(reply["id"], Value::Null);
        }
        assert!(server
            .handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none());
    }

    #[test]
    fn empty_batch_returns_invalid_request() {
        let mut server = Server::new(PathBuf::new(), EngineConfig::default(), false);
        let mut output = Vec::new();
        server.serve(&b"[]\n"[..], &mut output).unwrap();
        let reply: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(reply["error"]["code"], -32600, "{reply}");
        assert_eq!(reply["id"], Value::Null);
    }

    #[test]
    fn initialize_rejects_malformed_version_argument() {
        let mut server = Server::new(PathBuf::new(), EngineConfig::default(), false);
        for params in [json!({}), json!({"protocolVersion": 1}), json!([])] {
            let reply = server
                .handle(
                    &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params}),
                )
                .unwrap();
            assert_eq!(reply["error"]["code"], -32602, "{reply}");
        }
    }

    #[test]
    fn malformed_optional_tool_arguments_return_invalid_params() {
        let mut server = Server::new(PathBuf::new(), EngineConfig::default(), false);
        for (name, arguments) in [
            ("kalq_head", json!({"table": "Sales", "n": "five"})),
            ("kalq_bundle", json!({"out": "report.zip", "overwrite": 1})),
            (
                "kalq_formula_complete",
                json!({"table": "Sales", "text": "=SUM", "cursor": -1}),
            ),
        ] {
            let reply = server
                .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": arguments}}))
                .unwrap();
            assert_eq!(reply["error"]["code"], -32602, "{reply}");
        }
    }

    #[test]
    fn explicit_null_tool_arguments_return_invalid_params() {
        let mut server = Server::new(PathBuf::new(), EngineConfig::default(), false);
        let reply = server
            .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "kalq_formula_catalog", "arguments": null}}))
            .unwrap();
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
    }

    #[test]
    fn non_object_tool_arguments_return_invalid_params() {
        let mut server = Server::new(PathBuf::new(), EngineConfig::default(), false);
        for (name, arguments) in [
            (
                "kalq_model",
                json!({"action": "relationship_add", "relationship": "x"}),
            ),
            (
                "kalq_model",
                json!({"action": "relationship_update", "id": "r", "patch": 1}),
            ),
            (
                "kalq_model",
                json!({"action": "layout_save", "positions": []}),
            ),
            ("kalq_clean", json!({"action": "preview", "query": "x"})),
            (
                "kalq_clean",
                json!({"action": "save", "name": "q", "query": []}),
            ),
        ] {
            let reply = server
                .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": arguments}}))
                .unwrap();
            assert_eq!(reply["error"]["code"], -32602, "{name} {reply}");
        }
    }

    #[test]
    fn numerical_analysis_kinds_are_advertised() {
        let tools = tool_defs(false);
        let analysis = tools.iter().find(|t| t["name"] == "kalq_analyze").unwrap();
        let kinds = analysis["inputSchema"]["properties"]["spec"]["properties"]["kind"]["enum"]
            .as_array()
            .unwrap();
        for kind in [
            "pca",
            "svd",
            "leecarter",
            "fit_dist",
            "omori",
            "bvalue",
            "bootstrap",
            "permutation",
            "integrate",
            "empirical_product",
        ] {
            assert!(kinds.contains(&json!(kind)));
        }
    }

    #[test]
    fn tool_list_read_only_hides_writers() {
        let names: Vec<String> = tool_defs(true)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"kalq_query".to_string()));
        assert!(!names.contains(&"kalq_import".to_string()));
        assert!(!names.contains(&"kalq_export".to_string()));
        assert!(!names.contains(&"kalq_bundle".to_string()));
        assert!(names.contains(&"kalq_dashboard".to_string()));
        assert!(tool_defs(false).len() > names.len());
        assert!(!names.contains(&"kalq_run".to_string()));
    }

    #[test]
    fn every_schema_is_object() {
        for t in tool_defs(false) {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        }
    }
}

#[cfg(test)]
mod formula_contract_tests {
    #[test]
    fn authoring_tools_are_discoverable() {
        let tools = super::tool_defs(false);
        for name in [
            "kalq_formula_catalog",
            "kalq_formula_validate",
            "kalq_formula_complete",
            "kalq_formula_from_intent",
            "kalq_create_table",
        ] {
            assert!(tools.iter().any(|t| t["name"] == name), "{name}");
        }
        assert!(!super::tool_defs(true)
            .iter()
            .any(|t| t["name"] == "kalq_create_table"));
    }
}
