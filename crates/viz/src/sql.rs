//! DuckDB SQL generation for pushing chart aggregation, binning, and sampling into the engine.

use crate::order::SortTerm;
use crate::spec::{Aggregate, BinSpec, ChartSpec, Encoding, Mark, SortOrder};

const GEO_REL: &str = "__kalq_geo";

/// Quotes a SQL identifier using double quotes, escaping embedded double quotes (`"` -> `""`).
pub fn quote_ident(ident: &str) -> String {
    let mut out = String::with_capacity(ident.len() + 2);
    out.push('"');
    for ch in ident.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// Generates DuckDB SQL that pushes chart aggregation, histogram binning, or reservoir sampling
/// into the query engine so only chart-sized results are transferred to the renderer.
///
/// - Identifiers (both `source_relation` and column names) are quoted with double quotes and
///   embedded double quotes are escaped.
/// - Histograms (or binned `x` channels) compute equi-width bins in SQL.
/// - Queries with any aggregated encoding `GROUP BY` the non-aggregated dimension channels
///   (`x`, `color`, `facet_row`, `facet_col`, `time`, etc.).
/// - Raw point marks with `max_marks > 0` use deterministic stratified sampling.
pub fn aggregation_sql(spec: &ChartSpec, source_relation: &str, max_marks: usize) -> String {
    aggregation_query(spec, source_relation, max_marks).0
}

/// Generate the SQL and its result sort terms together. Order inside an author
/// query or a sampling expression does not declare chart sort intent.
pub fn aggregation_query(
    spec: &ChartSpec,
    source_relation: &str,
    max_marks: usize,
) -> (String, Vec<SortTerm>) {
    let mut order = QueryOrder::default();
    let sql = build_query(spec, source_relation, max_marks, &mut order);
    (sql, order.intent)
}

// The complete grouping key determines which rows survive a cap. It must
// not become a renderer directive (for example, a global legend order).
#[derive(Default)]
struct QueryOrder {
    intent: Vec<SortTerm>,
    dimensions: Vec<String>,
}

impl QueryOrder {
    fn append_limit_ties(&self, order: &mut Vec<String>, prefix: &str) {
        for field in &self.dimensions {
            if !self.intent.iter().any(|term| term.field == *field) {
                order.push(format!("{prefix}{} ASC", quote_ident(field)));
            }
        }
    }
}

fn build_query(
    spec: &ChartSpec,
    source_relation: &str,
    max_marks: usize,
    order: &mut QueryOrder,
) -> String {
    let max_marks = spec.max_marks.unwrap_or(max_marks);
    if let Some(def) = spec.custom_visual() {
        return crate::visual::visual_sql(spec, def, source_relation, max_marks);
    }
    // Choropleth: map country names/aliases to ISO3 in DuckDB before aggregating so that
    // "USA" and "United States" land in the same group.
    if spec.mark == Mark::Choropleth && source_relation != GEO_REL {
        if let Some(geo) = spec.encodings.geo.as_ref().filter(|g| !g.field.is_empty()) {
            let col = format!("__kalq_src.{}", quote_ident(&geo.field));
            let mapped = format!(
                "SELECT __kalq_src.* REPLACE (COALESCE(__kalq_geo_keys.iso, CAST({col} AS VARCHAR)) AS {}) \
                 FROM {} AS __kalq_src LEFT JOIN {} ON __kalq_geo_keys.k = {}",
                quote_ident(&geo.field),
                quote_ident(source_relation),
                crate::geo::values_sql(),
                crate::geo::normalize_sql(&col)
            );
            let mut inner_spec = spec.clone();
            if let Some(c) = inner_spec.encodings.color.as_mut() {
                if !c.is_aggregated() {
                    c.aggregate = Aggregate::Sum;
                }
            }
            let inner = build_query(&inner_spec, GEO_REL, max_marks, order);
            return format!("WITH {GEO_REL} AS ({mapped}) SELECT * FROM ({inner}) AS __result");
        }
    }
    let mut bucketed = spec.clone();
    if bucketed.mark == Mark::Surface3d {
        if let Some(z) = bucketed.encodings.z.as_mut() {
            if !z.is_aggregated() {
                z.aggregate = Aggregate::Mean;
            }
        }
        if bucketed != *spec {
            return build_query(&bucketed, source_relation, max_marks, order);
        }
    }
    if bucketed.mark == Mark::Calendar {
        if let Some(value) = bucketed
            .encodings
            .color
            .as_mut()
            .or(bucketed.encodings.y.as_mut())
        {
            if !value.is_aggregated() {
                value.aggregate = Aggregate::Sum;
            }
        }
    }
    let mut projections = Vec::new();
    let channels = [
        &mut bucketed.encodings.geo,
        &mut bucketed.encodings.longitude,
        &mut bucketed.encodings.latitude,
        &mut bucketed.encodings.x,
        &mut bucketed.encodings.y,
        &mut bucketed.encodings.z,
        &mut bucketed.encodings.color,
        &mut bucketed.encodings.size,
        &mut bucketed.encodings.shape,
        &mut bucketed.encodings.opacity,
        &mut bucketed.encodings.facet_row,
        &mut bucketed.encodings.facet_col,
        &mut bucketed.encodings.time,
    ];
    for channel in channels
        .into_iter()
        .flatten()
        .chain(bucketed.encodings.tooltip.iter_mut())
    {
        if spec.mark == Mark::Calendar
            && spec
                .encodings
                .x
                .as_ref()
                .is_some_and(|x| x.field == channel.field)
        {
            channel.timeunit = Some(crate::spec::TimeUnit::Day);
        }
        if let Some(unit) = channel.timeunit.take() {
            let col = quote_ident(&channel.field);
            let unit = format!("{unit:?}").to_lowercase();
            let expr = match unit.as_str() {
                "dayofweek" => format!("EXTRACT(dow FROM TRY_CAST({col} AS TIMESTAMP))"),
                "monthofyear" => format!("EXTRACT(month FROM TRY_CAST({col} AS TIMESTAMP))"),
                _ => format!("DATE_TRUNC('{unit}', TRY_CAST({col} AS TIMESTAMP))"),
            };
            let projection = format!("{expr} AS {col}");
            if !projections.contains(&projection) {
                projections.push(projection);
            }
        }
    }
    if !projections.is_empty() {
        if bucketed.mark == Mark::Calendar {
            bucketed.mark = Mark::Heatmap;
        }
        let inner = build_query(&bucketed, "__bucketed", max_marks, order);
        return format!(
            "WITH __bucketed AS (SELECT * REPLACE ({}) FROM {}) SELECT * FROM ({inner}) AS __result",
            projections.join(", "),
            quote_ident(source_relation)
        );
    }
    if spec.top_n.is_some() {
        return top_n_sql(spec, source_relation, max_marks, order);
    }
    if spec.mark == Mark::Ridgeline {
        return ridge_sql(spec, source_relation, max_marks, order);
    }
    let rel = quote_ident(source_relation);
    let enc = &spec.encodings;

    // 1. Histogram or explicitly binned X channel
    let x_binned = enc.x.as_ref().is_some_and(Encoding::is_binned);
    if spec.mark == Mark::Histogram || x_binned {
        if let Some(x_enc) = enc.x.as_ref() {
            return histogram_sql(spec, x_enc, &rel, max_marks, order);
        }
    }

    // 2. Check if any channel requests an aggregate
    let all_channels: [Option<&Encoding>; 13] = [
        enc.geo.as_ref(),
        enc.longitude.as_ref(),
        enc.latitude.as_ref(),
        enc.x.as_ref(),
        enc.y.as_ref(),
        enc.z.as_ref(),
        enc.color.as_ref(),
        enc.size.as_ref(),
        enc.shape.as_ref(),
        enc.opacity.as_ref(),
        enc.facet_row.as_ref(),
        enc.facet_col.as_ref(),
        enc.time.as_ref(),
    ];

    let has_aggregate = all_channels.iter().flatten().any(|e| e.is_aggregated());

    if has_aggregate {
        return grouped_sql(spec, &all_channels, &rel, max_marks, order);
    }

    // 3. Raw (non-aggregated) query
    raw_sql(spec, &all_channels, &rel, max_marks, order)
}

fn agg_expr(enc: &Encoding) -> (String, String) {
    let is_star = enc.field.is_empty() || enc.field == "*";
    let alias_raw = if is_star { "count" } else { enc.field.as_str() };
    (measure_expr(enc), quote_ident(alias_raw))
}

/// SQL for a channel's value: the aggregate (or measure SQL) when aggregated, else the column
/// (truncated to its `timeunit` when one is set).
pub(crate) fn measure_expr(enc: &Encoding) -> String {
    let is_star = enc.field.is_empty() || enc.field == "*";
    if let Some(expr) = enc
        .measure_sql
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("({expr})");
    }
    let col = if is_star {
        "*".to_string()
    } else {
        quote_ident(&enc.field)
    };

    match enc.aggregate {
        Aggregate::None => match enc.timeunit {
            Some(unit) if !is_star => {
                let unit = format!("{unit:?}").to_lowercase();
                match unit.as_str() {
                    "dayofweek" => format!("EXTRACT(dow FROM TRY_CAST({col} AS TIMESTAMP))"),
                    "monthofyear" => format!("EXTRACT(month FROM TRY_CAST({col} AS TIMESTAMP))"),
                    _ => format!("DATE_TRUNC('{unit}', TRY_CAST({col} AS TIMESTAMP))"),
                }
            }
            _ => col,
        },
        Aggregate::Sum => format!("SUM({col})"),
        Aggregate::Mean => format!("AVG({col})"),
        Aggregate::Count => format!("COUNT({col})"),
        Aggregate::Min => format!("MIN({col})"),
        Aggregate::Max => format!("MAX({col})"),
        Aggregate::Median => format!("MEDIAN({col})"),
    }
}

