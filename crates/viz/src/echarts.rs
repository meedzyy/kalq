//! Compiler from `ChartSpec` + `DataTable` into an Apache ECharts 6.x `option` JSON value.

use std::collections::{BTreeSet, HashMap};

use serde_json::{json, Map, Value};

use crate::order::{canonical_rows, compare, unique_labels, value_as_label, GroupOrder, SortTerm};
use crate::spec::{
    resolve_palette, BinSpec, ChartSpec, ColorScaleType, DataTable, Mark, SortOrder,
};

// ---------------------------------------------------------------------------------------------
// Perceptual colour system ("Instrument"). Checked in `tests/palette.rs`: the categorical default
// keeps every pair apart under deuteranopia, protanopia and tritanopia simulation; the sequential
// ramps rise monotonically in OKLab lightness; the diverging ramps are symmetric around a neutral
// midpoint (light surface in light mode, dark surface in dark mode).
// ---------------------------------------------------------------------------------------------

/// Default categorical palette: 8 hues tuned in OKLCH (L 0.55-0.85, C 0.08-0.14). Every pair stays
/// at least 0.06 apart in OKLab under all three colour-vision-deficiency simulations.
pub const CATEGORICAL_DEFAULT: [&str; 8] = [
    "#3A6FB0", "#E39A35", "#2C9E83", "#C95A49", "#A87DC2", "#7DC0E4", "#E8D46A", "#5F6B7A",
];

/// Viridis (perceptually uniform, CVD-safe, greyscale-legible): the default continuous scale.
pub const SEQUENTIAL_VIRIDIS: [&str; 5] = ["#440154", "#3B528B", "#21918C", "#5EC962", "#FDE725"];

/// Dark-mode viridis: the near-black low end is dropped so small values stay visible on a dark
/// surface.
pub const SEQUENTIAL_VIRIDIS_DARK: [&str; 5] =
    ["#3B528B", "#2C728E", "#21918C", "#5EC962", "#FDE725"];

/// Diverging blue-neutral-red, re-tuned in OKLCH (ends at L 0.48/0.50, midpoint L 0.965).
pub const DIVERGING_LIGHT: [&str; 5] = ["#285E9F", "#7EA9D5", "#F1F4F7", "#DD9684", "#A8372A"];

/// Diverging for dark surfaces: the midpoint is a dark neutral and the ends get lighter.
pub const DIVERGING_DARK: [&str; 5] = ["#6DB0F4", "#4F78A2", "#31363C", "#AD6351", "#F28979"];

/// Categorical palette by name. `None`, `"default"`, `"kalq"` and `"instrument"` give the CVD-safe
/// default; every other name goes through [`resolve_palette`] (`"editorial"` keeps the old look).
pub fn categorical_palette(name: Option<&str>) -> &'static [&'static str] {
    match name.map(str::to_ascii_lowercase).as_deref() {
        None | Some("" | "default" | "kalq" | "instrument") => &CATEGORICAL_DEFAULT,
        Some(_) => resolve_palette(name),
    }
}

fn is_dark(spec: &ChartSpec) -> bool {
    spec.theme == crate::spec::Theme::Dark
}

fn sequential_colors(spec: &ChartSpec) -> Value {
    if is_dark(spec) {
        json!(SEQUENTIAL_VIRIDIS_DARK)
    } else {
        json!(SEQUENTIAL_VIRIDIS)
    }
}

fn diverging_colors(spec: &ChartSpec) -> Value {
    if is_dark(spec) {
        json!(DIVERGING_DARK)
    } else {
        json!(DIVERGING_LIGHT)
    }
}

/// Light-to-dark blue rank bands (light surface) used by quantile scales without a scheme.
const QUANTILE_LIGHT: [&str; 7] = [
    "#DFE9FF", "#C5D8FF", "#A4BFFF", "#7C9EFA", "#5376ED", "#3152D1", "#1D339F",
];
/// Dark-surface variant: low bands stay visible, high bands are the brightest.
const QUANTILE_DARK: [&str; 7] = [
    "#22305A", "#2B4285", "#3557B3", "#4A70D6", "#6E8FEB", "#97B1F7", "#C5D6FF",
];

fn hex_rgb(h: &str) -> Option<[f64; 3]> {
    let h = h.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
    Some([c(0)?, c(2)?, c(4)?])
}

/// `n` colours sampled evenly (linear sRGB interpolation) along a ramp of hex stops.
fn sample_ramp(stops: &[[f64; 3]], n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            let t = if n == 1 {
                1.0
            } else {
                i as f64 / (n - 1) as f64
            };
            let pos = t * (stops.len() - 1) as f64;
            let (k, f) = (pos.floor() as usize, pos.fract());
            let a = stops[k.min(stops.len() - 1)];
            let b = stops[(k + 1).min(stops.len() - 1)];
            let mix = |j: usize| (a[j] + (b[j] - a[j]) * f).round() as u8;
            format!("#{:02X}{:02X}{:02X}", mix(0), mix(1), mix(2))
        })
        .collect()
}

fn short_number(v: f64) -> String {
    let a = v.abs();
    let (x, s) = if a >= 1e12 {
        (v / 1e12, "T")
    } else if a >= 1e9 {
        (v / 1e9, "B")
    } else if a >= 1e6 {
        (v / 1e6, "M")
    } else if a >= 1e4 {
        (v / 1e3, "K")
    } else {
        (v, "")
    };
    let t = if x.abs() >= 100. {
        format!("{x:.0}")
    } else if x.abs() >= 10. {
        format!("{x:.1}")
    } else {
        format!("{x:.2}")
    };
    let t = if t.contains('.') {
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        t
    };
    format!("{t}{s}")
}

/// Piecewise visualMap with `color_scale.steps` (default 7) equal-count groups over `values`.
/// Pieces are half-open `[gte, lt)` so ties never straddle two colours; the first piece is
/// open below and the last open above.
pub(crate) fn quantile_visual_map(spec: &ChartSpec, values: &[f64]) -> Value {
    let steps = spec.color_scale.steps.unwrap_or(7).clamp(2, 20) as usize;
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    let ramp: Vec<[f64; 3]> = match spec.color_scale.scheme.as_deref() {
        Some("viridis") => SEQUENTIAL_VIRIDIS
            .iter()
            .filter_map(|h| hex_rgb(h))
            .collect(),
        _ if is_dark(spec) => QUANTILE_DARK.iter().filter_map(|h| hex_rgb(h)).collect(),
        _ => QUANTILE_LIGHT.iter().filter_map(|h| hex_rgb(h)).collect(),
    };
    let colors = sample_ramp(&ramp, steps);
    // Lower bound of each group; duplicates collapse so groups stay disjoint.
    let mut starts: Vec<(f64, usize)> = vec![];
    if !v.is_empty() {
        for k in 0..steps {
            let lo = v[k * v.len() / steps];
            if starts.last().is_none_or(|s| s.0 < lo) {
                starts.push((lo, k));
            }
        }
    }
    let n = starts.len();
    let pieces: Vec<Value> = starts
        .iter()
        .enumerate()
        .map(|(i, &(lo, k))| {
            let mut p = Map::new();
            if i > 0 {
                p.insert("gte".into(), json!(lo));
            }
            let hi = starts.get(i + 1).map(|s| s.0);
            if let Some(hi) = hi {
                p.insert("lt".into(), json!(hi));
            }
            // Spread collapsed groups over the full ramp so the darkest band is always used.
            let c = if n == steps {
                k
            } else {
                (i * (steps - 1)) / (n - 1).max(1)
            };
            p.insert("color".into(), json!(colors[c]));
            let top = v.iter().rev().find(|x| hi.is_none_or(|h| **x < h)).copied();
            let label = match top {
                Some(t) if t != lo => format!("{} – {}", short_number(lo), short_number(t)),
                _ => short_number(lo),
            };
            p.insert("label".into(), json!(label));
            Value::Object(p)
        })
        .collect();
    json!({
        "type":"piecewise","show":true,"pieces":pieces,"orient":"horizontal","left":"center",
        "bottom":8,"itemGap":4,"itemWidth":18,"itemHeight":10,"text":["High","Low"]
    })
}

const SHAPES: [&str; 6] = ["circle", "rect", "triangle", "diamond", "pin", "arrow"];
const DATA_ZOOM_THRESHOLD: usize = 25;
const LARGE_SCATTER_THRESHOLD: usize = 2_000;

/// Compiles a `ChartSpec` and its `DataTable` into a complete Apache ECharts 6.x option object.
fn compile_option(spec: &ChartSpec, data: &DataTable, intent: &[SortTerm]) -> Value {
    let sorted = canonical_rows(spec, data, intent);
    let groups = GroupOrder::new(spec, data, intent, sorted.as_ref().unwrap_or(data));
    let data = sorted.as_ref().unwrap_or(data);
    // If `time` encoding is present, compile into an ECharts timeline + per-frame options.
    // (line3d uses `time` only to order its path.)
    if let Some(time_enc) = spec
        .encodings
        .time
        .as_ref()
        .filter(|_| spec.mark != Mark::Line3d)
    {
        if let Some(time_idx) = data.col_index(&time_enc.field) {
            return build_timeline_option(spec, data, &groups, time_idx, time_enc.sort);
        }
    }

    // If `facet_row` or `facet_col` is present on a cartesian mark, build a multi-grid faceted layout.
    if spec.mark.is_cartesian()
        && (spec.encodings.facet_row.is_some() || spec.encodings.facet_col.is_some())
    {
        if let Some(faceted) = build_faceted_option(spec, data, &groups) {
            return faceted;
        }
    }

    build_single_option(spec, data, &groups)
}

fn build_single_option(spec: &ChartSpec, data: &DataTable, groups: &GroupOrder) -> Value {
    let mut opt = Map::new();

    // Color palette
    let palette = categorical_palette(spec.palette.as_deref());
    opt.insert("color".to_string(), json!(palette));

    // Animation defaults
    opt.insert("animationDuration".to_string(), json!(450));
    opt.insert("animationEasing".to_string(), json!("cubicOut"));

    // Title & subtitle
    if spec.title.is_some() || spec.subtitle.is_some() {
        let mut title_obj = Map::new();
        if let Some(t) = &spec.title {
            title_obj.insert("text".to_string(), json!(t));
        }
        if let Some(s) = &spec.subtitle {
            title_obj.insert("subtext".to_string(), json!(s));
        }
        title_obj.insert("left".to_string(), json!("left"));
        opt.insert("title".to_string(), Value::Object(title_obj));
    }

    // Toolbox with saveAsImage
    let mut features = Map::new();
    features.insert("saveAsImage".to_string(), json!({ "pixelRatio": 2 }));
    features.insert("restore".to_string(), json!({}));
    if spec.mark.is_cartesian() && spec.mark != Mark::BarRace {
        features.insert("dataZoom".to_string(), json!({ "yAxisIndex": "none" }));
    }
    opt.insert("toolbox".to_string(), json!({ "feature": features }));

    // Dispatch by mark
    match spec.mark {
        Mark::Choropleth | Mark::GeoScatter => populate_map(&mut opt, spec, data),
        Mark::Bar => populate_bar_line_area(&mut opt, spec, data, groups, "bar", false),
        Mark::Line => populate_bar_line_area(&mut opt, spec, data, groups, "line", false),
        Mark::Area => populate_bar_line_area(&mut opt, spec, data, groups, "line", true),
        Mark::Scatter => populate_scatter(&mut opt, spec, data, groups, false),
        Mark::Bubble => populate_scatter(&mut opt, spec, data, groups, true),
        Mark::Pie => populate_pie(&mut opt, spec, data, false),
        Mark::Donut => populate_pie(&mut opt, spec, data, true),
        Mark::Heatmap => populate_heatmap(&mut opt, spec, data, groups),
        Mark::Histogram => populate_histogram(&mut opt, spec, data),
        Mark::Boxplot => populate_boxplot(&mut opt, spec, data),
        Mark::Treemap => populate_treemap(&mut opt, spec, data, groups),
        Mark::Sankey => populate_sankey(&mut opt, spec, data),
        Mark::Radar => populate_radar(&mut opt, spec, data, groups),
        Mark::Funnel => populate_funnel(&mut opt, spec, data),
        Mark::Gauge => populate_gauge(&mut opt, spec, data),
        Mark::Candlestick => populate_candlestick(&mut opt, spec, data),
        Mark::Custom => return spec.raw_option.clone().unwrap_or(json!({})),
        Mark::PolarBar
        | Mark::PolarLine
        | Mark::Calendar
        | Mark::Ridgeline
        | Mark::Parallel
        | Mark::ScatterMatrix => populate_extended(&mut opt, spec, data, groups),
        Mark::Bar3d | Mark::Scatter3d => populate_scatter3d(&mut opt, spec, data, groups),
        Mark::Surface3d => populate_surface3d(&mut opt, spec, data, groups),
        Mark::Line3d => populate_line3d(&mut opt, spec, data, groups),
        Mark::Globe => populate_globe(&mut opt, spec, data, groups),
        Mark::BarRace => populate_bar_race(&mut opt, spec, data),
    }

    Value::Object(opt)
}

// ---------------------------------------------------------------------------
// Value extraction helpers
// ---------------------------------------------------------------------------

// Borrow strings in the per-row lookup. Other cells use the same display
// labels as the axis and legend keys.
fn label_slot(positions: &HashMap<&str, usize>, value: &Value) -> Option<usize> {
    match value.as_str() {
        Some(label) => positions.get(label),
        None => positions.get(value_as_label(value).as_str()),
    }
    .copied()
}

fn value_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn col_is_numeric(data: &DataTable, idx: usize) -> bool {
    let mut saw_non_null = false;
    for row in &data.rows {
        if let Some(v) = row.get(idx) {
            if !v.is_null() {
                saw_non_null = true;
                if !value_as_f64(v).is_some_and(f64::is_finite) {
                    return false;
                }
            }
        }
    }
    saw_non_null
}

fn continuous_color(spec: &ChartSpec, data: &DataTable, idx: usize) -> bool {
    match spec.color_scale.kind {
        ColorScaleType::Categorical => false,
        ColorScaleType::Auto => {
            spec.encodings.color.as_ref().and_then(|e| e.sort) != Some(SortOrder::Data)
                && col_looks_numeric(data, idx)
        }
        _ => col_is_numeric(data, idx),
    }
}

