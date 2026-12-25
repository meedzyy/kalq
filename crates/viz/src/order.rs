//! Row order is a rendering concern. Query rows and accessible table previews keep their order.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use serde_json::{Number, Value};

use crate::spec::{ChartSpec, DataTable, Encoding, Mark, SortOrder};

/// One ordered result column declared by a Kalq query builder.
/// `Data` indicates that the query orders distinct values by a separate rank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortTerm {
    pub field: String,
    pub direction: SortOrder,
}

pub(crate) fn value_as_label(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn number_cmp(a: &Number, b: &Number) -> Ordering {
    fn integer(n: &Number) -> Option<i128> {
        n.as_i64()
            .map(i128::from)
            .or_else(|| n.as_u64().map(i128::from))
    }

    fn int_float(i: i128, f: f64) -> Ordering {
        // The integer inputs are at most 64 bits. The wider conversion permits an
        // exact comparison even where the float spacing exceeds one.
        i.cmp(&(f as i128))
            .then_with(|| 0.0.partial_cmp(&f.fract()).unwrap_or(Ordering::Equal))
    }

    match (integer(a), integer(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(a), None) => int_float(a, b.as_f64().unwrap_or_default()),
        (None, Some(b)) => int_float(b, a.as_f64().unwrap_or_default()).reverse(),
        (None, None) => a
            .as_f64()
            .partial_cmp(&b.as_f64())
            .unwrap_or(Ordering::Equal),
    }
}

fn value_kind(value: &Value) -> u8 {
    match value {
        Value::Bool(_) => 0,
        Value::Number(_) => 1,
        Value::String(_) => 2,
        Value::Array(_) => 3,
        Value::Object(_) => 4,
        Value::Null => 5,
    }
}

pub(crate) fn compare(a: &Value, b: &Value, direction: SortOrder) -> Ordering {
    // DataTable contains JSON values. Non-finite numbers enter as null.
    if a.is_null() || b.is_null() {
        return a.is_null().cmp(&b.is_null());
    }
    let order = match (a, b) {
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Number(a), Value::Number(b)) => number_cmp(a, b),
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Array(_), Value::Array(_)) | (Value::Object(_), Value::Object(_)) => {
            a.to_string().cmp(&b.to_string())
        }
        _ => value_kind(a).cmp(&value_kind(b)),
    };
    if direction == SortOrder::Desc {
        order.reverse()
    } else {
        order
    }
}

pub(crate) fn index(data: &DataTable, field: &str) -> Option<usize> {
    let field = if field.is_empty() || field == "*" {
        "count"
    } else {
        field
    };
    data.col_index(field)
        .or_else(|| data.col_index_ignore_case(field))
}

fn distinct_values(data: &DataTable, column: usize) -> Vec<(String, &Value)> {
    let mut seen = HashSet::new();
    data.rows
        .iter()
        .filter_map(|row| {
            let value = row.get(column)?;
            let label = value_as_label(value);
            if seen.contains(&label) {
                return None;
            }
            seen.insert(label.clone());
            Some((label, value))
        })
        .collect()
}