fn sort_keyword(order: SortOrder) -> &'static str {
    match order {
        SortOrder::Asc | SortOrder::Data => "ASC",
        SortOrder::Desc => "DESC",
    }
}

fn histogram_sql(
    spec: &ChartSpec,
    x_enc: &Encoding,
    rel: &str,
    max_marks: usize,
    plan: &mut QueryOrder,
) -> String {
    let enc = &spec.encodings;
    let x_col = quote_ident(&x_enc.field);
    let x_alias = quote_ident(&x_enc.field);

    let bin_spec = x_enc.bin.as_ref();
    let fixed_step = bin_spec.and_then(BinSpec::step);
    let num_bins = bin_spec
        .and_then(BinSpec::bin_count)
        .unwrap_or(BinSpec::DEFAULT_BINS);

    let mut select_items: Vec<String> = Vec::new();
    let mut group_indices: Vec<usize> = Vec::new();

    if let Some(step) = fixed_step {
        select_items.push(format!("FLOOR({x_col} / {step}) * {step} AS {x_alias}"));
    } else {
        let bins_f = num_bins as f64;
        let max_idx = num_bins.saturating_sub(1);
        select_items.push(format!(
            "CASE WHEN __bounds.__max = __bounds.__min THEN __bounds.__min \
             ELSE __bounds.__min + LEAST(FLOOR(({x_col} - __bounds.__min) / ((__bounds.__max - __bounds.__min) / {bins_f:.1})), {max_idx}) \
             * ((__bounds.__max - __bounds.__min) / {bins_f:.1}) END AS {x_alias}"
        ));
    }
    group_indices.push(1);

    // Extra grouping dimensions (color, facet_row, facet_col, time)
    let mut seen_dims: Vec<&str> = vec![x_enc.field.as_str()];
    for dim in [
        enc.color.as_ref(),
        enc.facet_row.as_ref(),
        enc.facet_col.as_ref(),
        enc.time.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if !dim.is_aggregated() && !seen_dims.contains(&dim.field.as_str()) {
            seen_dims.push(dim.field.as_str());
            select_items.push(quote_ident(&dim.field));
            group_indices.push(select_items.len());
        }
    }

    // Measure: explicit y aggregate or default COUNT(*) AS "count"
    if let Some(y_enc) = enc.y.as_ref() {
        if y_enc.is_aggregated() {
            let (expr, alias) = agg_expr(y_enc);
            select_items.push(format!("{expr} AS {alias}"));
        } else {
            let alias = if y_enc.field.is_empty() {
                quote_ident("count")
            } else {
                quote_ident(&y_enc.field)
            };
            select_items.push(format!("COUNT(*) AS {alias}"));
        }
    } else {
        select_items.push("COUNT(*) AS \"count\"".to_string());
    }

    let group_clause = group_indices
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");

    let mut order_items: Vec<String> = Vec::new();
    if let Some(time_enc) = enc.time.as_ref() {
        let direction = axis_sql_direction(time_enc);
        let dir = sort_keyword(direction);
        order_items.push(format!("{} {dir}", quote_ident(&time_enc.field)));
        push_term(&mut plan.intent, &time_enc.field, direction);
    }
    let x_dir = axis_sql_direction(x_enc);
    order_items.push(format!("1 {}", sort_keyword(x_dir)));
    push_term(&mut plan.intent, &x_enc.field, x_dir);

    plan.dimensions = seen_dims.into_iter().map(str::to_owned).collect();
    let limit_clause = if max_marks > 0 {
        plan.append_limit_ties(&mut order_items, "");
        format!(" LIMIT {max_marks}")
    } else {
        String::new()
    };

    if fixed_step.is_some() {
        format!(
            "SELECT {} FROM {rel} WHERE {x_col} IS NOT NULL GROUP BY {group_clause} ORDER BY {}{limit_clause}",
            select_items.join(", "),
            order_items.join(", ")
        )
    } else {
        format!(
            "WITH __bounds AS (SELECT MIN({x_col}) AS __min, MAX({x_col}) AS __max FROM {rel} WHERE {x_col} IS NOT NULL) \
             SELECT {} FROM {rel}, __bounds WHERE {x_col} IS NOT NULL GROUP BY {group_clause} ORDER BY {}{limit_clause}",
            select_items.join(", "),
            order_items.join(", ")
        )
    }
}