fn grid_config(has_title: bool, has_legend: bool, has_data_zoom: bool) -> Value {
    json!({
        "left": "6%",
        "right": "5%",
        "top": if has_title && has_legend { 84 } else if has_title || has_legend { 60 } else { 36 },
        "bottom": if has_data_zoom { 68 } else { 44 },
        "containLabel": true
    })
}

fn maybe_data_zoom(opt: &mut Map<String, Value>, count: usize) -> bool {
    if count > DATA_ZOOM_THRESHOLD {
        opt.insert(
            "dataZoom".to_string(),
            json!([
                { "type": "inside", "start": 0, "end": 100 },
                { "type": "slider", "start": 0, "end": 100, "height": 20, "bottom": 12 }
            ]),
        );
        true
    } else {
        false
    }
}

fn tooltip_config(spec: &ChartSpec, trigger: &str) -> Value {
    let mut tip = json!({
        "trigger": trigger,
        "confine": true
    });
    if !spec.encodings.tooltip.is_empty() {
        let fields: Vec<&str> = spec
            .encodings
            .tooltip
            .iter()
            .map(|e| e.display_title())
            .collect();
        if let Some(obj) = tip.as_object_mut() {
            obj.insert("extraFields".to_string(), json!(fields));
        }
    }
    tip
}

// ---------------------------------------------------------------------------
// Bar / Line / Area
// ---------------------------------------------------------------------------

fn populate_bar_line_area(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
    series_type: &str,
    is_area: bool,
) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let y_idx = spec
        .encodings
        .y
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));
    let color_idx = spec
        .encodings
        .color
        .as_ref()
        .and_then(|e| data.col_index(&e.field));
    let opacity_val = spec
        .encodings
        .opacity
        .as_ref()
        .and_then(|e| e.field.parse::<f64>().ok());

    let categories: Vec<String> = x_idx.map(|i| unique_labels(data, i)).unwrap_or_default();
    let has_zoom = maybe_data_zoom(opt, categories.len());

    let mut x_axis = json!({
        "type": "category",
        "data": categories,
        "boundaryGap": series_type == "bar"
    });
    if let Some(x_enc) = spec.encodings.x.as_ref() {
        x_axis["name"] = json!(x_enc.display_title());
    }

    let mut y_axis = json!({ "type": "value" });
    if let Some(y_enc) = spec.encodings.y.as_ref() {
        y_axis["name"] = json!(y_enc.display_title());
    }

    let mut series_list: Vec<Value> = Vec::new();
    let mut legend_names: Vec<String> = Vec::new();

    if let Some(c_idx) = color_idx.filter(|i| continuous_color(spec, data, *i)) {
        let (min, max) = numeric_bounds(data, c_idx);
        let vals = data
            .rows
            .iter()
            .map(|row| {
                json!([
                    x_idx
                        .and_then(|i| row.get(i))
                        .map(value_as_label)
                        .unwrap_or_default(),
                    y_idx.and_then(|i| row.get(i)),
                    row.get(c_idx)
                ])
            })
            .collect::<Vec<_>>();
        let mut series = make_cartesian_series(
            "",
            series_type,
            is_area,
            vals,
            categories.len(),
            opacity_val,
        );
        series["encode"] = json!({"x":0,"y":1});
        series_list.push(series);
        opt.insert("visualMap".into(),json!({"dimension":2,"min":min,"max":max,"right":8,"top":"middle","inRange":{"color":sequential_colors(spec)}}));
    } else if let Some(c_idx) = color_idx {
        legend_names = groups.labels(data, c_idx, spec.encodings.color.as_ref());
        let group_positions: HashMap<_, _> = legend_names
            .iter()
            .enumerate()
            .map(|(i, group)| (group.as_str(), i))
            .collect();
        let positions: HashMap<_, _> = categories
            .iter()
            .enumerate()
            .map(|(i, label)| (label.as_str(), i))
            .collect();
        let mut values = vec![vec![Value::Null; categories.len()]; legend_names.len()];
        if let (Some(xi), Some(yi)) = (x_idx, y_idx) {
            for row in &data.rows {
                if let (Some(group), Some(x)) = (row.get(c_idx), row.get(xi)) {
                    if let (Some(g), Some(pos)) = (
                        label_slot(&group_positions, group),
                        label_slot(&positions, x),
                    ) {
                        values[g][pos] = row.get(yi).cloned().unwrap_or(Value::Null);
                    }
                }
            }
        }
        for (group, values) in legend_names.iter().zip(values) {
            series_list.push(make_cartesian_series(
                group,
                series_type,
                is_area,
                values,
                categories.len(),
                opacity_val,
            ));
        }
    } else {
        let name = spec
            .encodings
            .y
            .as_ref()
            .map(|e| e.display_title().to_string())
            .unwrap_or_else(|| series_type.to_string());
        let mut vals = Vec::with_capacity(data.rows.len());
        for row in &data.rows {
            vals.push(
                y_idx
                    .and_then(|yi| row.get(yi))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        }
        series_list.push(make_cartesian_series(
            &name,
            series_type,
            is_area,
            vals,
            categories.len(),
            opacity_val,
        ));
    }

    let has_legend = legend_names.len() > 1;
    if has_legend {
        opt.insert(
            "legend".to_string(),
            json!({ "data": legend_names, "top": if spec.title.is_some() { 34 } else { 8 } }),
        );
    }

    opt.insert("tooltip".to_string(), tooltip_config(spec, "axis"));
    opt.insert(
        "grid".to_string(),
        grid_config(spec.title.is_some(), has_legend, has_zoom),
    );
    opt.insert("xAxis".to_string(), x_axis);
    opt.insert("yAxis".to_string(), y_axis);
    opt.insert("series".to_string(), Value::Array(series_list));
}

fn make_cartesian_series(
    name: &str,
    series_type: &str,
    is_area: bool,
    vals: Vec<Value>,
    point_count: usize,
    opacity: Option<f64>,
) -> Value {
    let mut s = Map::new();
    s.insert("name".to_string(), json!(name));
    s.insert("type".to_string(), json!(series_type));
    s.insert("data".to_string(), Value::Array(vals));

    if series_type == "bar" {
        let mut item_style = json!({ "borderRadius": [4, 4, 0, 0] });
        if let Some(op) = opacity {
            item_style["opacity"] = json!(op);
        }
        s.insert("itemStyle".to_string(), item_style);
    } else {
        s.insert("showSymbol".to_string(), json!(point_count <= 24));
        if is_area {
            s.insert("areaStyle".to_string(), json!({ "opacity": 0.25 }));
        }
        if let Some(op) = opacity {
            s.insert("itemStyle".to_string(), json!({ "opacity": op }));
        }
    }
    Value::Object(s)
}

// ---------------------------------------------------------------------------
// Scatter / Bubble
// ---------------------------------------------------------------------------

fn populate_scatter(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
    is_bubble: bool,
) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let y_idx = spec
        .encodings
        .y
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));
    let size_idx = spec
        .encodings
        .size
        .as_ref()
        .and_then(|e| data.col_index(&e.field));
    let color_idx = spec
        .encodings
        .color
        .as_ref()
        .and_then(|e| data.col_index(&e.field));
    let shape_idx = spec
        .encodings
        .shape
        .as_ref()
        .and_then(|e| data.col_index(&e.field));
    let opacity_idx = spec
        .encodings
        .opacity
        .as_ref()
        .and_then(|e| data.col_index(&e.field));

    let x_numeric = x_idx.is_none_or(|i| col_is_numeric(data, i) || data.is_empty());
    let mut x_axis = json!({ "type": if x_numeric { "value" } else { "category" }, "scale": true });
    if let Some(x_enc) = spec.encodings.x.as_ref() {
        x_axis["name"] = json!(x_enc.display_title());
    }
    if let Some(x) = x_idx.filter(|_| !x_numeric) {
        x_axis["data"] = json!(unique_labels(data, x));
    }

    let mut y_axis = json!({ "type": "value", "scale": true });
    if let Some(y_enc) = spec.encodings.y.as_ref() {
        y_axis["name"] = json!(y_enc.display_title());
    }

    let color_is_continuous = color_idx.is_some_and(|i| continuous_color(spec, data, i));
    let mut visual_maps: Vec<Value> = Vec::new();

    // Dimension layout per point: [x, y, (size?), (color_num?), (opacity_num?)]
    let size_dim = size_idx.map(|_| 2usize);
    let mut next_dim = if size_dim.is_some() { 3usize } else { 2usize };
    let color_dim = if color_is_continuous {
        let d = next_dim;
        next_dim += 1;
        Some(d)
    } else {
        None
    };
    let opacity_dim = if opacity_idx.is_some_and(|i| col_is_numeric(data, i)) {
        let d = next_dim;
        Some(d)
    } else {
        None
    };

    if let (Some(si), Some(dim)) = (size_idx, size_dim) {
        let (min_v, max_v) = numeric_bounds(data, si);
        visual_maps.push(json!({
            "type": "continuous",
            "dimension": dim,
            "min": min_v,
            "max": max_v,
            "show": true,
            "text": [format!("{}: {max_v}", spec.encodings.size.as_ref().map(|e| e.display_title()).unwrap_or("Size")), format!("{}: {min_v}", spec.encodings.size.as_ref().map(|e| e.display_title()).unwrap_or("Size"))],
            "inRange": { "symbolSize": if is_bubble { [10, 52] } else { [6, 28] } }
        }));
    }
    if let (Some(ci), Some(dim)) = (color_idx, color_dim) {
        let (min_v, max_v) = numeric_bounds(data, ci);
        visual_maps.push(json!({
            "type": "continuous",
            "dimension": dim,
            "min": min_v,
            "max": max_v,
            "calculable": true,
            "right": 10,
            "top": "middle",
            "inRange": { "color": sequential_colors(spec) }
        }));
    }
    if let (Some(oi), Some(dim)) = (opacity_idx, opacity_dim) {
        let (min_v, max_v) = numeric_bounds(data, oi);
        visual_maps.push(json!({
            "type": "continuous",
            "dimension": dim,
            "min": min_v,
            "max": max_v,
            "show": false,
            "inRange": { "colorAlpha": [0.25, 0.95] }
        }));
    }

    let symbol_for =
        |label: &str| SHAPES[groups.shape_slots.get(label).copied().unwrap_or(0) % SHAPES.len()];
    let make_point = |row: &[Value]| -> Value {
        let mut pt = Vec::with_capacity(5);
        pt.push(
            x_idx
                .and_then(|i| row.get(i))
                .cloned()
                .unwrap_or(Value::Null),
        );
        pt.push(
            y_idx
                .and_then(|i| row.get(i))
                .cloned()
                .unwrap_or(Value::Null),
        );
        if let Some(si) = size_idx {
            pt.push(row.get(si).cloned().unwrap_or(json!(1)));
        }
        if color_is_continuous {
            if let Some(ci) = color_idx {
                pt.push(row.get(ci).cloned().unwrap_or(json!(0)));
            }
        }
        if opacity_dim.is_some() {
            if let Some(oi) = opacity_idx {
                pt.push(row.get(oi).cloned().unwrap_or(json!(1)));
            }
        }
        if let Some(si) = shape_idx {
            let label = row.get(si).map(value_as_label).unwrap_or_default();
            let symbol = symbol_for(&label);
            json!({"value":pt,"symbol":symbol})
        } else {
            Value::Array(pt)
        }
    };

    let mut series_list: Vec<Value> = Vec::new();
    let mut legend_names: Vec<String> = Vec::new();
    let large = shape_idx.is_none()
        && size_idx.is_none()
        && opacity_idx.is_none()
        && !color_is_continuous
        && data.len() > LARGE_SCATTER_THRESHOLD;

    // Partition once instead of scanning and allocating a label for
    // every point for every series. Preserve the global legend order.
    let color_group = color_idx.filter(|_| !color_is_continuous);
    let grouping = color_group.or(shape_idx);
    if let Some(column) = grouping {
        let encoding = if color_group.is_some() {
            spec.encodings.color.as_ref()
        } else {
            spec.encodings.shape.as_ref()
        };
        legend_names = groups.labels(data, column, encoding);
    }
    let positions: HashMap<_, _> = legend_names
        .iter()
        .enumerate()
        .map(|(slot, label)| (label.as_str(), slot))
        .collect();
    let mut buckets = vec![
        Vec::new();
        if grouping.is_some() {
            legend_names.len()
        } else {
            1
        }
    ];
    for row in &data.rows {
        let slot = if let Some(column) = grouping {
            let Some(value) = row.get(column) else {
                continue;
            };
            let Some(slot) = label_slot(&positions, value) else {
                continue;
            };
            slot
        } else {
            0
        };
        buckets[slot].push(make_point(row));
    }
    for (slot, points) in buckets.into_iter().enumerate() {
        let name = legend_names
            .get(slot)
            .map(String::as_str)
            .unwrap_or_else(|| {
                spec.encodings
                    .y
                    .as_ref()
                    .map(|e| e.display_title())
                    .unwrap_or(if is_bubble { "Bubble" } else { "Scatter" })
            });
        let mut series = json!({
            "name": name,
            "type": "scatter",
            "large": large,
            "progressive": 5000,
            "progressiveThreshold": 10000,
            "itemStyle": { "opacity": if is_bubble { 0.78 } else { 0.85 } },
        });
        if grouping.is_some() {
            let symbol = match (color_group, shape_idx) {
                (None, Some(_)) => symbol_for(name),
                // A colour series can contain several shapes. Only its points
                // encode shape, so the series symbol must not depend on the panel.
                _ => "circle",
            };
            series["symbol"] = json!(symbol);
        }
        series["data"] = Value::Array(points);
        series_list.push(series);
    }

    let has_legend = legend_names.len() > 1;
    if has_legend {
        opt.insert(
            "legend".to_string(),
            json!({ "data": legend_names, "top": if spec.title.is_some() { 34 } else { 8 } }),
        );
    }
    if !visual_maps.is_empty() {
        opt.insert("visualMap".to_string(), Value::Array(visual_maps));
    }

    let has_zoom = maybe_data_zoom(opt, data.len());
    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert(
        "grid".to_string(),
        grid_config(spec.title.is_some(), has_legend, has_zoom),
    );
    opt.insert("xAxis".to_string(), x_axis);
    opt.insert("yAxis".to_string(), y_axis);
    opt.insert("series".to_string(), Value::Array(series_list));
}

fn numeric_bounds(data: &DataTable, col_idx: usize) -> (f64, f64) {
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for row in &data.rows {
        if let Some(v) = row.get(col_idx).and_then(value_as_f64) {
            if v < min_v {
                min_v = v;
            }
            if v > max_v {
                max_v = v;
            }
        }
    }
    if !min_v.is_finite() || !max_v.is_finite() {
        (0.0, 1.0)
    } else if (max_v - min_v).abs() < f64::EPSILON {
        (min_v, min_v + 1.0)
    } else {
        (min_v, max_v)
    }
}