pub(crate) fn unique_labels(data: &DataTable, column: usize) -> Vec<String> {
    distinct_values(data, column)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

#[derive(Default)]
pub(crate) struct GroupOrder {
    incoming: HashMap<usize, HashMap<String, usize>>,
    pub(crate) shape_slots: HashMap<String, usize>,
}

impl GroupOrder {
    pub(crate) fn new(
        spec: &ChartSpec,
        data: &DataTable,
        intent: &[SortTerm],
        ordered: &DataTable,
    ) -> Self {
        let e = &spec.encodings;
        // Capture first appearance *before* position sorting. A generated top-N
        // colour rank belongs to the legend, independently of sparse x values.
        let mut incoming = HashMap::new();
        let axes_3d = matches!(spec.mark, Mark::Bar3d | Mark::Scatter3d | Mark::Line3d);
        // Heatmap x and y are both category axes built from labels.
        let label_axes = axes_3d || spec.mark == Mark::Heatmap;
        for enc in [
            e.color.as_ref(),
            e.shape.as_ref(),
            e.facet_row.as_ref(),
            e.facet_col.as_ref(),
            e.time.as_ref(),
            e.y.as_ref()
                .filter(|_| label_axes || (spec.mark == Mark::Ridgeline && e.color.is_none())),
            e.x.as_ref().filter(|_| label_axes),
            e.z.as_ref().filter(|_| axes_3d),
        ]
        .into_iter()
        .flatten()
        .filter(|enc| enc.sort == Some(SortOrder::Data))
        {
            if let Some(i) = index(data, &enc.field) {
                incoming.entry(i).or_insert_with(|| incoming_ranks(data, i));
            }
        }
        let color = e
            .color
            .as_ref()
            .filter(|enc| enc.sort.is_none())
            .and_then(|enc| index(data, &enc.field));
        if let Some(i) = color.filter(|&i| generated_rank(data, intent) == Some(i)) {
            incoming.entry(i).or_insert_with(|| incoming_ranks(data, i));
        }
        let mut groups = Self {
            incoming,
            ..Self::default()
        };
        // Resolve point symbols once, before a panel or frame can omit a shape.
        if matches!(spec.mark, Mark::Scatter | Mark::Bubble) {
            if let Some(enc) = &e.shape {
                if let Some(i) = index(ordered, &enc.field) {
                    groups.shape_slots = groups
                        .labels(ordered, i, Some(enc))
                        .into_iter()
                        .enumerate()
                        .map(|(slot, label)| (label, slot))
                        .collect();
                }
            }
        }
        groups
    }

    /// Explicit group directives apply globally, including groups that enter at a later x.
    pub(crate) fn labels(
        &self,
        data: &DataTable,
        column: usize,
        encoding: Option<&Encoding>,
    ) -> Vec<String> {
        self.ordered_labels(data, column, encoding.and_then(|e| e.sort))
    }

    pub(crate) fn ordered_labels(
        &self,
        data: &DataTable,
        column: usize,
        sort: Option<SortOrder>,
    ) -> Vec<String> {
        let mut values = distinct_values(data, column);
        match sort {
            None | Some(SortOrder::Data) => {
                if let Some(ranks) = self.incoming.get(&column) {
                    values
                        .sort_by_key(|(label, _)| ranks.get(label).copied().unwrap_or(usize::MAX));
                }
            }
            Some(direction) => {
                values.sort_by(|(la, a), (lb, b)| compare(a, b, direction).then_with(|| la.cmp(lb)))
            }
        }
        values.into_iter().map(|(label, _)| label).collect()
    }
}

// Only the generated top-N query emits a leading Data term. Its distinct
// labels have already been ranked by SQL, including the final folded bucket.
fn generated_rank(data: &DataTable, intent: &[SortTerm]) -> Option<usize> {
    intent
        .first()
        .filter(|term| term.direction == SortOrder::Data)
        .and_then(|term| index(data, &term.field))
}

fn incoming_ranks(data: &DataTable, column: usize) -> HashMap<String, usize> {
    unique_labels(data, column)
        .into_iter()
        .enumerate()
        .map(|(i, label)| (label, i))
        .collect()
}

fn row_value(data: &DataTable, row: usize, column: usize) -> &Value {
    data.rows[row].get(column).unwrap_or(&Value::Null)
}

enum Key {
    Column(usize, SortOrder),
    Rank(Vec<usize>),
}

fn rank_key(data: &DataTable, column: usize, ranks: &HashMap<String, usize>) -> Key {
    Key::Rank(
        (0..data.len())
            .map(|row| {
                let label = value_as_label(row_value(data, row, column));
                ranks.get(&label).copied().unwrap_or(usize::MAX)
            })
            .collect(),
    )
}

// Uniform ISO dates, years, months and quarters sort lexically. Mixed
// category labels and explicit data order must retain their incoming runs.
fn date_positions(data: &DataTable, x: usize) -> bool {
    #[derive(PartialEq, Eq, Clone, Copy)]
    enum Period {
        Year,
        Quarter,
        Month,
        Day,
    }

    fn period(text: &str) -> Option<Period> {
        let (date, timestamp) = match text.split_once(['T', ' ']) {
            Some((date, _)) => (date, true),
            None => (text, false),
        };
        let year = date.get(..4)?;
        if !year.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let tail = &date.as_bytes()[4..];
        match tail {
            [] if !timestamp => Some(Period::Year),
            [b'-', b'Q', b'1'..=b'4'] if !timestamp => Some(Period::Quarter),
            [b'-', m, n, rest @ ..]
                if matches!((m, n), (b'0', b'1'..=b'9') | (b'1', b'0'..=b'2')) =>
            {
                match rest {
                    [] if !timestamp => Some(Period::Month),
                    [b'-', b'0', b'1'..=b'9']
                    | [b'-', b'1'..=b'2', b'0'..=b'9']
                    | [b'-', b'3', b'0'..=b'1'] => Some(Period::Day),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    let mut shape = None;
    for value in data
        .rows
        .iter()
        .filter_map(|row| row.get(x))
        .filter(|v| !v.is_null())
    {
        let Some(kind) = value.as_str().and_then(period) else {
            return false;
        };
        if shape.replace(kind).is_some_and(|prior| prior != kind) {
            return false;
        }
    }
    shape.is_some()
}

/// Preserve a categorical axis's input runs. If the numeric y values form a
/// monotone ranking with one value per category, use that value for the rank so
/// that different categories at the same rank can exchange positions.
fn category_key(data: &DataTable, x: usize, y: Option<usize>) -> Option<Key> {
    if !data
        .rows
        .iter()
        .any(|r| r.get(x).is_some_and(Value::is_string))
    {
        return None;
    }

    let mut ranks = HashMap::new();
    let mut previous = None;
    let mut runs = Vec::new();
    for row in 0..data.len() {
        let label = value_as_label(row_value(data, row, x));
        if previous.as_ref() == Some(&label) {
            continue;
        }
        if ranks.insert(label.clone(), runs.len()).is_some() {
            return None;
        }
        runs.push(row);
        previous = Some(label);
    }

    if let Some(y) = y {
        let metric = |row| row_value(data, row, y);
        let numeric_runs = (0..data.len()).all(|row| {
            (metric(row).is_number() || metric(row).is_null())
                && (row == 0
                    || row_value(data, row, x) != row_value(data, row - 1, x)
                    || compare(metric(row), metric(row - 1), SortOrder::Asc).is_eq())
        });
        if numeric_runs {
            // Infer a rank only for monotone non-null values with a null block
            // at one end. Keep that block where the author put it. Adjacent
            // equal metrics share one rank, then x breaks ties (also for null).
            let leading = runs
                .iter()
                .take_while(|&&row| metric(row).is_null())
                .count();
            let rest = &runs[leading..];
            if (leading == 0 || rest.iter().all(|&row| !metric(row).is_null()))
                && [SortOrder::Asc, SortOrder::Desc]
                    .into_iter()
                    .any(|direction| {
                        rest.windows(2)
                            .all(|r| !compare(metric(r[0]), metric(r[1]), direction).is_gt())
                    })
            {
                let mut rank = 0;
                return Some(Key::Rank(
                    (0..data.len())
                        .map(|row| {
                            if row > 0
                                && !compare(metric(row - 1), metric(row), SortOrder::Asc).is_eq()
                            {
                                rank += 1;
                            }
                            rank
                        })
                        .collect(),
                ));
            }
        }
    }
    Some(rank_key(data, x, &ranks))
}

fn compare_row_representation(a: &[Value], b: &[Value], fields: usize) -> Ordering {
    a.iter()
        .zip(b)
        .enumerate()
        .map(|(column, (a, b))| {
            if column >= fields {
                let order = compare(a, b, SortOrder::Asc);
                if !order.is_eq() {
                    return order;
                }
            }
            match (a, b) {
                (Value::Number(a), Value::Number(b)) => {
                    a.is_f64().cmp(&b.is_f64()).then_with(|| {
                        if a.is_f64() && b.is_f64() {
                            a.as_f64()
                                .unwrap_or_default()
                                .total_cmp(&b.as_f64().unwrap_or_default())
                        } else {
                            Ordering::Equal
                        }
                    })
                }
                _ => Ordering::Equal,
            }
        })
        .find(|o| !o.is_eq())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

pub(crate) fn canonical_rows(
    spec: &ChartSpec,
    data: &DataTable,
    intent: &[SortTerm],
) -> Option<DataTable> {
    let e = &spec.encodings;
    let items = matches!(
        spec.mark,
        Mark::Pie | Mark::Donut | Mark::Funnel | Mark::Sankey
    );
    let supported = items
        || matches!(
            spec.mark,
            Mark::Bar
                | Mark::Line
                | Mark::Area
                | Mark::PolarLine
                | Mark::PolarBar
                | Mark::Scatter
                | Mark::Bubble
                | Mark::Radar
                | Mark::Scatter3d
                | Mark::Bar3d
                | Mark::Surface3d
                | Mark::Parallel
                | Mark::ScatterMatrix
                | Mark::Ridgeline
                | Mark::Globe
                | Mark::Line3d
                | Mark::Choropleth
                | Mark::GeoScatter
                | Mark::Heatmap
                | Mark::BarRace
                | Mark::Treemap
                | Mark::Calendar
        );
    if data.len() < 2
        || (!supported && e.time.is_none() && e.facet_row.is_none() && e.facet_col.is_none())
    {
        return None;
    }

    let enc_index = |enc: Option<&Encoding>| enc.and_then(|enc| index(data, &enc.field));
    let positional_x = matches!(
        spec.mark,
        Mark::Bar
            | Mark::Line
            | Mark::Area
            | Mark::Scatter
            | Mark::Bubble
            | Mark::Bar3d
            | Mark::Surface3d
            | Mark::Scatter3d
            | Mark::Line3d
            | Mark::Radar
            | Mark::Heatmap
            | Mark::Calendar
            | Mark::PolarBar
            | Mark::PolarLine
            | Mark::BarRace
    );
    let x =
        enc_index(e.x.as_ref()).or_else(|| (positional_x && !data.columns.is_empty()).then_some(0));
    let y =
        enc_index(e.y.as_ref()).or_else(|| (positional_x && data.columns.len() > 1).then_some(1));
    let time = enc_index(e.time.as_ref());

    let mut keys = Vec::new();
    let mut used = vec![false; data.columns.len()];
    let mut add = |keys: &mut Vec<Key>, column: Option<usize>, direction| {
        if let Some(i) = column {
            if !std::mem::replace(&mut used[i], true) {
                keys.push(if direction == SortOrder::Data {
                    rank_key(data, i, &incoming_ranks(data, i))
                } else {
                    Key::Column(i, direction)
                });
            }
        }
    };
    // Global label sorts are applied by GroupOrder. Keep position order independent
    // so an explicit legend directive cannot move axis categories or path points.
    let rank = generated_rank(data, intent);
    // A sector or link has no separate series legend to apply its rank.
    // Keep folded labels behind the winners even with a measure sort.
    if items && rank.is_some() && rank == enc_index(e.color.as_ref()) {
        let direction = e
            .color
            .as_ref()
            .and_then(|c| c.sort)
            .unwrap_or(SortOrder::Data);
        add(&mut keys, rank, direction);
    }
    for enc in [&e.time, &e.x, &e.y, &e.z].into_iter().flatten() {
        let column = enc_index(Some(enc));
        // Top-N on x outranks a secondary measure sort. Without this,
        // a large folded "Other" can jump to the front of the chart.
        let rank_x = rank.is_some() && rank == x && column == x;
        if let Some(direction) = enc.sort.or(rank_x.then_some(SortOrder::Data)) {
            add(&mut keys, column, direction);
        }
    }
    // Item marks have no positional axis to retain input runs. A link
    // can carry the ranked amount on size instead of y.
    if items {
        for enc in [&e.size, &e.color].into_iter().flatten() {
            if let Some(direction) = enc.sort {
                add(&mut keys, enc_index(Some(enc)), direction);
            }
        }
    }
    for term in intent {
        let column = index(data, &term.field);
        let explicit_group = [&e.color, &e.shape].into_iter().flatten().any(|enc| {
            (enc.sort == Some(term.direction) || term.direction == SortOrder::Data)
                && enc_index(Some(enc)) == column
        });
        if !explicit_group || column == x || column == y || column == time {
            add(&mut keys, column, term.direction);
        }
    }
    add(&mut keys, time, SortOrder::Asc);

    if let Some(x) = x {
        let preserve_runs = !items
            && intent.is_empty()
            && e.x.as_ref().is_none_or(|e| e.sort.is_none())
            && !matches!(
                spec.mark,
                Mark::BarRace
                    | Mark::Bar3d
                    | Mark::Scatter3d
                    | Mark::Surface3d
                    | Mark::Line3d
                    | Mark::Calendar
                    | Mark::PolarBar
                    | Mark::PolarLine
                    | Mark::Treemap
            )
            && !(matches!(spec.mark, Mark::Line | Mark::Area) && date_positions(data, x));
        if preserve_runs {
            let ranking_y = if spec.mark == Mark::Bar { y } else { None };
            keys.extend(category_key(data, x, ranking_y));
        }
        add(&mut keys, Some(x), SortOrder::Asc);
    }
    if spec.mark == Mark::Heatmap
        || (spec.mark == Mark::BarRace
            && y.is_some_and(|i| {
                data.rows
                    .iter()
                    .any(|r| r.get(i).is_some_and(Value::is_string))
            }))
    {
        add(&mut keys, y, SortOrder::Asc);
    }
    if spec.mark == Mark::Choropleth {
        add(&mut keys, enc_index(e.geo.as_ref()), SortOrder::Asc);
    }
    for enc in [
        e.color.as_ref(),
        e.shape.as_ref(),
        e.facet_row.as_ref(),
        e.facet_col.as_ref(),
        (spec.mark == Mark::Ridgeline)
            .then_some(e.y.as_ref())
            .flatten(),
    ]
    .into_iter()
    .flatten()
    {
        // Data group order is used for labels only. Within a group, points still follow x.
        let direction = enc
            .sort
            .filter(|d| *d != SortOrder::Data)
            .unwrap_or(SortOrder::Asc);
        add(&mut keys, enc_index(Some(enc)), direction);
    }
    for i in 0..data.columns.len() {
        add(&mut keys, Some(i), SortOrder::Asc);
    }

    let cmp = |a: usize, b: usize| {
        keys.iter()
            .map(|key| match key {
                Key::Column(column, direction) => compare(
                    row_value(data, a, *column),
                    row_value(data, b, *column),
                    *direction,
                ),
                Key::Rank(ranks) => ranks[a].cmp(&ranks[b]),
            })
            .find(|o| !o.is_eq())
            .unwrap_or_else(|| {
                // Distinguish numeric representations and absent cells after
                // all of the meaningful ordering keys compare equal.
                compare_row_representation(&data.rows[a], &data.rows[b], data.columns.len())
            })
    };
    if (1..data.len()).all(|i| !cmp(i - 1, i).is_gt()) {
        return None;
    }
    // Cache a homogeneous integer key once per row instead of decoding
    // two JSON numbers per comparison. Ties still use the entire key.
    let integers: Option<Vec<_>> = match keys.first() {
        Some(Key::Column(column, SortOrder::Asc)) => data
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| Some((row.get(*column)?.as_i64()?, i)))
            .collect(),
        _ => None,
    };
    let rows: Vec<_> = if let Some(mut pairs) = integers {
        pairs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| cmp(a.1, b.1)));
        pairs.into_iter().map(|(_, i)| i).collect()
    } else {
        let mut rows: Vec<_> = (0..data.len()).collect();
        rows.sort_by(|a, b| cmp(*a, *b));
        rows
    };
    Some(DataTable::new(
        data.columns.clone(),
        rows.into_iter().map(|i| data.rows[i].clone()).collect(),
    ))
}