fn grouped_sql(
    spec: &ChartSpec,
    all_channels: &[Option<&Encoding>; 13],
    rel: &str,
    max_marks: usize,
    plan: &mut QueryOrder,
) -> String {
    let mut select_items: Vec<String> = Vec::new();
    let mut group_items: Vec<String> = Vec::new();
    let mut seen_aliases: Vec<String> = Vec::new();

    // First emit non-aggregated dimension channels
    for enc in all_channels.iter().flatten() {
        if !enc.is_aggregated() && !enc.field.is_empty() {
            let quoted = quote_ident(&enc.field);
            if !seen_aliases.contains(&quoted) {
                seen_aliases.push(quoted.clone());
                select_items.push(quoted.clone());
                plan.dimensions.push(enc.field.clone());
                group_items.push(quoted);
            }
        }
    }

    // Then emit aggregated measure channels
    for enc in all_channels.iter().flatten() {
        if enc.is_aggregated() {
            let (expr, alias) = agg_expr(enc);
            if !seen_aliases.contains(&alias) {
                seen_aliases.push(alias.clone());
                select_items.push(format!("{expr} AS {alias}"));
            }
        }
    }

    if select_items.is_empty() {
        select_items.push("*".to_string());
    }

    let mut sql = format!("SELECT {} FROM {rel}", select_items.join(", "));

    if !group_items.is_empty() {
        sql.push_str(" GROUP BY ");
        sql.push_str(&group_items.join(", "));
    }

    query_order(spec, all_channels, true, &mut plan.intent);
    let mut order = sql_terms(&plan.intent, "");
    if max_marks > 0 {
        // Once LIMIT has discarded a group, the renderer cannot recover it.
        plan.append_limit_ties(&mut order, "");
    }
    append_order(&mut sql, &order);
    if plan.intent.is_empty() {
        // GROUP BY destroys input run order. Declare the natural position
        // of the output groups even when SQL can return them in any order.
        plan.intent.extend(natural_x_order(spec));
    }

    if max_marks > 0 {
        sql.push_str(&format!(" LIMIT {max_marks}"));
    }

    sql
}