// ---------------------------------------------------------------------------
// Pie / Donut
// ---------------------------------------------------------------------------

fn populate_pie(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable, is_donut: bool) {
    let name_idx = spec
        .encodings
        .color
        .as_ref()
        .or(spec.encodings.x.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let val_idx = spec
        .encodings
        .y
        .as_ref()
        .or(spec.encodings.size.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));

    let items: Vec<Value> = data
        .rows
        .iter()
        .map(|row| {
            let name = name_idx
                .and_then(|i| row.get(i))
                .map(value_as_label)
                .unwrap_or_default();
            let val = val_idx
                .and_then(|i| row.get(i))
                .cloned()
                .unwrap_or(json!(0));
            json!({ "name": name, "value": val })
        })
        .collect();

    let radius = if is_donut {
        json!(["42%", "70%"])
    } else {
        json!("65%")
    };

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert(
        "legend".to_string(),
        json!({ "orient": "horizontal", "bottom": 8 }),
    );
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.title.as_deref().unwrap_or(if is_donut { "Donut" } else { "Pie" }),
            "type": "pie",
            "radius": radius,
            "center": ["50%", "48%"],
            "itemStyle": { "borderRadius": 6, "borderWidth": 2 },
            "data": items
        }]),
    );
}

// ---------------------------------------------------------------------------
// Heatmap
// ---------------------------------------------------------------------------

fn populate_heatmap(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let y_idx = spec
        .encodings
        .y
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));
    let v_idx = spec
        .encodings
        .color
        .as_ref()
        .or(spec.encodings.size.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 2).then_some(2));

    // Explicit axis sorts (Asc, Desc, Data) apply to each axis independently;
    // without one, labels keep their first appearance in the canonical rows.
    let xs = x_idx
        .map(|i| groups.labels(data, i, spec.encodings.x.as_ref()))
        .unwrap_or_default();
    let ys = y_idx
        .map(|i| groups.labels(data, i, spec.encodings.y.as_ref()))
        .unwrap_or_default();

    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    let mut cells: Vec<Value> = Vec::with_capacity(data.rows.len());

    if let (Some(xi), Some(yi), Some(vi)) = (x_idx, y_idx, v_idx) {
        for row in &data.rows {
            if let (Some(xv), Some(yv), Some(vv)) = (row.get(xi), row.get(yi), row.get(vi)) {
                let xl = value_as_label(xv);
                let yl = value_as_label(yv);
                if let (Some(xp), Some(yp)) = (
                    xs.iter().position(|x| x == &xl),
                    ys.iter().position(|y| y == &yl),
                ) {
                    if let Some(num) = value_as_f64(vv) {
                        min_v = min_v.min(num);
                        max_v = max_v.max(num);
                    }
                    cells.push(json!([xp, yp, vv]));
                }
            }
        }
    }

    if !min_v.is_finite() {
        min_v = 0.0;
        max_v = 1.0;
    }

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert(
        "grid".to_string(),
        grid_config(spec.title.is_some(), false, true),
    );
    opt.insert(
        "xAxis".to_string(),
        json!({
            "type": "category",
            "data": xs,
            "splitArea": { "show": true },
            "name": spec.encodings.x.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("")
        }),
    );
    opt.insert(
        "yAxis".to_string(),
        json!({
            "type": "category",
            "data": ys,
            "splitArea": { "show": true },
            "name": spec.encodings.y.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("")
        }),
    );
    opt.insert(
        "visualMap".to_string(),
        json!({
            "min": min_v,
            "max": max_v,
            "calculable": true,
            "orient": "horizontal",
            "left": "center",
            "bottom": 8
        }),
    );
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.encodings.color.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("Value"),
            "type": "heatmap",
            "data": cells,
            "emphasis": { "itemStyle": { "shadowBlur": 10, "shadowColor": "rgba(0, 0, 0, 0.35)" } }
        }]),
    );
}

// ---------------------------------------------------------------------------
// Histogram
// ---------------------------------------------------------------------------

fn populate_histogram(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let y_idx = spec
        .encodings
        .y
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| data.col_index("count"));

    let (bins, counts): (Vec<String>, Vec<Value>) = if let (Some(xi), Some(yi)) = (x_idx, y_idx) {
        // Pre-aggregated histogram from DuckDB SQL
        let mut b = Vec::with_capacity(data.rows.len());
        let mut c = Vec::with_capacity(data.rows.len());
        for row in &data.rows {
            b.push(row.get(xi).map(value_as_label).unwrap_or_default());
            c.push(row.get(yi).cloned().unwrap_or(json!(0)));
        }
        (b, c)
    } else if let Some(xi) = x_idx {
        // Fallback: compute equi-width bins in Rust for raw data
        let vals: Vec<f64> = data
            .rows
            .iter()
            .filter_map(|r| r.get(xi).and_then(value_as_f64))
            .collect();
        let num_bins = spec
            .encodings
            .x
            .as_ref()
            .and_then(|e| e.bin.as_ref())
            .and_then(BinSpec::bin_count)
            .unwrap_or(BinSpec::DEFAULT_BINS) as usize;
        compute_rust_histogram(&vals, num_bins)
    } else {
        (Vec::new(), Vec::new())
    };

    let has_zoom = maybe_data_zoom(opt, bins.len());
    opt.insert("tooltip".to_string(), tooltip_config(spec, "axis"));
    opt.insert(
        "grid".to_string(),
        grid_config(spec.title.is_some(), false, has_zoom),
    );
    opt.insert(
        "xAxis".to_string(),
        json!({
            "type": "category",
            "data": bins,
            "name": spec.encodings.x.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("Bin")
        }),
    );
    opt.insert(
        "yAxis".to_string(),
        json!({
            "type": "value",
            "name": spec.encodings.y.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("Count")
        }),
    );
    opt.insert(
        "series".to_string(),
        json!([{
            "name": "Count",
            "type": "bar",
            "barCategoryGap": "2%",
            "itemStyle": { "borderRadius": [2, 2, 0, 0] },
            "data": counts
        }]),
    );
}

fn compute_rust_histogram(vals: &[f64], num_bins: usize) -> (Vec<String>, Vec<Value>) {
    if vals.is_empty() || num_bins == 0 {
        return (Vec::new(), Vec::new());
    }
    let min_v = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max_v = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if (max_v - min_v).abs() < f64::EPSILON {
        return (vec![format!("{min_v:.2}")], vec![json!(vals.len())]);
    }
    let width = (max_v - min_v) / (num_bins as f64);
    let mut counts = vec![0u64; num_bins];
    for &v in vals {
        let idx = (((v - min_v) / width).floor() as usize).min(num_bins - 1);
        counts[idx] += 1;
    }
    let labels = (0..num_bins)
        .map(|i| {
            let lo = min_v + (i as f64) * width;
            let hi = lo + width;
            format!("{lo:.1}–{hi:.1}")
        })
        .collect();
    let count_vals = counts.into_iter().map(|c| json!(c)).collect();
    (labels, count_vals)
}

// ---------------------------------------------------------------------------
// Boxplot
// ---------------------------------------------------------------------------

fn populate_boxplot(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let y_idx = spec
        .encodings
        .y
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));

    let categories = x_idx.map(|i| unique_labels(data, i)).unwrap_or_default();
    let mut box_data: Vec<Value> = Vec::with_capacity(categories.len());

    if let (Some(xi), Some(yi)) = (x_idx, y_idx) {
        for cat in &categories {
            let mut vals: Vec<f64> = data
                .rows
                .iter()
                .filter(|r| r.get(xi).map(value_as_label).as_deref() == Some(cat.as_str()))
                .filter_map(|r| r.get(yi).and_then(value_as_f64))
                .collect();
            vals.sort_by(f64::total_cmp);
            if vals.is_empty() {
                box_data.push(json!([0, 0, 0, 0, 0]));
            } else {
                let min_v = vals[0];
                let max_v = vals[vals.len() - 1];
                let q1 = percentile(&vals, 0.25);
                let med = percentile(&vals, 0.50);
                let q3 = percentile(&vals, 0.75);
                box_data.push(json!([min_v, q1, med, q3, max_v]));
            }
        }
    }

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert(
        "grid".to_string(),
        grid_config(spec.title.is_some(), false, false),
    );
    opt.insert(
        "xAxis".to_string(),
        json!({
            "type": "category",
            "data": categories,
            "name": spec.encodings.x.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("")
        }),
    );
    opt.insert(
        "yAxis".to_string(),
        json!({
            "type": "value",
            "name": spec.encodings.y.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("")
        }),
    );
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.title.as_deref().unwrap_or("Boxplot"),
            "type": "boxplot",
            "data": box_data
        }]),
    );
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = p * ((sorted.len() - 1) as f64);
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let frac = idx - (lo as f64);
        sorted[lo] + frac * (sorted[hi] - sorted[lo])
    }
}

// ---------------------------------------------------------------------------
// Treemap
// ---------------------------------------------------------------------------

fn populate_treemap(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let parent_idx = spec
        .encodings
        .color
        .as_ref()
        .and_then(|e| data.col_index(&e.field));
    let name_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let val_idx = spec
        .encodings
        .size
        .as_ref()
        .or(spec.encodings.y.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));

    let nodes: Vec<Value> = if let (Some(pi), Some(ni), Some(vi)) = (parent_idx, name_idx, val_idx)
    {
        let parents = groups.labels(data, pi, spec.encodings.color.as_ref());
        parents
            .into_iter()
            .map(|p| {
                let children: Vec<Value> = data
                    .rows
                    .iter()
                    .filter(|r| r.get(pi).map(value_as_label).as_deref() == Some(p.as_str()))
                    .map(|r| {
                        json!({
                            "name": r.get(ni).map(value_as_label).unwrap_or_default(),
                            "value": r.get(vi).cloned().unwrap_or(json!(0))
                        })
                    })
                    .collect();
                json!({ "name": p, "children": children })
            })
            .collect()
    } else {
        data.rows
            .iter()
            .map(|r| {
                json!({
                    "name": name_idx.and_then(|i| r.get(i)).map(value_as_label).unwrap_or_default(),
                    "value": val_idx.and_then(|i| r.get(i)).cloned().unwrap_or(json!(0))
                })
            })
            .collect()
    };

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.title.as_deref().unwrap_or("Treemap"),
            "type": "treemap",
            "roam": false,
            "data": nodes
        }]),
    );
}

// ---------------------------------------------------------------------------
// Sankey
// ---------------------------------------------------------------------------

fn populate_sankey(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let src_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| data.col_index_ignore_case("source"))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let tgt_idx = spec
        .encodings
        .y
        .as_ref()
        .or(spec.encodings.color.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| data.col_index_ignore_case("target"))
        .or_else(|| (data.columns.len() > 1).then_some(1));
    let val_idx = spec
        .encodings
        .size
        .as_ref()
        .or(spec.encodings.z.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| data.col_index_ignore_case("value"))
        .or_else(|| (data.columns.len() > 2).then_some(2));

    let mut node_set: BTreeSet<String> = BTreeSet::new();
    let mut links: Vec<Value> = Vec::with_capacity(data.rows.len());

    if let (Some(si), Some(ti), Some(vi)) = (src_idx, tgt_idx, val_idx) {
        for row in &data.rows {
            if let (Some(sv), Some(tv), Some(vv)) = (row.get(si), row.get(ti), row.get(vi)) {
                let s = value_as_label(sv);
                let t = value_as_label(tv);
                node_set.insert(s.clone());
                node_set.insert(t.clone());
                links.push(json!({ "source": s, "target": t, "value": vv }));
            }
        }
    }

    let nodes: Vec<Value> = node_set.into_iter().map(|n| json!({ "name": n })).collect();

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert(
        "series".to_string(),
        json!([{
            "type": "sankey",
            "emphasis": { "focus": "adjacency" },
            "data": nodes,
            "links": links
        }]),
    );
}

// ---------------------------------------------------------------------------
// Radar
// ---------------------------------------------------------------------------

fn populate_radar(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let y_idx = spec
        .encodings
        .y
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));
    let color_idx = spec
        .encodings
        .color
        .as_ref()
        .and_then(|e| data.col_index(&e.field));

    let dims = x_idx.map(|i| unique_labels(data, i)).unwrap_or_default();
    let mut max_per_dim = vec![1.0f64; dims.len()];

    if let (Some(xi), Some(yi)) = (x_idx, y_idx) {
        for row in &data.rows {
            if let (Some(xv), Some(yv)) = (row.get(xi), row.get(yi).and_then(value_as_f64)) {
                let label = value_as_label(xv);
                if let Some(pos) = dims.iter().position(|d| d == &label) {
                    if yv > max_per_dim[pos] {
                        max_per_dim[pos] = yv;
                    }
                }
            }
        }
    }

    let indicators: Vec<Value> = dims
        .iter()
        .zip(&max_per_dim)
        .map(|(name, &m)| json!({ "name": name, "max": (m * 1.1).ceil() }))
        .collect();

    let mut series_data: Vec<Value> = Vec::new();
    let mut legend_names: Vec<String> = Vec::new();

    if let (Some(ci), Some(xi), Some(yi)) = (color_idx, x_idx, y_idx) {
        let groups = groups.labels(data, ci, spec.encodings.color.as_ref());
        for grp in groups {
            legend_names.push(grp.clone());
            let mut vals = vec![0.0f64; dims.len()];
            for row in &data.rows {
                if row.get(ci).map(value_as_label).as_deref() == Some(grp.as_str()) {
                    if let (Some(xv), Some(yv)) = (row.get(xi), row.get(yi).and_then(value_as_f64))
                    {
                        let label = value_as_label(xv);
                        if let Some(pos) = dims.iter().position(|d| d == &label) {
                            vals[pos] = yv;
                        }
                    }
                }
            }
            series_data.push(json!({ "name": grp, "value": vals }));
        }
    } else if let (Some(xi), Some(yi)) = (x_idx, y_idx) {
        let mut vals = vec![0.0f64; dims.len()];
        for row in &data.rows {
            if let (Some(xv), Some(yv)) = (row.get(xi), row.get(yi).and_then(value_as_f64)) {
                let label = value_as_label(xv);
                if let Some(pos) = dims.iter().position(|d| d == &label) {
                    vals[pos] = yv;
                }
            }
        }
        let name = spec
            .encodings
            .y
            .as_ref()
            .map(crate::spec::Encoding::display_title)
            .unwrap_or("Series");
        legend_names.push(name.to_string());
        series_data.push(json!({ "name": name, "value": vals }));
    }

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    if !legend_names.is_empty() {
        opt.insert(
            "legend".to_string(),
            json!({ "data": legend_names, "bottom": 8 }),
        );
    }
    opt.insert("radar".to_string(), json!({ "indicator": indicators }));
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.title.as_deref().unwrap_or("Radar"),
            "type": "radar",
            "data": series_data
        }]),
    );
}

// ---------------------------------------------------------------------------
// Funnel
// ---------------------------------------------------------------------------

fn populate_funnel(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let name_idx = spec
        .encodings
        .x
        .as_ref()
        .or(spec.encodings.color.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let val_idx = spec
        .encodings
        .y
        .as_ref()
        .or(spec.encodings.size.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));

    let items: Vec<Value> = data
        .rows
        .iter()
        .map(|row| {
            json!({
                "name": name_idx.and_then(|i| row.get(i)).map(value_as_label).unwrap_or_default(),
                "value": val_idx.and_then(|i| row.get(i)).cloned().unwrap_or(json!(0))
            })
        })
        .collect();

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert("legend".to_string(), json!({ "bottom": 8 }));
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.title.as_deref().unwrap_or("Funnel"),
            "type": "funnel",
            "left": "12%",
            "width": "76%",
            "sort": "descending",
            "gap": 2,
            "data": items
        }]),
    );
}

// ---------------------------------------------------------------------------
// Gauge
// ---------------------------------------------------------------------------

fn populate_gauge(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let val_idx = spec
        .encodings
        .y
        .as_ref()
        .or(spec.encodings.x.as_ref())
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let name_idx = spec
        .encodings
        .color
        .as_ref()
        .and_then(|e| data.col_index(&e.field));

    let value = data
        .rows
        .first()
        .and_then(|r| val_idx.and_then(|i| r.get(i)))
        .cloned()
        .unwrap_or(json!(0));
    let label = data
        .rows
        .first()
        .and_then(|r| name_idx.and_then(|i| r.get(i)))
        .map(value_as_label)
        .or_else(|| {
            spec.encodings
                .y
                .as_ref()
                .map(|e| e.display_title().to_string())
        })
        .unwrap_or_else(|| "Value".to_string());

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.title.as_deref().unwrap_or("Gauge"),
            "type": "gauge",
            "progress": { "show": true },
            "detail": { "valueAnimation": true },
            "data": [{ "value": value, "name": label }]
        }]),
    );
}

// ---------------------------------------------------------------------------
// Candlestick
// ---------------------------------------------------------------------------

fn populate_candlestick(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));

    let open_idx = data
        .col_index_ignore_case("open")
        .or_else(|| (data.columns.len() > 1).then_some(1));
    let close_idx = data
        .col_index_ignore_case("close")
        .or_else(|| (data.columns.len() > 2).then_some(2));
    let low_idx = data
        .col_index_ignore_case("low")
        .or_else(|| (data.columns.len() > 3).then_some(3));
    let high_idx = data
        .col_index_ignore_case("high")
        .or_else(|| (data.columns.len() > 4).then_some(4));

    let mut dates = Vec::with_capacity(data.rows.len());
    let mut ohlc = Vec::with_capacity(data.rows.len());

    for row in &data.rows {
        dates.push(
            x_idx
                .and_then(|i| row.get(i))
                .map(value_as_label)
                .unwrap_or_default(),
        );
        // ECharts candlestick order: [open, close, lowest, highest]
        let o = open_idx
            .and_then(|i| row.get(i))
            .cloned()
            .unwrap_or(json!(0));
        let c = close_idx
            .and_then(|i| row.get(i))
            .cloned()
            .unwrap_or(json!(0));
        let l = low_idx
            .and_then(|i| row.get(i))
            .cloned()
            .unwrap_or(json!(0));
        let h = high_idx
            .and_then(|i| row.get(i))
            .cloned()
            .unwrap_or(json!(0));
        ohlc.push(json!([o, c, l, h]));
    }

    let has_zoom = maybe_data_zoom(opt, dates.len());
    opt.insert("tooltip".to_string(), tooltip_config(spec, "axis"));
    opt.insert(
        "grid".to_string(),
        grid_config(spec.title.is_some(), false, has_zoom),
    );
    opt.insert(
        "xAxis".to_string(),
        json!({
            "type": "category",
            "data": dates,
            "name": spec.encodings.x.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("")
        }),
    );
    opt.insert(
        "yAxis".to_string(),
        json!({ "type": "value", "scale": true }),
    );
    opt.insert(
        "series".to_string(),
        json!([{
            "name": spec.title.as_deref().unwrap_or("Candlestick"),
            "type": "candlestick",
            "data": ohlc
        }]),
    );
}

// ---------------------------------------------------------------------------
// Scatter3d (echarts-gl)
// ---------------------------------------------------------------------------

fn populate_scatter3d(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let x_idx = spec
        .encodings
        .x
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (!data.columns.is_empty()).then_some(0));
    let y_idx = spec
        .encodings
        .y
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 1).then_some(1));
    let z_idx = spec
        .encodings
        .z
        .as_ref()
        .and_then(|e| data.col_index(&e.field))
        .or_else(|| (data.columns.len() > 2).then_some(2));
    let color_idx = spec
        .encodings
        .color
        .as_ref()
        .and_then(|e| data.col_index(&e.field));

    let make_pt = |row: &[Value]| -> Value {
        json!([
            x_idx.and_then(|i| row.get(i)).cloned().unwrap_or(json!(0)),
            y_idx.and_then(|i| row.get(i)).cloned().unwrap_or(json!(0)),
            z_idx.and_then(|i| row.get(i)).cloned().unwrap_or(json!(0))
        ])
    };

    let mut series_list: Vec<Value> = Vec::new();
    let mut legend_names: Vec<String> = Vec::new();

    if let Some(ci) = color_idx {
        if !continuous_color(spec, data, ci) {
            for grp in groups.labels(data, ci, spec.encodings.color.as_ref()) {
                legend_names.push(grp.clone());
                let pts: Vec<Value> = data
                    .rows
                    .iter()
                    .filter(|r| r.get(ci).map(value_as_label).as_deref() == Some(grp.as_str()))
                    .map(|r| make_pt(r))
                    .collect();
                series_list.push(json!({
                    "name": grp,
                    "type": "scatter3D",
                    "symbolSize": 8,
                    "data": pts
                }));
            }
        } else {
            let (min_v, max_v) = numeric_bounds(data, ci);
            let pts: Vec<Value> = data
                .rows
                .iter()
                .map(|r| {
                    json!([
                        x_idx.and_then(|i| r.get(i)).cloned().unwrap_or(json!(0)),
                        y_idx.and_then(|i| r.get(i)).cloned().unwrap_or(json!(0)),
                        z_idx.and_then(|i| r.get(i)).cloned().unwrap_or(json!(0)),
                        r.get(ci).cloned().unwrap_or(json!(0))
                    ])
                })
                .collect();
            opt.insert(
                "visualMap".to_string(),
                json!({
                    "dimension": 3,
                    "min": min_v,
                    "max": max_v,
                    "calculable": true,
                    "inRange": { "color": sequential_colors(spec) }
                }),
            );
            series_list.push(json!({
                "name": spec.title.as_deref().unwrap_or("3D Scatter"),
                "type": "scatter3D",
                "symbolSize": 8,
                "data": pts
            }));
        }
    } else {
        let pts: Vec<Value> = data.rows.iter().map(|r| make_pt(r)).collect();
        series_list.push(json!({
            "name": spec.title.as_deref().unwrap_or("3D Scatter"),
            "type": "scatter3D",
            "symbolSize": 8,
            "data": pts
        }));
    }

    if legend_names.len() > 1 {
        opt.insert("legend".to_string(), json!({ "data": legend_names }));
    }

    opt.insert("tooltip".to_string(), tooltip_config(spec, "item"));
    opt.insert("grid3D".to_string(), json!({}));
    let e = &spec.encodings;
    opt.insert(
        "xAxis3D".into(),
        axis3d(e.x.as_ref(), data, x_idx, "X", groups),
    );
    opt.insert(
        "yAxis3D".into(),
        axis3d(e.y.as_ref(), data, y_idx, "Y", groups),
    );
    opt.insert(
        "zAxis3D".into(),
        axis3d(e.z.as_ref(), data, z_idx, "Z", groups),
    );
    opt.insert("series".to_string(), Value::Array(series_list));
}

// ---------------------------------------------------------------------------
// Bar Race (realtimeSort)
// ---------------------------------------------------------------------------

fn col_looks_numeric(data: &DataTable, idx: usize) -> bool {
    let mut values = data
        .rows
        .iter()
        .filter_map(|r| r.get(idx))
        .filter(|v| !v.is_null());
    values.next().is_some_and(Value::is_number) && values.all(Value::is_number)
}