fn raw_sql(
    spec: &ChartSpec,
    all_channels: &[Option<&Encoding>; 13],
    rel: &str,
    max_marks: usize,
    plan: &mut QueryOrder,
) -> String {
    let intent = &mut plan.intent;
    let mut cols: Vec<String> = Vec::new();
    for enc in all_channels
        .iter()
        .flatten()
        .copied()
        .chain(spec.encodings.tooltip.iter())
    {
        if !enc.field.is_empty() {
            let q = quote_ident(&enc.field);
            if !cols.contains(&q) {
                cols.push(q);
                plan.dimensions.push(enc.field.clone());
            }
        }
    }

    let select_list = if cols.is_empty() {
        "*".to_string()
    } else {
        cols.join(", ")
    };

    let mut sql = format!("SELECT {select_list} FROM {rel}");

    // Round-robin within strata preserves rare groups. Hash ordering makes selection
    // independent of scan order and repeatable across executions (no first-N bias).
    if spec.mark.is_scatter_like() && max_marks > 0 {
        if cols.is_empty() {
            return format!("WITH __kalq_input AS (SELECT *, hash(__kalq_row) AS __kalq_hash FROM {rel} AS __kalq_row), __kalq_binned AS (SELECT *, NTILE(32) OVER (ORDER BY __kalq_hash) AS __kalq_stratum FROM __kalq_input) SELECT * EXCLUDE (__kalq_hash, __kalq_stratum) FROM __kalq_binned ORDER BY ROW_NUMBER() OVER (PARTITION BY __kalq_stratum ORDER BY __kalq_hash), __kalq_hash LIMIT {max_marks}");
        }
        let strata = [
            &spec.encodings.color,
            &spec.encodings.facet_row,
            &spec.encodings.facet_col,
            &spec.encodings.time,
        ]
        .into_iter()
        .flatten()
        .map(|e| quote_ident(&e.field))
        .collect::<Vec<_>>();
        let hash = format!("hash({})", cols.join(", "));
        let (source, partition) = if strata.is_empty() {
            let key = spec
                .encodings
                .x
                .as_ref()
                .map(|e| quote_ident(&e.field))
                .unwrap_or_else(|| hash.clone());
            (format!("(SELECT *, NTILE(32) OVER (ORDER BY {key}, {hash}) AS __kalq_stratum FROM {rel})"), "__kalq_stratum".to_string())
        } else {
            (rel.to_string(), strata.join(", "))
        };
        let sample = format!("SELECT {select_list} FROM {source} ORDER BY ROW_NUMBER() OVER (PARTITION BY {partition} ORDER BY {hash}), {hash} LIMIT {max_marks}");
        let path_order = if spec.mark == Mark::Line3d {
            spec.encodings.time.as_ref().or(spec.encodings.x.as_ref())
        } else {
            spec.encodings.time.as_ref()
        };
        return if let Some(time) = path_order.filter(|e| e.sort != Some(SortOrder::Data)) {
            let direction = axis_sql_direction(time);
            push_term(intent, &time.field, direction);
            format!(
                "SELECT * FROM ({sample}) AS __kalq_sample ORDER BY {} {}",
                quote_ident(&time.field),
                sort_keyword(direction)
            )
        } else {
            sample
        };
    }

    query_order(spec, all_channels, false, intent);
    let mut order = sql_terms(intent, "");
    // An unsorted raw query may carry the author's input order. Only
    // break ties when the builder itself has introduced an ordering.
    if max_marks > 0 && !order.is_empty() {
        plan.append_limit_ties(&mut order, "");
    }
    append_order(&mut sql, &order);

    if max_marks > 0 {
        sql.push_str(&format!(" LIMIT {max_marks}"));
    }

    sql
}