fn stable_palette_color<'a>(key: &str, palette: &'a [&'a str]) -> &'a str {
    if palette.is_empty() {
        return "#4f46e5";
    }
    let mut hash: u32 = 2_166_136_261;
    for b in key.as_bytes() {
        hash ^= u32::from(*b);
        hash = hash.wrapping_mul(16_777_619);
    }
    palette[(hash as usize) % palette.len()]
}

fn clean_race_value(v: &Value) -> Value {
    let Some(f) = value_as_f64(v) else {
        return json!(0);
    };
    if !f.is_finite() {
        return json!(0);
    }
    let scale = if f.abs() >= 100.0 {
        100.0
    } else if f.abs() >= 1.0 {
        1000.0
    } else {
        10000.0
    };
    let rounded = (f * scale).round() / scale;
    if (rounded - rounded.round()).abs() < 1e-9 && rounded.abs() < 1e15 {
        json!(rounded.round() as i64)
    } else {
        json!(rounded)
    }
}

fn populate_bar_race(opt: &mut Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let x_idx = spec.encodings.x.as_ref().and_then(|e| {
        data.col_index(if e.field.is_empty() || e.field == "*" {
            "count"
        } else {
            &e.field
        })
    });
    let y_idx = spec.encodings.y.as_ref().and_then(|e| {
        data.col_index(if e.field.is_empty() || e.field == "*" {
            "count"
        } else {
            &e.field
        })
    });
    let color_idx = spec
        .encodings
        .color
        .as_ref()
        .and_then(|e| data.col_index(&e.field));

    // Accept either (x=category, y=value) or (x=value, y=category): bar race always renders
    // categories on the vertical yAxis and numeric values horizontally along xAxis.
    let x_is_cat_y_is_val = match (x_idx, y_idx) {
        (Some(xi), Some(yi)) => !col_looks_numeric(data, xi) && col_looks_numeric(data, yi),
        _ => false,
    };

    let (cat_idx, val_idx, cat_title, val_title) = if x_is_cat_y_is_val {
        (
            x_idx,
            y_idx,
            spec.encodings
                .x
                .as_ref()
                .map(crate::spec::Encoding::display_title)
                .unwrap_or(""),
            spec.encodings
                .y
                .as_ref()
                .map(crate::spec::Encoding::display_title)
                .unwrap_or("Value"),
        )
    } else {
        (
            y_idx
                .or(color_idx)
                .or_else(|| (!data.columns.is_empty()).then_some(0)),
            x_idx.or_else(|| (data.columns.len() > 1).then_some(1)),
            spec.encodings
                .y
                .as_ref()
                .map(crate::spec::Encoding::display_title)
                .unwrap_or(""),
            spec.encodings
                .x
                .as_ref()
                .map(crate::spec::Encoding::display_title)
                .unwrap_or("Value"),
        )
    };

    let palette = categorical_palette(spec.palette.as_deref());
    let mut categories = Vec::with_capacity(data.rows.len());
    let mut values = Vec::with_capacity(data.rows.len());
    let mut rows: Vec<_> = data.rows.iter().collect();
    rows.sort_by(|a, b| {
        let value = |row: &&Vec<Value>| {
            val_idx
                .and_then(|i| row.get(i))
                .and_then(value_as_f64)
                .unwrap_or(0.0)
        };
        value(b).total_cmp(&value(a))
    });
    let use_color_group = color_idx.is_some_and(|ci| Some(ci) != cat_idx && Some(ci) != val_idx);
    for row in rows {
        let cat = cat_idx
            .and_then(|i| row.get(i))
            .map(value_as_label)
            .unwrap_or_default();
        let val = val_idx
            .and_then(|i| row.get(i))
            .map(clean_race_value)
            .unwrap_or(json!(0));
        categories.push(cat);
        if use_color_group {
            let color_key = color_idx
                .and_then(|ci| row.get(ci))
                .map(value_as_label)
                .unwrap_or_default();
            let bar_color = stable_palette_color(&color_key, palette);
            values.push(json!({
                "value": val,
                "itemStyle": {
                    "color": bar_color,
                    "borderRadius": [0, 4, 4, 0]
                }
            }));
        } else {
            values.push(val);
        }
    }

    opt.insert("tooltip".to_string(), tooltip_config(spec, "axis"));
    let mut grid = grid_config(spec.title.is_some(), false, false);
    grid["right"] = json!(64);
    opt.insert("grid".to_string(), grid);
    opt.insert(
        "xAxis".to_string(),
        json!({
            "type": "value",
            "max": "dataMax",
            "name": val_title,
            "nameLocation": "middle",
            "nameGap": 26
        }),
    );
    opt.insert(
        "yAxis".to_string(),
        json!({
            "type": "category",
            "data": categories,
            "inverse": true,
            "animationDuration": 300,
            "animationDurationUpdate": 300,
            "axisLabel": { "width": 130, "overflow": "truncate" },
            "name": cat_title,
            "nameLocation": "start",
            "nameGap": 12
        }),
    );
    let mut series_obj = json!({
        "name": val_title,
        "type": "bar",
        "realtimeSort": true,
        "label": {
            "show": true,
            "position": "right",
            "valueAnimation": true
        },
        "itemStyle": { "borderRadius": [0, 4, 4, 0] },
        "data": values
    });
    if !use_color_group {
        series_obj["colorBy"] = json!("data");
    }
    opt.insert("series".to_string(), json!([series_obj]));
    opt.insert("animationDuration".to_string(), json!(0));
    opt.insert("animationDurationUpdate".to_string(), json!(600));
    opt.insert("animationEasing".to_string(), json!("linear"));
    opt.insert("animationEasingUpdate".to_string(), json!("linear"));
}

// ---------------------------------------------------------------------------
// Time / Animation (ECharts timeline + options[])
// ---------------------------------------------------------------------------

fn build_timeline_option(
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
    time_idx: usize,
    sort: Option<SortOrder>,
) -> Value {
    let time = crate::spec::Encoding::new(&data.columns[time_idx])
        .with_sort(sort.unwrap_or(SortOrder::Asc));
    let frames = groups.labels(data, time_idx, Some(&time));

    // Build a stripped spec without `time` so each frame compiles cleanly.
    let mut frame_spec = spec.clone();
    frame_spec.encodings.time = None;
    // A frame sees only its own rows: decide the colour split on the full table.
    let (color, continuous) = split_series_color(spec, data, &mut frame_spec);

    let mut frame_options: Vec<Value> = Vec::with_capacity(frames.len());
    let mut base_option = Map::new();

    for (idx, frame) in frames.iter().enumerate() {
        let frame_rows: Vec<Vec<Value>> = data
            .rows
            .iter()
            .filter(|r| r.get(time_idx).map(value_as_label).as_deref() == Some(frame.as_str()))
            .cloned()
            .collect();
        let frame_table = DataTable::new(data.columns.clone(), frame_rows);
        let single = build_single_option(&frame_spec, &frame_table, groups);

        if idx == 0 {
            if let Value::Object(obj) = &single {
                for (k, v) in obj {
                    base_option.insert(k.clone(), v.clone());
                }
            }
        }

        let mut per_frame = Map::new();
        let subtext = match &spec.subtitle {
            Some(sub) => format!("{sub} — {frame}"),
            None => frame.clone(),
        };
        if idx == 0 {
            base_option.entry("title").or_insert_with(|| json!({}))["subtext"] = json!(subtext);
        }
        per_frame.insert("title".to_string(), json!({ "subtext": subtext }));

        if let Some(series) = single.get("series") {
            per_frame.insert("series".to_string(), series.clone());
        }
        if spec.mark == Mark::BarRace {
            if let Some(y_axis) = single.get("yAxis") {
                per_frame.insert("yAxis".to_string(), y_axis.clone());
            }
        } else if let Some(x_axis) = single.get("xAxis") {
            per_frame.insert("xAxis".to_string(), x_axis.clone());
        }
        frame_options.push(Value::Object(per_frame));
    }

    if frames.is_empty() {
        if let Value::Object(obj) = build_single_option(&frame_spec, data, groups) {
            base_option = obj;
        }
    }

    // Groups keep one palette slot and one legend entry across all frames.
    let frame_series = base_option
        .get_mut("series")
        .into_iter()
        .chain(frame_options.iter_mut().filter_map(|o| o.get_mut("series")))
        .filter_map(Value::as_array_mut)
        .flatten();
    let legend_names = global_series_legend(spec, data, groups, color, continuous, frame_series);
    if !legend_names.is_empty() {
        let top = if spec.title.is_some() { 34 } else { 8 };
        let legend = base_option
            .entry("legend")
            .or_insert_with(|| json!({ "top": top }));
        legend["data"] = json!(legend_names);
    }

    // Remove bottom dataZoom slider on animated timeline charts (it collides with timeline
    // scrubber and source notes); keep inside mouse-wheel zoom if present.
    if let Some(dz) = base_option
        .get_mut("dataZoom")
        .and_then(Value::as_array_mut)
    {
        dz.retain(|z| z.get("type").and_then(Value::as_str) != Some("slider"));
    }

    let has_note = spec.source_note.is_some();
    let timeline_bottom = if has_note { 24 } else { 8 };
    base_option.insert(
        "timeline".to_string(),
        json!({
            "axisType": "category",
            "autoPlay": true,
            "playInterval": 1000,
            "loop": true,
            "bottom": timeline_bottom,
            "data": frames,
            "controlStyle": {
                "showPlayBtn": true,
                "showPrevBtn": true,
                "showNextBtn": true
            }
        }),
    );

    // Lift any horizontal size visualMap cleanly above the timeline bar so they never overlap.
    let mut has_size_vm = false;
    if let Some(vm_val) = base_option.get_mut("visualMap") {
        let vm_bottom = timeline_bottom + 46;
        let mut lift = |vm: &mut Value| {
            if vm["inRange"]["symbolSize"].is_array() {
                vm["bottom"] = json!(vm_bottom);
                has_size_vm = true;
            }
        };
        if let Some(arr) = vm_val.as_array_mut() {
            for vm in arr {
                lift(vm);
            }
        } else {
            lift(vm_val);
        }
    }

    // Ensure grid leaves room for source note, timeline bar, and any size visualMap at the bottom.
    if let Some(grid) = base_option.get_mut("grid").and_then(Value::as_object_mut) {
        let needed_bottom = if has_size_vm {
            timeline_bottom + 108
        } else if has_note {
            100
        } else {
            84
        };
        grid.insert("bottom".to_string(), json!(needed_bottom));
    }

    json!({
        "baseOption": Value::Object(base_option),
        "options": frame_options
    })
}

// ---------------------------------------------------------------------------
// Series colour shared across panels and frames
// ---------------------------------------------------------------------------

/// Resolves the colour split on the full table before it is partitioned into
/// panels or frames. Only these cartesian marks split their series by colour.
/// A numeric subset of a categorical column must still render as named
/// groups, so a non-continuous colour is pinned categorical on `part_spec`.
fn split_series_color<'a>(
    spec: &'a ChartSpec,
    data: &DataTable,
    part_spec: &mut ChartSpec,
) -> (Option<(&'a crate::spec::Encoding, usize)>, bool) {
    let color = spec
        .encodings
        .color
        .as_ref()
        .filter(|_| {
            matches!(
                spec.mark,
                Mark::Bar | Mark::Line | Mark::Area | Mark::Scatter | Mark::Bubble
            )
        })
        .and_then(|enc| data.col_index(&enc.field).map(|i| (enc, i)));
    let continuous = color.is_some_and(|(_, i)| continuous_color(spec, data, i));
    if color.is_some() && !continuous {
        part_spec.color_scale.kind = ColorScaleType::Categorical;
    }
    (color, continuous)
}

/// A panel or frame with a single series omits its local legend, and its
/// palette index restarts at zero. Derive both the legend and the palette
/// slots from the full table, including singleton groups. Returns the legend
/// names, empty when there is at most one group.
fn global_series_legend<'s>(
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
    color: Option<(&crate::spec::Encoding, usize)>,
    continuous: bool,
    series: impl Iterator<Item = &'s mut Value>,
) -> Vec<String> {
    let palette = categorical_palette(spec.palette.as_deref());
    let use_shape =
        matches!(spec.mark, Mark::Scatter | Mark::Bubble) && (continuous || color.is_none());
    let legend = if use_shape {
        spec.encodings
            .shape
            .as_ref()
            .and_then(|enc| data.col_index(&enc.field).map(|i| (enc, i)))
    } else {
        color.filter(|_| !continuous)
    };
    let Some((encoding, column)) = legend else {
        return Vec::new();
    };
    let order = groups.labels(data, column, Some(encoding));
    if !continuous {
        let positions: HashMap<_, _> = order
            .iter()
            .enumerate()
            .map(|(i, label)| (label.as_str(), i))
            .collect();
        for s in series {
            if let Some(&i) = s["name"].as_str().and_then(|name| positions.get(name)) {
                s["itemStyle"]["color"] = json!(palette[i % palette.len()]);
            }
        }
    }
    if order.len() > 1 {
        order
    } else {
        Vec::new()
    }
}

// ---------------------------------------------------------------------------
// Faceted layout (multi-grid)
// ---------------------------------------------------------------------------

fn build_faceted_option(spec: &ChartSpec, data: &DataTable, groups: &GroupOrder) -> Option<Value> {
    let row_idx = spec
        .encodings
        .facet_row
        .as_ref()
        .and_then(|e| data.col_index(&e.field));
    let col_idx = spec
        .encodings
        .facet_col
        .as_ref()
        .and_then(|e| data.col_index(&e.field));

    if row_idx.is_none() && col_idx.is_none() {
        return None;
    }

    let row_vals = row_idx
        .map(|i| groups.labels(data, i, spec.encodings.facet_row.as_ref()))
        .unwrap_or_else(|| vec![String::new()]);
    let col_vals = col_idx
        .map(|i| groups.labels(data, i, spec.encodings.facet_col.as_ref()))
        .unwrap_or_else(|| vec![String::new()]);

    let facet_cols = col_vals.len().max(1);
    let n_cols = spec
        .facet_opts
        .columns
        .unwrap_or(facet_cols.min(3))
        .max(1)
        .min(facet_cols);
    let wraps = facet_cols.div_ceil(n_cols);
    let n_rows = row_vals.len().max(1) * wraps;

    let mut cell_spec = spec.clone();
    cell_spec.encodings.facet_row = None;
    cell_spec.encodings.facet_col = None;
    cell_spec.title = None;
    cell_spec.subtitle = None;

    let (color, continuous) = split_series_color(spec, data, &mut cell_spec);

    let mut grids = Vec::with_capacity(n_rows * n_cols);
    let mut x_axes = Vec::with_capacity(n_rows * n_cols);
    let mut y_axes = Vec::with_capacity(n_rows * n_cols);
    let mut all_series = Vec::new();
    let mut titles = Vec::new();
    let mut visual_maps = Vec::new();

    if let Some(t) = &spec.title {
        titles.push(json!({
            "text": t,
            "subtext": spec.subtitle.as_deref().unwrap_or(""),
            "left": "left"
        }));
    }

    let top_offset = if spec.title.is_some() { 12.0 } else { 5.0 };
    let avail_h = 92.0 - top_offset;
    let avail_w = 90.0;
    let cell_h = avail_h / (n_rows as f64);
    let cell_w = avail_w / (n_cols as f64);

    let mut grid_idx = 0usize;
    for (r, rv) in row_vals.iter().enumerate() {
        for (c, cv) in col_vals.iter().enumerate() {
            let sub_rows: Vec<Vec<Value>> = data
                .rows
                .iter()
                .filter(|row| {
                    let r_ok = row_idx
                        .is_none_or(|ri| row.get(ri).map(value_as_label).as_deref() == Some(rv));
                    let c_ok = col_idx
                        .is_none_or(|ci| row.get(ci).map(value_as_label).as_deref() == Some(cv));
                    r_ok && c_ok
                })
                .cloned()
                .collect();
            let sub_table = DataTable::new(data.columns.clone(), sub_rows);
            let sub_opt = build_single_option(&cell_spec, &sub_table, groups);
            let series_start = all_series.len();
            let series_count = sub_opt["series"].as_array().map_or(0, Vec::len);
            if let Some(maps) = sub_opt.get("visualMap") {
                let maps = maps
                    .as_array()
                    .cloned()
                    .unwrap_or_else(|| vec![maps.clone()]);
                for mut map in maps {
                    map["seriesIndex"] =
                        json!((series_start..series_start + series_count).collect::<Vec<_>>());
                    let encoding = if map["inRange"]["symbolSize"].is_array() {
                        spec.encodings.size.as_ref()
                    } else {
                        spec.encodings.color.as_ref()
                    };
                    if let Some(i) = encoding.and_then(|e| data.col_index(&e.field)) {
                        let (min, max) = numeric_bounds(data, i);
                        map["min"] = json!(min);
                        map["max"] = json!(max);
                    }
                    map["show"] = json!(visual_maps.is_empty());
                    visual_maps.push(map);
                }
            }

            let left_pct = 6.0 + ((c % n_cols) as f64) * cell_w;
            let top_pct = top_offset + ((r * wraps + c / n_cols) as f64) * cell_h + 4.0;
            let w_pct = (cell_w - 5.0).max(10.0);
            let h_pct = (cell_h - 10.0).max(10.0);

            grids.push(json!({
                "left": format!("{left_pct:.1}%"),
                "top": format!("{top_pct:.1}%"),
                "width": format!("{w_pct:.1}%"),
                "height": format!("{h_pct:.1}%"),
                "containLabel": true
            }));

            let facet_label = match (rv.is_empty(), cv.is_empty()) {
                (false, false) => format!("{rv} / {cv}"),
                (false, true) => rv.clone(),
                (true, false) => cv.clone(),
                (true, true) => String::new(),
            };
            if !facet_label.is_empty() {
                titles.push(json!({
                    "text": facet_label,
                    "left": format!("{left_pct:.1}%"),
                    "top": format!("{:.1}%", (top_pct - 3.5).max(0.0)),
                    "textStyle": { "fontSize": 12, "fontWeight": 600 }
                }));
            }

            if let Some(mut xa) = sub_opt.get("xAxis").cloned() {
                if spec.facet_opts.shared_x {
                    share_axis(&mut xa, data, spec.encodings.x.as_ref());
                } else {
                    share_axis(&mut xa, &sub_table, spec.encodings.x.as_ref());
                }
                xa["gridIndex"] = json!(grid_idx);
                x_axes.push(xa);
            }
            if let Some(mut ya) = sub_opt.get("yAxis").cloned() {
                if spec.facet_opts.shared_y {
                    share_axis(&mut ya, data, spec.encodings.y.as_ref());
                } else {
                    share_axis(&mut ya, &sub_table, spec.encodings.y.as_ref());
                }
                ya["gridIndex"] = json!(grid_idx);
                y_axes.push(ya);
            }
            if let Some(series_arr) = sub_opt.get("series").and_then(Value::as_array) {
                for s in series_arr {
                    let mut s_clone = s.clone();
                    if spec.facet_opts.shared_x
                        && sub_opt["xAxis"]["type"] == "category"
                        && matches!(
                            spec.mark,
                            Mark::Bar | Mark::Line | Mark::Area | Mark::Histogram
                        )
                    {
                        if let Some(xi) = spec
                            .encodings
                            .x
                            .as_ref()
                            .and_then(|e| data.col_index(&e.field))
                        {
                            let global = unique_labels(data, xi);
                            let local = sub_opt["xAxis"]["data"].as_array();
                            let values = s["data"].as_array();
                            if let (Some(local), Some(values)) = (local, values) {
                                s_clone["data"] = json!(global
                                    .iter()
                                    .map(|label| local
                                        .iter()
                                        .position(|v| value_as_label(v) == *label)
                                        .and_then(|i| values.get(i))
                                        .cloned()
                                        .unwrap_or(Value::Null))
                                    .collect::<Vec<_>>());
                            }
                        }
                    }
                    s_clone["xAxisIndex"] = json!(grid_idx);
                    s_clone["yAxisIndex"] = json!(grid_idx);
                    all_series.push(s_clone);
                }
            }
            grid_idx += 1;
        }
    }

    let palette = categorical_palette(spec.palette.as_deref());
    let legend_names =
        global_series_legend(spec, data, groups, color, continuous, all_series.iter_mut());
    Some(json!({
        "color": palette,
        "title": titles,
        "legend": {"data":legend_names},
        "visualMap": visual_maps,
        "tooltip": tooltip_config(spec, "axis"),
        "toolbox": { "feature": { "saveAsImage": { "pixelRatio": 2 } } },
        "grid": grids,
        "xAxis": x_axes,
        "yAxis": y_axes,
        "series": all_series
    }))
}