fn axis_sql_direction(encoding: &Encoding) -> SortOrder {
    encoding
        .sort
        .filter(|s| *s != SortOrder::Data)
        .unwrap_or(SortOrder::Asc)
}

fn push_term(intent: &mut Vec<SortTerm>, field: &str, direction: SortOrder) {
    if !intent.iter().any(|term| term.field == field) {
        intent.push(SortTerm {
            field: field.into(),
            direction,
        });
    }
}

fn query_order(
    spec: &ChartSpec,
    all_channels: &[Option<&Encoding>],
    grouped: bool,
    intent: &mut Vec<SortTerm>,
) {
    let e = &spec.encodings;
    if let Some(time) = e
        .time
        .as_ref()
        .filter(|e| !e.field.is_empty() && e.sort != Some(SortOrder::Data))
    {
        push_term(intent, &time.field, axis_sql_direction(time));
    }
    if matches!(spec.mark, Mark::Line | Mark::Area | Mark::PolarLine) {
        if let Some(x) = e.x.as_ref().filter(|e| e.sort != Some(SortOrder::Data)) {
            push_term(intent, &x.field, axis_sql_direction(x));
        }
    }
    if grouped && spec.mark == Mark::Surface3d {
        for e in [&e.y, &e.x].into_iter().flatten() {
            push_term(intent, &e.field, SortOrder::Asc);
        }
    }
    for enc in all_channels.iter().flatten() {
        if let Some(sort) = enc.sort.filter(|s| *s != SortOrder::Data) {
            if grouped && (enc.field.is_empty() || enc.field == "*") {
                push_term(intent, "count", sort);
            } else if !enc.field.is_empty() {
                push_term(intent, &enc.field, sort);
            }
        }
    }
}

fn sql_terms(intent: &[SortTerm], prefix: &str) -> Vec<String> {
    intent
        .iter()
        .map(|term| {
            format!(
                "{prefix}{} {}",
                quote_ident(&term.field),
                sort_keyword(term.direction)
            )
        })
        .collect()
}

fn append_order(sql: &mut String, order: &[String]) {
    if !order.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order.join(", "));
    }
}

/// Compile SQL with conservative metadata hints. A zero budget defaults 2D scatter to 50,000 rows and other raw marks to 5,000.
/// Use `max_marks: Some(0)` for unlimited rows and `chart_meta` after execution for actual counts.
pub fn aggregation_sql_with_meta(
    spec: &ChartSpec,
    relation: &str,
    max_marks: usize,
) -> (String, crate::spec::ChartMeta) {
    let max_marks = default_chart_budget(spec, max_marks);
    let mut meta = chart_meta(spec, None, 0);
    if spec.mark.is_scatter_like() && max_marks > 0 {
        meta.notes.push("Raw rows use deterministic stratified sampling; supply source and plotted counts to determine whether rows were sampled".into());
    }
    (aggregation_sql(spec, relation, max_marks), meta)
}
/// Generate SQL with the chart's default point sampling budget and sort intent.
pub fn chart_query(spec: &ChartSpec, relation: &str, max_marks: usize) -> (String, Vec<SortTerm>) {
    aggregation_query(spec, relation, default_chart_budget(spec, max_marks))
}

/// The default position key for rows from an unordered generated relation.
pub fn natural_x_order(spec: &ChartSpec) -> Option<SortTerm> {
    let x = spec.encodings.x.as_ref()?;
    if x.sort.is_some() || x.field.is_empty() {
        return None;
    }
    Some(SortTerm {
        field: x.field.clone(),
        direction: SortOrder::Asc,
    })
}

fn default_chart_budget(spec: &ChartSpec, max_marks: usize) -> usize {
    spec.max_marks.unwrap_or({
        if max_marks != 0 || !spec.mark.is_scatter_like() {
            max_marks
        } else if matches!(spec.mark, Mark::Scatter | Mark::Bubble) {
            50_000
        } else {
            5000
        }
    })
}