// Match the client fallback while keeping exported options self-contained.
fn layout_defaults(option: &mut Value) {
    if let Some(base) = option.get_mut("baseOption") {
        layout_defaults(base);
        return;
    }
    let title = option.get("title");
    let title_height = title.map_or(0, |t| {
        u64::from(
            t.get("text")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty()),
        ) * 28
            + u64::from(
                t.get("subtext")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty()),
            ) * 20
    });
    if let Some(t) = option.get_mut("title").filter(|t| t.is_object()) {
        t["top"] = json!(6);
    }
    let mut legend_height = 0;
    let toolbox_width = option["toolbox"]["feature"]
        .as_object()
        .map_or(0, |f| f.len() * 28 + 24);
    if let Some(lg) = option.get_mut("legend").filter(|l| l.is_object()) {
        if lg.get("bottom").is_none() && lg["orient"] != "vertical" && lg["top"] != "bottom" {
            lg["top"] = json!(10 + title_height);
            lg["left"] = json!(0);
            lg["right"] = json!(toolbox_width);
            legend_height = 36;
        }
    }
    let mut x_name = false;
    let mut y_name = false;
    let mut many = false;
    for (key, is_x) in [("xAxis", true), ("yAxis", false)] {
        if let Some(axes) = option.get_mut(key) {
            let axes = match axes {
                Value::Array(a) => a.iter_mut().collect::<Vec<_>>(),
                a => vec![a],
            };
            for axis in axes {
                if axis["name"].as_str().is_none_or(str::is_empty) {
                    continue;
                }
                if is_x {
                    x_name = true;
                    many |= axis["data"].as_array().is_some_and(|d| d.len() > 10);
                    axis["nameLocation"] = json!("middle");
                    axis["nameGap"] = json!(if many { 52 } else { 34 });
                } else {
                    y_name = true;
                    axis["nameGap"] = json!(14);
                    axis["nameTextStyle"]["align"] = json!("left");
                }
            }
        }
    }
    if let Some(grids) = option.get_mut("grid") {
        let multi = grids.is_array();
        let grids = match grids {
            Value::Array(a) => a.iter_mut().collect::<Vec<_>>(),
            g => vec![g],
        };
        for grid in grids {
            grid["containLabel"] = json!(true);
            grid["right"] = json!(grid["right"].as_u64().unwrap_or(0).max(32));
            if !multi {
                grid["top"] = json!(grid["top"].as_u64().unwrap_or(0).max(
                    8 + title_height
                        + if title_height > 0 { 8 } else { 0 }
                        + legend_height
                        + if y_name { 26 } else { 10 }
                ));
                grid["bottom"] = json!(grid["bottom"].as_u64().unwrap_or(0).max(if x_name {
                    if many {
                        88
                    } else {
                        66
                    }
                } else {
                    36
                }));
            }
        }
    }
}

/// Compile options, including styling, annotations and the raw-option escape hatch.
///
/// Grouped marks break row ties on a rendering copy. A group normally enters
/// the legend at its earliest x position. Use an explicit colour sort to
/// change the legend order, or `sort: data` to keep the incoming distinct colour
/// order. Categorical x keeps separated input runs and breaks equal bar ranks
/// by category when the y values form a monotone ranking.
pub fn to_echarts_option(spec: &ChartSpec, data: &DataTable) -> Value {
    to_echarts_option_with_order(spec, data, &[])
}

/// Compile with sort intent declared by the query that produced the table.
pub fn to_echarts_option_with_order(
    spec: &ChartSpec,
    data: &DataTable,
    intent: &[SortTerm],
) -> Value {
    if let Some(def) = spec.custom_visual() {
        let mut option = crate::visual::visual_option(spec, def, data);
        round_numbers(&mut option);
        return option;
    }
    let mut option = compile_option(spec, data, intent);
    if spec.mark == Mark::Custom {
        let mut source = vec![json!(data.columns)];
        source.extend(data.rows.iter().map(|r| json!(r)));
        if !option.is_object() {
            option = json!({});
        }
        option["dataset"] = json!({"source":source});
        round_numbers(&mut option);
        return option;
    }
    decorate(&mut option, spec);
    layout_defaults(&mut option);
    if let Some(raw) = &spec.raw_option {
        deep_merge(&mut option, raw);
    }
    round_numbers(&mut option);
    option
}

/// Options and actual render disclosure, with optional source row count supplied by the caller.
pub fn to_echarts_option_with_meta(
    spec: &ChartSpec,
    data: &DataTable,
    rows_source: Option<u64>,
) -> (Value, crate::spec::ChartMeta) {
    to_echarts_option_with_order_and_meta(spec, data, &[], rows_source)
}