/// Compute disclosure metadata from actual source and returned row counts.
pub fn chart_meta(spec: &ChartSpec, source: Option<u64>, plotted: u64) -> crate::spec::ChartMeta {
    let e = &spec.encodings;
    let visual_aggregated = spec.custom_visual().is_some_and(|def| {
        def.slots.iter().any(|slot| {
            e.slots.get(&slot.id).is_some_and(|enc| {
                enc.is_aggregated() || slot.aggregate.is_some_and(Aggregate::is_aggregated)
            })
        })
    });
    let aggregated = matches!(
        spec.mark,
        Mark::Histogram | Mark::Ridgeline | Mark::Calendar | Mark::Choropleth | Mark::Surface3d
    ) || visual_aggregated
        || spec.top_n.is_some()
        || [
            &e.x,
            &e.y,
            &e.z,
            &e.color,
            &e.size,
            &e.opacity,
            &e.shape,
            &e.facet_row,
            &e.facet_col,
            &e.time,
        ]
        .into_iter()
        .flatten()
        .any(|e| e.is_aggregated() || e.is_binned());
    let sampled = !aggregated && spec.mark.is_scatter_like() && source.is_some_and(|n| n > plotted);
    let mut notes = Vec::new();
    if aggregated {
        notes.push("Values aggregated in DuckDB".into());
    }
    if sampled {
        notes.push("Deterministic stratified sample: plotted fewer rows than the source; increase max_marks or set it to 0 for all rows".into());
    }
    crate::spec::ChartMeta {
        rows_source: source,
        rows_plotted: plotted,
        sampled,
        aggregated,
        notes,
        unmatched_geo: None,
    }
}
fn top_n_sql(spec: &ChartSpec, relation: &str, max_marks: usize, plan: &mut QueryOrder) -> String {
    let top = spec.top_n.as_ref().expect("top_n");
    let channel = if top.channel == "x" {
        &spec.encodings.x
    } else {
        &spec.encodings.color
    };
    let Some(channel) = channel else {
        let mut s = spec.clone();
        s.top_n = None;
        return build_query(&s, relation, max_marks, plan);
    };
    let mut inner = spec.clone();
    inner.top_n = None;
    inner.max_marks = Some(0);
    let field = quote_ident(&channel.field);
    if let Some(y) = inner.encodings.y.as_mut() {
        if !y.is_aggregated() {
            y.aggregate = Aggregate::Sum;
        }
    }
    if inner.encodings.y.is_none() {
        inner.encodings.y = Some(Encoding::new("*").with_aggregate(Aggregate::Count));
    }
    let score = inner
        .encodings
        .y
        .as_ref()
        .map(|y| agg_expr(y).0)
        .unwrap_or_else(|| "COUNT(*)".into());
    let label = top.other_label.replace('\'', "''");
    let rel = quote_ident(relation);
    let ranked = format!("SELECT {field}, ROW_NUMBER() OVER (ORDER BY {score} DESC, {field}) AS __rank FROM {rel} GROUP BY {field}");
    let folded=format!("SELECT __source.* REPLACE (CASE WHEN __scores.__rank <= {} THEN CAST(__source.{field} AS VARCHAR) ELSE '{label}' END AS {field}) FROM {rel} AS __source LEFT JOIN __scores ON __source.{field} IS NOT DISTINCT FROM __scores.{field}",top.n);
    // The ranked CTE selects the top categories. Also order the outer result
    // by that rank, even if the displayed aggregate differs from the score.
    let mut inner_order = QueryOrder::default();
    let output = build_query(&inner, "__folded", 0, &mut inner_order);
    let display_ranks = format!(
        "SELECT CAST({field} AS VARCHAR) AS __label, MIN(__rank) AS __rank \
         FROM __scores WHERE __rank <= {} GROUP BY 1",
        top.n
    );
    let mut order = vec!["__display.__rank ASC NULLS LAST".to_string()];
    order.extend(sql_terms(&inner_order.intent, "__result."));
    // Keep rank ahead of positions. Only the OUTER query limits the
    // result, so resolve any remaining group ties there, after folding.
    plan.dimensions = inner_order.dimensions;
    push_term(&mut plan.intent, &channel.field, SortOrder::Data);
    for term in inner_order.intent {
        push_term(&mut plan.intent, &term.field, term.direction);
    }
    let limit = if max_marks > 0 {
        plan.append_limit_ties(&mut order, "__result.");
        format!(" LIMIT {max_marks}")
    } else {
        String::new()
    };
    format!(
        "WITH __scores AS ({ranked}), __folded AS ({folded}), __display AS ({display_ranks}) \
         SELECT __result.* FROM ({output}) AS __result \
         LEFT JOIN __display ON CAST(__result.{field} AS VARCHAR) IS NOT DISTINCT FROM __display.__label \
         ORDER BY {}{limit}",
        order.join(", ")
    )
}
fn ridge_sql(spec: &ChartSpec, relation: &str, max_marks: usize, order: &mut QueryOrder) -> String {
    let mut histogram = spec.clone();
    histogram.mark = Mark::Histogram;
    if histogram.encodings.color.is_none() {
        histogram.encodings.color = histogram.encodings.y.clone();
    }
    histogram.encodings.y = None;
    build_query(&histogram, relation, max_marks, order)
}