/// Compile with query sort intent and actual render counts.
pub fn to_echarts_option_with_order_and_meta(
    spec: &ChartSpec,
    data: &DataTable,
    intent: &[SortTerm],
    rows_source: Option<u64>,
) -> (Value, crate::spec::ChartMeta) {
    let mut meta = crate::sql::chart_meta(spec, rows_source, data.len() as u64);
    meta.unmatched_geo = crate::geo::unmatched_geo(spec, data);
    (to_echarts_option_with_order(spec, data, intent), meta)
}
fn deep_merge(target: &mut Value, patch: &Value) {
    if let (Some(dst), Some(src)) = (target.as_object_mut(), patch.as_object()) {
        for (key, value) in src {
            deep_merge(dst.entry(key).or_insert(Value::Null), value);
        }
    } else {
        *target = patch.clone();
    }
}
fn round_numbers(value: &mut Value) {
    match value {
        Value::Number(n) if n.is_f64() => {
            if let Some(v) = n.as_f64() {
                let precision =
                    10f64.powf((12.0 - v.abs().max(1.0).log10().floor()).clamp(0.0, 12.0));
                *value = json!((v * precision).round() / precision);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(round_numbers),
        Value::Object(o) => o.values_mut().for_each(round_numbers),
        _ => {}
    }
}
fn decorate(opt: &mut Value, spec: &ChartSpec) {
    use crate::spec::{ColorScaleType, ScaleType, Theme};
    if let Some(frames) = opt.get_mut("options").and_then(Value::as_array_mut) {
        for frame in frames {
            decorate(frame, spec);
        }
    }
    if let Some(base) = opt.get_mut("baseOption") {
        decorate(base, spec);
        return;
    }
    let dark = spec.theme == Theme::Dark;
    let text = if dark { "#dce2ed" } else { "#334155" };
    opt["textStyle"] = json!({"fontFamily":"Inter, -apple-system, BlinkMacSystemFont, sans-serif","fontSize":12,"color":text});
    if opt["tooltip"].is_null() {
        opt["tooltip"] = json!({"trigger":"item"});
    }
    deep_merge(
        &mut opt["tooltip"],
        &json!({"backgroundColor":if dark {"#18202d"}else{"#ffffff"},"borderColor":if dark {"#334155"}else{"#e2e8f0"},"padding":[10,14],"textStyle":{"fontSize":12,"color":text},"extraCssText":"box-shadow:0 8px 28px rgba(15,23,42,.12);border-radius:8px"}),
    );
    if opt["legend"].is_object() {
        deep_merge(
            &mut opt["legend"],
            &json!({"type":"scroll","top":if spec.title.is_some(){54}else{12},"textStyle":{"fontSize":11,"color":text}}),
        );
    }
    for (key, enc) in [
        ("xAxis", &spec.encodings.x),
        ("yAxis", &spec.encodings.y),
        ("xAxis3D", &spec.encodings.x),
        ("yAxis3D", &spec.encodings.y),
        ("zAxis3D", &spec.encodings.z),
    ] {
        if let Some(enc) = enc {
            let apply = |axis: &mut Value| {
                if !axis.is_object() {
                    return;
                }
                axis["axisLabel"] = json!({"fontSize":11,"color":text});
                if let Some(reverse) = enc.scale.reverse {
                    axis["inverse"] = json!(reverse);
                }
                if let Some(zero) = enc.scale.zero {
                    axis["scale"] = json!(!zero);
                }
                if enc.scale.kind == ScaleType::Log {
                    axis["type"] = json!("log");
                }
            };
            if let Some(axes) = opt[key].as_array_mut() {
                for axis in axes {
                    apply(axis);
                }
            } else {
                apply(&mut opt[key]);
            }
        }
    }
    if spec.mark.uses_grid3d() {
        opt["grid3D"]["viewControl"] = json!({"alpha":spec.view3d.alpha.unwrap_or(20.0),"beta":spec.view3d.beta.unwrap_or(40.0),"distance":spec.view3d.distance.unwrap_or(200.0),"autoRotate":spec.view3d.auto_rotate.unwrap_or(false)});
    } else if spec.mark == Mark::Globe && opt["globe"].is_object() {
        opt["globe"]["viewControl"] = json!({"alpha":spec.view3d.alpha.unwrap_or(25.0),"beta":spec.view3d.beta.unwrap_or(0.0),"distance":spec.view3d.distance.unwrap_or(220.0),"autoRotate":spec.view3d.auto_rotate.unwrap_or(true),"autoRotateSpeed":6});
    }
    let mut graphics = Vec::new();
    if let Some(note) = &spec.source_note {
        graphics.push(json!({"type":"text","left":16,"bottom":8,"style":{"text":note,"fill":text,"fontSize":11}}));
    }
    if let Some(series) = opt["series"].as_array_mut() {
        for s in series {
            if spec.mark == Mark::Bar3d {
                s["type"] = json!("bar3D");
            }
            let st = &spec.style;
            if let Some(v) = st.point_size {
                s["symbolSize"] = json!(v);
            }
            if let Some(v) = st.opacity {
                s["itemStyle"]["opacity"] = json!(v);
                s["lineStyle"]["opacity"] = json!(v);
            }
            if let Some(v) = st.line_width {
                s["lineStyle"]["width"] = json!(v);
            }
            if let Some(v) = st.smooth {
                s["smooth"] = json!(v);
            }
            if let Some(stack) = st.stack {
                s["stack"] = if stack { json!("total") } else { Value::Null };
            }
            if let Some(v) = st.show_labels {
                s["label"] = json!({"show":v,"fontSize":11});
            }
            for annotation in &spec.annotations {
                let label = annotation.label.as_deref().unwrap_or("");
                let color = annotation.color.as_deref().unwrap_or("#64748b");
                let x = annotation.x.clone().unwrap_or(Value::Null);
                let y = annotation.y.clone().unwrap_or(Value::Null);
                let (key, item) = match annotation.kind.as_str() {
                    "point" => (
                        "markPoint",
                        json!({"coord":[x,y],"name":label,"label":{"formatter":label},"itemStyle":{"color":color}}),
                    ),
                    "xline" => (
                        "markLine",
                        json!({"xAxis":x,"name":label,"label":{"formatter":label},"lineStyle":{"color":color}}),
                    ),
                    "yline" => (
                        "markLine",
                        json!({"yAxis":y,"name":label,"label":{"formatter":label},"lineStyle":{"color":color}}),
                    ),
                    "band" => (
                        "markArea",
                        json!([{"xAxis":x,"name":label,"itemStyle":{"color":color,"opacity":0.12}},{"xAxis":annotation.x2}]),
                    ),
                    _ => continue,
                };
                if s[key].is_null() {
                    s[key] = json!({"data":[]});
                }
                if let Some(items) = s[key]["data"].as_array_mut() {
                    items.push(item);
                }
            }
        }
    }
    for a in &spec.annotations {
        if a.kind == "text" {
            graphics.push(json!({"type":"text","left":a.x.clone().unwrap_or(json!(16)),"top":a.y.clone().unwrap_or(json!(80)),"style":{"text":a.label,"fill":a.color.as_deref().unwrap_or(text),"fontSize":12}}));
        }
    }
    if !graphics.is_empty() {
        opt["graphic"] = json!(graphics);
    }
    if (opt["visualMap"].is_object() || opt["visualMap"].is_array()) && opt["grid"].is_object() {
        opt["grid"]["right"] = json!(110);
    }
    apply_sqrt_scales(opt, spec);
    let has_zoom = opt.get("dataZoom").is_some_and(Value::is_array);
    let has_size = spec.encodings.size.is_some();
    if has_size && opt["grid"].is_object() {
        opt["grid"]["bottom"] = json!(if has_zoom { 108 } else { 76 });
    }
    let maps = opt.get_mut("visualMap");
    if let Some(maps) = maps {
        let apply = |vm: &mut Value| {
            if vm["inRange"]["color"].is_array() {
                let diverging = spec.color_scale.kind == ColorScaleType::Diverging;
                let colors = match spec.color_scale.scheme.as_deref() {
                    Some("viridis") => json!(SEQUENTIAL_VIRIDIS),
                    Some("magma") => json!(["#000004", "#8c2981", "#fdbf6f"]),
                    Some("monochrome") => json!(if dark {
                        ["#2A3550", "#A9B8E8"]
                    } else {
                        ["#E3E9F7", "#1B3478"]
                    }),
                    _ if diverging => diverging_colors(spec),
                    _ => sequential_colors(spec),
                };
                vm["inRange"]["color"] = colors;
                if let Some(mid) = spec.color_scale.mid {
                    let lo = vm["min"].as_f64().unwrap_or(mid);
                    let hi = vm["max"].as_f64().unwrap_or(mid);
                    let r = (mid - lo).abs().max((hi - mid).abs());
                    vm["min"] = json!(mid - r);
                    vm["max"] = json!(mid + r);
                }
            }
            if vm["show"].is_null() || vm["inRange"]["symbolSize"].is_array() {
                vm["show"] = json!(true);
            }
            if vm["type"] != "piecewise" {
                vm["formatter"] = json!("{value}");
                vm["precision"] = json!(2);
            }
            if vm["inRange"]["symbolSize"].is_array() {
                vm["left"] = json!(16);
                vm["bottom"] = json!(if has_zoom { 44 } else { 12 });
                vm["orient"] = json!("horizontal");
            }
            vm["textStyle"] = json!({"fontSize":11,"color":text});
        };
        if let Some(a) = maps.as_array_mut() {
            for vm in a {
                apply(vm);
            }
        } else {
            apply(maps);
        }
    }
}
fn populate_extended(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let e = &spec.encodings;
    let index =
        |e: &Option<crate::spec::Encoding>| e.as_ref().and_then(|e| data.col_index(&e.field));
    let xi = index(&e.x).unwrap_or(0);
    let yi = index(&e.y).unwrap_or(1);
    let ci = index(&e.color);
    let cell = |row: &Vec<Value>, i: usize| row.get(i).cloned().unwrap_or(Value::Null);
    match spec.mark {
        Mark::PolarBar | Mark::PolarLine => {
            opt.insert("polar".into(), json!({"radius":"68%"}));
            opt.insert(
                "angleAxis".into(),
                json!({"type":"category","data":unique_labels(data,xi)}),
            );
            opt.insert("radiusAxis".into(), json!({"type":"value"}));
            let continuous = ci.filter(|i| continuous_color(spec, data, *i));
            let mut series = json!({"type":if spec.mark==Mark::PolarBar{"bar"}else{"line"},"coordinateSystem":"polar","data":data.rows.iter().map(|r|if let Some(i)=continuous {json!([cell(r,yi),cell(r,xi),cell(r,i)])} else{cell(r,yi)}).collect::<Vec<_>>()});
            if let Some(i) = continuous {
                let (min, max) = numeric_bounds(data, i);
                series["encode"] = json!({"radius":0,"angle":1});
                opt.insert("visualMap".into(),json!({"dimension":2,"min":min,"max":max,"right":8,"inRange":{"color":sequential_colors(spec)}}));
            }
            opt.insert("series".into(), json!([series]));
        }
        Mark::Calendar => {
            let mut dates: Vec<String> = data
                .rows
                .iter()
                .filter_map(|r| {
                    r.get(xi)
                        .and_then(Value::as_str)
                        .map(|s| s.chars().take(10).collect())
                })
                .collect();
            dates.sort();
            opt.insert(
                "calendar".into(),
                json!({"range":[dates.first(),dates.last()],"cellSize":["auto",18],"top":90}),
            );
            let vi = ci.unwrap_or(yi);
            let (min, max) = numeric_bounds(data, vi);
            opt.insert("visualMap".into(),json!({"min":min,"max":max,"inRange":{"color":sequential_colors(spec)},"orient":"horizontal","bottom":24}));
            opt.insert("series".into(),json!([{"type":"heatmap","coordinateSystem":"calendar","data":data.rows.iter().map(|r|json!([cell(r,xi).as_str().map(|s|s.chars().take(10).collect::<String>()).unwrap_or_default(),cell(r,vi)])).collect::<Vec<_>>()}]));
        }
        Mark::Parallel | Mark::ScatterMatrix => {
            let mut fields = Vec::new();
            let extra = if spec.mark == Mark::Parallel {
                vec![&spec.encodings.x, &spec.encodings.y, &spec.encodings.color]
            } else if spec.encodings.tooltip.is_empty() {
                vec![&spec.encodings.x, &spec.encodings.y]
            } else {
                Vec::new()
            };
            for e in spec
                .encodings
                .tooltip
                .iter()
                .chain(extra.into_iter().flatten())
            {
                if let Some(i) = data.col_index(&e.field) {
                    if !fields.contains(&i)
                        && (spec.mark == Mark::Parallel || col_is_numeric(data, i))
                    {
                        fields.push(i);
                    }
                }
            }
            let color_continuous = ci.filter(|i| continuous_color(spec, data, *i));
            let color_group = ci.filter(|_| color_continuous.is_none());
            let groups = color_group
                .map(|i| groups.labels(data, i, e.color.as_ref()))
                .unwrap_or_else(|| vec![String::new()]);
            if spec.mark == Mark::Parallel {
                opt.insert(
                    "parallel".into(),
                    json!({"left":70,"right":60,"top":80,"bottom":60}),
                );
                opt.insert(
                    "parallelAxis".into(),
                    json!(fields
                        .iter()
                        .enumerate()
                        .map(|(dim, i)| {let mut axis=json!({"dim":dim,"name":data.columns[*i],"type":if col_is_numeric(data,*i){"value"}else{"category"}});if !col_is_numeric(data,*i){axis["data"]=json!(unique_labels(data,*i));}axis})
                        .collect::<Vec<_>>()),
                );
                let series=groups.iter().map(|g|json!({"type":"parallel","name":g,"lineStyle":{"opacity":0.35},"data":data.rows.iter().filter(|r|color_group.is_none_or(|i|r.get(i).map(value_as_label).as_ref()==Some(g))).map(|r|fields.iter().map(|i|cell(r,*i)).collect::<Vec<_>>()).collect::<Vec<_>>()})).collect::<Vec<_>>();
                if groups.len() > 1 {
                    opt.insert("legend".into(), json!({"data":groups}));
                }
                if let Some(i) = color_continuous {
                    let (min, max) = numeric_bounds(data, i);
                    let dim = fields.iter().position(|f| *f == i).unwrap_or(0);
                    opt.insert("visualMap".into(),json!({"dimension":dim,"min":min,"max":max,"right":8,"inRange":{"color":sequential_colors(spec)}}));
                }
                opt.insert("series".into(), json!(series));
            } else {
                let mut grids = Vec::new();
                let mut axes_x = Vec::new();
                let mut axes_y = Vec::new();
                let mut series = Vec::new();
                let n = fields.len().max(1);
                let size = 80.0 / n as f64;
                for (r, y) in fields.iter().enumerate() {
                    for (c, x) in fields.iter().enumerate() {
                        let i = grids.len();
                        grids.push(json!({"left":format!("{}%",10.0+c as f64*size),"top":format!("{}%",10.0+r as f64*size),"width":format!("{}%",size-3.0),"height":format!("{}%",size-3.0)}));
                        axes_x.push(json!({"gridIndex":i,"type":"value","name":data.columns[*x],"scale":true}));
                        axes_y.push(json!({"gridIndex":i,"type":"value","name":data.columns[*y],"scale":true}));
                        for (group_idx, g) in groups.iter().enumerate() {
                            series.push(json!({"type":"scatter","name":g,"xAxisIndex":i,"yAxisIndex":i,"symbolSize":4,"itemStyle":{"color":categorical_palette(spec.palette.as_deref())[group_idx%categorical_palette(spec.palette.as_deref()).len()]},"data":data.rows.iter().filter(|row|color_group.is_none_or(|i|row.get(i).map(value_as_label).as_ref()==Some(g))).map(|row|{let mut point=vec![cell(row,*x),cell(row,*y)];if let Some(i)=color_continuous{point.push(cell(row,i));}json!(point)}).collect::<Vec<_>>()}));
                        }
                    }
                }
                if let Some(i) = color_continuous {
                    let (min, max) = numeric_bounds(data, i);
                    opt.insert("visualMap".into(),json!({"dimension":2,"min":min,"max":max,"right":8,"inRange":{"color":sequential_colors(spec)}}));
                } else if color_group.is_some() {
                    opt.insert("legend".into(), json!({"data":groups}));
                }
                opt.insert("grid".into(), json!(grids));
                opt.insert("xAxis".into(), json!(axes_x));
                opt.insert("yAxis".into(), json!(axes_y));
                opt.insert("series".into(), json!(series));
            }
        }
        Mark::Ridgeline => {
            let gi = ci.unwrap_or(yi);
            let count = data.col_index("count");
            let groups = groups.labels(data, gi, e.color.as_ref().or(e.y.as_ref()));
            let mut series = Vec::new();
            for (offset, group) in groups.iter().enumerate() {
                let mut points: Vec<Value> = data
                    .rows
                    .iter()
                    .filter(|r| r.get(gi).map(value_as_label).as_ref() == Some(group))
                    .map(|r| {
                        json!([
                            cell(r, xi),
                            count
                                .and_then(|i| r.get(i))
                                .and_then(value_as_f64)
                                .unwrap_or(1.0)
                        ])
                    })
                    .collect();
                points.sort_by(|a, b| {
                    a[0].as_f64()
                        .partial_cmp(&b[0].as_f64())
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let max = points
                    .iter()
                    .filter_map(|p| p[1].as_f64())
                    .fold(1.0, f64::max);
                for p in &mut points {
                    p[1] = json!(offset as f64 + p[1].as_f64().unwrap_or(0.0) / max * 0.85);
                }
                series.push(json!({"type":"line","name":group,"smooth":true,"symbol":"none","areaStyle":{"opacity":0.6,"origin":offset},"data":points}));
            }
            opt.insert("xAxis".into(), json!({"type":"value","scale":true}));
            opt.insert(
                "yAxis".into(),
                json!({"type":"value","min":0,"max":groups.len(),"interval":1}),
            );
            opt.insert(
                "grid".into(),
                grid_config(spec.title.is_some(), true, false),
            );
            opt.insert("legend".into(), json!({"data":groups}));
            opt.insert("series".into(), json!(series));
        }
        _ => {}
    }
}

fn share_axis(axis: &mut Value, data: &DataTable, enc: Option<&crate::spec::Encoding>) {
    if let Some(i) = enc.and_then(|e| data.col_index(&e.field)) {
        if axis["type"] == "category" {
            axis["data"] = json!(unique_labels(data, i));
        } else {
            let (mut min, mut max) = numeric_bounds(data, i);
            let zero = enc
                .and_then(|e| e.scale.zero)
                .unwrap_or(axis["scale"] != true);
            if zero && !enc.is_some_and(|e| e.scale.kind == crate::spec::ScaleType::Log) {
                min = min.min(0.0);
                max = max.max(0.0);
            }
            axis["min"] = json!(min);
            axis["max"] = json!(max);
        }
    }
}

// ECharts has no native square-root axis. Transform only the plotted coordinates;
// keep original values in item tooltips/labels and use squared tick notation.
fn apply_sqrt_scales(opt: &mut Value, spec: &ChartSpec) {
    use crate::spec::ScaleType;
    let axes = [
        (&spec.encodings.x, "xAxis", "xAxis3D"),
        (&spec.encodings.y, "yAxis", "yAxis3D"),
        (&spec.encodings.z, "zAxis3D", "zAxis3D"),
    ];
    let mut dimensions = Vec::new();
    for (dim, (enc, key, key3d)) in axes.into_iter().enumerate() {
        if !enc
            .as_ref()
            .is_some_and(|e| e.scale.kind == ScaleType::Sqrt)
        {
            continue;
        }
        let axis_key = if spec.mark.uses_grid3d() { key3d } else { key };
        let apply = |axis: &mut Value| {
            if !axis.is_object() || axis["type"] == "category" {
                return false;
            }
            axis["type"] = json!("value");
            axis["kalqSqrt"] = json!(true);
            axis["axisLabel"]["formatter"] = json!("{value}²");
            for bound in ["min", "max"] {
                if let Some(v) = axis[bound].as_f64() {
                    axis[bound] = if v >= 0.0 {
                        json!(v.sqrt())
                    } else {
                        Value::Null
                    };
                }
            }
            true
        };
        let active = if let Some(a) = opt[axis_key].as_array_mut() {
            a.iter_mut()
                .map(apply)
                .fold(false, |active, next| active | next)
        } else {
            apply(&mut opt[axis_key])
        };
        if active {
            dimensions.push(dim);
        }
    }
    if dimensions.is_empty() {
        return;
    }
    if let Some(series) = opt["series"].as_array_mut() {
        for s in series {
            let scalar =
                matches!(s["type"].as_str(), Some("bar" | "line")) && spec.mark != Mark::Ridgeline;
            if let Some(points) = s["data"].as_array_mut() {
                for point in points {
                    let original = point.get("value").cloned().unwrap_or_else(|| point.clone());
                    let mut plotted = original.clone();
                    for dim in &dimensions {
                        let value = if plotted.is_array() {
                            plotted.get_mut(*dim)
                        } else if scalar && *dim == 1 {
                            Some(&mut plotted)
                        } else {
                            None
                        };
                        if let Some(value) = value {
                            if let Some(n) = value.as_f64() {
                                *value = if n >= 0.0 {
                                    json!(n.sqrt())
                                } else {
                                    Value::Null
                                };
                            }
                        }
                    }
                    if !point.is_object() {
                        *point = json!({});
                    }
                    point["value"] = plotted;
                    let mut display = original;
                    round_numbers(&mut display);
                    let label = match &display {
                        Value::Array(values) => values
                            .iter()
                            .map(value_as_label)
                            .collect::<Vec<_>>()
                            .join(", "),
                        _ => value_as_label(&display),
                    };
                    point["tooltip"] = json!({"formatter":crate::html::escape_html(&label)});
                    point["label"] = json!({"formatter":label});
                }
            }
        }
    }
}

fn populate_map(opt: &mut serde_json::Map<String, Value>, spec: &ChartSpec, data: &DataTable) {
    let e = &spec.encodings;
    let index = |e: &Option<crate::spec::Encoding>| {
        e.as_ref().and_then(|e| crate::order::index(data, &e.field))
    };
    let geo = index(&e.geo);
    let color = index(&e.color);
    let lon = index(&e.longitude).or(index(&e.x));
    let lat = index(&e.latitude).or(index(&e.y));
    let size = index(&e.size);
    let get =
        |r: &Vec<Value>, i: Option<usize>| i.and_then(|i| r.get(i)).cloned().unwrap_or(Value::Null);
    if spec.mark == Mark::Choropleth {
        let rows: Vec<Value> = data
            .rows
            .iter()
            .map(|r| {
                let name = match get(r, geo) {
                    Value::String(s) => crate::geo::country_iso3(&s)
                        .map(|iso| json!(iso))
                        .unwrap_or(json!(s)),
                    other => other,
                };
                json!({"name":name,"value":get(r,color)})
            })
            .collect();
        opt.insert(
            "series".into(),
            json!([{"type":"map","map":"world","nameProperty":"ISO_A3","roam":true,"data":rows}]),
        );
        let values: Vec<f64> = data
            .rows
            .iter()
            .filter_map(|r| get(r, color).as_f64())
            .collect();
        let min = values.iter().copied().reduce(f64::min).unwrap_or(0.);
        let max = values.iter().copied().reduce(f64::max).unwrap_or(1.);
        if spec.color_scale.kind == crate::spec::ColorScaleType::Quantile {
            opt.insert("visualMap".into(), quantile_visual_map(spec, &values));
        } else {
            let colors = if spec.color_scale.kind == crate::spec::ColorScaleType::Diverging {
                diverging_colors(spec)
            } else {
                sequential_colors(spec)
            };
            opt.insert(
                "visualMap".into(),
                json!({"min":min,"max":max,"calculable":true,"inRange":{"color":colors}}),
            );
        }
    } else {
        if let Some(ci) = color {
            let (min, max) = numeric_bounds(data, ci);
            opt.insert("visualMap".into(),json!({"dimension":3,"min":min,"max":max,"inRange":{"color":sequential_colors(spec)}}));
        }
        opt.insert(
            "geo".into(),
            json!({"map":"world","nameProperty":"ISO_A3","roam":true}),
        );
        let rows: Vec<Value> = data
            .rows
            .iter()
            .map(|r| json!({"value":[get(r,lon),get(r,lat),get(r,size),get(r,color)],"symbolSize":get(r,size).as_f64().unwrap_or(8.).clamp(2.,80.)}))
            .collect();
        opt.insert(
            "series".into(),
            json!([{"type":"scatter","coordinateSystem":"geo","data":rows}]),
        );
    }
}

// ---------------------------------------------------------------------------
// Surface3d / Line3d / Globe (echarts-gl)
// ---------------------------------------------------------------------------

fn enc_index(data: &DataTable, enc: Option<&crate::spec::Encoding>) -> Option<usize> {
    enc.and_then(|e| {
        data.col_index(&e.field)
            .or_else(|| data.col_index_ignore_case(&e.field))
    })
}

fn axis3d(
    spec_enc: Option<&crate::spec::Encoding>,
    data: &DataTable,
    idx: Option<usize>,
    fallback: &str,
    groups: &GroupOrder,
) -> Value {
    let name = spec_enc
        .map(crate::spec::Encoding::display_title)
        .unwrap_or(fallback);
    match idx {
        Some(i)
            if data
                .rows
                .iter()
                .any(|row| row.get(i).is_some_and(Value::is_string)) =>
        {
            // Sparse points and line paths do not define the other axes' label order.
            let direction = spec_enc.and_then(|enc| enc.sort).unwrap_or(SortOrder::Asc);
            let labels = groups.ordered_labels(data, i, Some(direction));
            json!({"type":"category","name":name,"data":labels})
        }
        _ => json!({"type":"value","name":name}),
    }
}

/// Bin `values` onto at most `bins` equal-width cells; returns (cell centres, value -> cell index).
fn grid_axis(values: &[f64], bins: usize) -> (Vec<f64>, Box<dyn Fn(f64) -> usize>) {
    let mut uniq: Vec<f64> = values.to_vec();
    uniq.sort_by(f64::total_cmp);
    uniq.dedup();
    if uniq.len() <= 120 {
        let keys = uniq.clone();
        return (
            uniq,
            Box::new(move |v| {
                keys.partition_point(|k| *k < v)
                    .min(keys.len().saturating_sub(1))
            }),
        );
    }
    let (lo, hi) = (uniq[0], uniq[uniq.len() - 1]);
    let step = (hi - lo) / bins as f64;
    let centres = (0..bins).map(|i| lo + step * (i as f64 + 0.5)).collect();
    (
        centres,
        Box::new(move |v| (((v - lo) / step).floor().max(0.0) as usize).min(bins - 1)),
    )
}

fn populate_surface3d(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let e = &spec.encodings;
    let xi = enc_index(data, e.x.as_ref()).unwrap_or(0);
    let yi = enc_index(data, e.y.as_ref()).unwrap_or(1);
    let zi = enc_index(data, e.z.as_ref()).unwrap_or(2);
    let points: Vec<(f64, f64, f64)> = data
        .rows
        .iter()
        .filter_map(|r| {
            Some((
                r.get(xi).and_then(value_as_f64)?,
                r.get(yi).and_then(value_as_f64)?,
                r.get(zi).and_then(value_as_f64)?,
            ))
        })
        .collect();
    let xs: Vec<f64> = points.iter().map(|p| p.0).collect();
    let ys: Vec<f64> = points.iter().map(|p| p.1).collect();
    let (gx, cell_x) = grid_axis(&xs, 60);
    let (gy, cell_y) = grid_axis(&ys, 60);
    let (nx, ny) = (gx.len(), gy.len());
    let mut sum = vec![0.0f64; nx * ny];
    let mut correction = vec![0.0f64; nx * ny];
    let mut count = vec![0u32; nx * ny];
    for &(x, y, z) in &points {
        let k = cell_y(y) * nx + cell_x(x);
        // Neumaier summation retains a small value between large opposite
        // heights in the same cell, even after sorting the input coordinates.
        let total = sum[k] + z;
        correction[k] += if sum[k].abs() >= z.abs() {
            (sum[k] - total) + z
        } else {
            (z - total) + sum[k]
        };
        sum[k] = total;
        count[k] += 1;
    }
    let mut zmin = f64::INFINITY;
    let mut zmax = f64::NEG_INFINITY;
    let mut cells = Vec::with_capacity(nx * ny);
    for (j, y) in gy.iter().enumerate() {
        for (i, x) in gx.iter().enumerate() {
            let k = j * nx + i;
            let z = if count[k] > 0 {
                let z = (sum[k] + correction[k]) / f64::from(count[k]);
                zmin = zmin.min(z);
                zmax = zmax.max(z);
                json!(z)
            } else {
                Value::Null
            };
            cells.push(json!([x, y, z]));
        }
    }
    if !zmin.is_finite() {
        zmin = 0.0;
        zmax = 1.0;
    }
    let dark = is_dark(spec);
    opt.insert("tooltip".into(), tooltip_config(spec, "item"));
    opt.insert(
        "visualMap".into(),
        json!({"show":true,"dimension":2,"min":zmin,"max":zmax,"calculable":true,"right":8,"top":"middle","inRange":{"color":sequential_colors(spec)}}),
    );
    opt.insert(
        "grid3D".into(),
        json!({"boxWidth":100,"boxDepth":100,"light":{"main":{"intensity":1.2,"shadow":false},"ambient":{"intensity":0.35}}}),
    );
    opt.insert(
        "xAxis3D".into(),
        axis3d(e.x.as_ref(), data, None, "X", groups),
    );
    opt.insert(
        "yAxis3D".into(),
        axis3d(e.y.as_ref(), data, None, "Y", groups),
    );
    opt.insert(
        "zAxis3D".into(),
        axis3d(e.z.as_ref(), data, None, "Z", groups),
    );
    opt.insert(
        "series".into(),
        json!([{
            "type":"surface",
            "name": e.z.as_ref().map(crate::spec::Encoding::display_title).unwrap_or("Surface"),
            "shading":"lambert",
            "dataShape":[ny, nx],
            "wireframe":{"show":nx * ny <= 3600,"lineStyle":{"color":if dark {"rgba(255,255,255,0.18)"} else {"rgba(15,23,42,0.18)"},"width":0.6}},
            "itemStyle":{"opacity":0.95},
            "data": cells
        }]),
    );
}

fn populate_line3d(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let e = &spec.encodings;
    let xi = enc_index(data, e.x.as_ref()).unwrap_or(0);
    let yi = enc_index(data, e.y.as_ref()).unwrap_or(1);
    let zi = enc_index(data, e.z.as_ref()).unwrap_or(2);
    let order = enc_index(data, e.time.as_ref()).unwrap_or(xi);
    let color = enc_index(data, e.color.as_ref());
    let mut rows: Vec<&Vec<Value>> = data.rows.iter().collect();
    let direction = e
        .time
        .as_ref()
        .or(e.x.as_ref())
        .and_then(|e| e.sort)
        .unwrap_or(SortOrder::Asc);
    if direction != SortOrder::Data {
        rows.sort_by(|a, b| {
            compare(
                a.get(order).unwrap_or(&Value::Null),
                b.get(order).unwrap_or(&Value::Null),
                direction,
            )
        });
    }
    let point = |r: &Vec<Value>| {
        json!([
            r.get(xi).cloned().unwrap_or(Value::Null),
            r.get(yi).cloned().unwrap_or(Value::Null),
            r.get(zi).cloned().unwrap_or(Value::Null)
        ])
    };
    let width = spec.style.line_width.unwrap_or(3.0);
    let mut series = Vec::new();
    let mut legend = Vec::new();
    match color {
        Some(ci) => {
            let mut groups = groups.labels(data, ci, spec.encodings.color.as_ref());
            groups.truncate(50);
            for g in groups {
                let pts: Vec<Value> = rows
                    .iter()
                    .filter(|r| r.get(ci).map(value_as_label).as_deref() == Some(g.as_str()))
                    .map(|r| point(r))
                    .collect();
                series
                    .push(json!({"type":"line3D","name":g,"lineStyle":{"width":width},"data":pts}));
                legend.push(g);
            }
        }
        None => {
            let pts: Vec<Value> = rows.iter().map(|r| point(r)).collect();
            series.push(json!({
                "type":"line3D",
                "name": spec.title.as_deref().unwrap_or("Path"),
                "lineStyle":{"width":width},
                "data":pts
            }));
        }
    }
    if legend.len() > 1 {
        opt.insert("legend".into(), json!({"data":legend}));
    }
    opt.insert("tooltip".into(), tooltip_config(spec, "item"));
    opt.insert("grid3D".into(), json!({}));
    opt.insert(
        "xAxis3D".into(),
        axis3d(e.x.as_ref(), data, Some(xi), "X", groups),
    );
    opt.insert(
        "yAxis3D".into(),
        axis3d(e.y.as_ref(), data, Some(yi), "Y", groups),
    );
    opt.insert(
        "zAxis3D".into(),
        axis3d(e.z.as_ref(), data, Some(zi), "Z", groups),
    );
    opt.insert("series".into(), Value::Array(series));
}

fn populate_globe(
    opt: &mut Map<String, Value>,
    spec: &ChartSpec,
    data: &DataTable,
    groups: &GroupOrder,
) {
    let e = &spec.encodings;
    let lon = enc_index(data, e.longitude.as_ref().or(e.x.as_ref()));
    let lat = enc_index(data, e.latitude.as_ref().or(e.y.as_ref()));
    let size = enc_index(data, e.size.as_ref());
    let color = enc_index(data, e.color.as_ref());
    let dark = is_dark(spec);
    let (smin, smax) = size.map(|i| numeric_bounds(data, i)).unwrap_or((0.0, 1.0));
    let base_size = spec.style.point_size.unwrap_or(6.0);
    let symbol = |r: &Vec<Value>| -> f64 {
        match size.and_then(|i| r.get(i)).and_then(value_as_f64) {
            Some(v) if smax > smin => {
                3.0 + 19.0 * ((v - smin) / (smax - smin)).clamp(0.0, 1.0).sqrt()
            }
            Some(_) => 10.0,
            None => base_size,
        }
    };
    let numeric_color = color.is_some_and(|ci| continuous_color(spec, data, ci));
    let point = |r: &Vec<Value>| -> Value {
        let mut value = vec![
            lon.and_then(|i| r.get(i)).cloned().unwrap_or(Value::Null),
            lat.and_then(|i| r.get(i)).cloned().unwrap_or(Value::Null),
            json!(0),
        ];
        if numeric_color {
            value.push(color.and_then(|i| r.get(i)).cloned().unwrap_or(Value::Null));
        }
        let mut item = json!({"value":value,"symbolSize":symbol(r)});
        if let Some(t) = e.tooltip.first().and_then(|t| data.col_index(&t.field)) {
            item["name"] = json!(r.get(t).map(value_as_label).unwrap_or_default());
        }
        item
    };
    let series_base = json!({
        "type":"scatter3D",
        "coordinateSystem":"globe",
        "blendMode":"source-over",
        "itemStyle":{"opacity":spec.style.opacity.unwrap_or(0.9),"borderWidth":0.5,"borderColor":if dark {"rgba(15,23,42,0.6)"} else {"rgba(255,255,255,0.8)"}},
        "emphasis":{"itemStyle":{"opacity":1}}
    });
    let mut series = Vec::new();
    let mut legend = Vec::new();
    match color.filter(|_| !numeric_color) {
        Some(ci) => {
            let mut groups = groups.labels(data, ci, spec.encodings.color.as_ref());
            groups.truncate(50);
            for g in groups {
                let pts: Vec<Value> = data
                    .rows
                    .iter()
                    .filter(|r| r.get(ci).map(value_as_label).as_deref() == Some(g.as_str()))
                    .map(point)
                    .collect();
                let mut s = series_base.clone();
                s["name"] = json!(g);
                s["data"] = json!(pts);
                series.push(s);
                legend.push(g);
            }
        }
        None => {
            let mut s = series_base.clone();
            s["name"] = json!(spec.title.as_deref().unwrap_or("Points"));
            s["data"] = json!(data.rows.iter().map(point).collect::<Vec<_>>());
            if !numeric_color {
                s["itemStyle"]["color"] = json!(if dark { "#F0B45A" } else { "#E0712C" });
            }
            series.push(s);
        }
    }
    if numeric_color {
        let (min, max) = color
            .map(|ci| numeric_bounds(data, ci))
            .unwrap_or((0.0, 1.0));
        opt.insert(
            "visualMap".into(),
            json!({"show":true,"dimension":3,"min":min,"max":max,"calculable":true,"left":12,"bottom":12,"inRange":{"color":sequential_colors(spec)}}),
        );
    }
    if legend.len() > 1 {
        opt.insert("legend".into(), json!({"data":legend}));
    }
    opt.insert("tooltip".into(), tooltip_config(spec, "item"));
    opt.insert(
        "globe".into(),
        json!({
            "baseColor": if dark { "#243552" } else { "#BFD3E6" },
            "shading": "lambert",
            "environment": "none",
            "globeRadius": 90,
            "light": {
                "main": {"intensity": if dark { 1.4 } else { 1.1 }, "shadow": false, "alpha": 35, "beta": 30},
                "ambient": {"intensity": if dark { 0.35 } else { 0.6 }}
            },
            "atmosphere": {"show": true, "offset": 4, "color": if dark { "#4F8FE0" } else { "#9CC4EC" }, "glowPower": 5, "innerGlowPower": 2},
            "postEffect": {"enable": false}
        }),
    );
    opt.insert("series".into(), Value::Array(series));
}
