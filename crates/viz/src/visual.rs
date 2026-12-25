//! Custom visual types: a JSON definition (named slots + an ECharts option template) that turns a
//! `mark: custom` chart into a reusable chart type.
//!
//! Data contract: the chart query selects every filled slot's field `AS "<slot id>"` (aggregates
//! applied, grouped by the non-aggregated slots), and the template reads the columns by slot id
//! through `dataset.source` + series `encode`.
//!
//! Template placeholders (strings anywhere in `option`):
//! - `{{slot.<id>}}`: the slot's display title (encoding title, else field, else slot label);
//! - `{{theme.<key>}}`: theme-aware colours (`text`, `muted`, `axis`, `grid`, `surface`, `accent`,
//!   `accent2`, `positive`, `negative`, `neutral`);
//! - inside a series marked `"kalqRepeat": "row"` (expanded once per data row, at most
//!   [`MAX_REPEAT`] rows): `{{row.<column>}}`. A string that is exactly one row placeholder becomes
//!   the raw value (number stays a number).
//!
//! Optional `derive` steps add computed columns in Rust after the query (`waterfall`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::spec::{Aggregate, ChartSpec, DataTable, Encoding, SortOrder};
use crate::sql::{measure_expr, quote_ident};

/// Rows a `kalqRepeat` series template is expanded for.
pub const MAX_REPEAT: usize = 200;
/// Largest accepted serialized definition.
pub const MAX_DEF_BYTES: usize = 256 * 1024;

/// What a slot accepts (a hint for the builder's field pickers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    Number,
    Category,
    Time,
    Geo,
    Any,
}

/// One named input of a visual type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualSlot {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub kind: SlotKind,
    #[serde(default)]
    pub required: bool,
    /// Default aggregate when the chart's encoding does not set one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate: Option<Aggregate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl VisualSlot {
    /// Human label (falls back to the id).
    pub fn display_label(&self) -> &str {
        if self.label.trim().is_empty() {
            &self.id
        } else {
            &self.label
        }
    }
}

/// Computed columns added after the query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Derive {
    /// Adds `wf_base`, `wf_up`, `wf_down`, `wf_total` (stacked-bar waterfall) from a running total
    /// of `value`; appends a total row labelled `total` (in the `category` column) when set.
    Waterfall {
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total: Option<String>,
    },
}

/// A custom visual type definition (`visuals/<name>.json` or a built-in).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualDef {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub slots: Vec<VisualSlot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derive: Vec<Derive>,
    pub option: Value,
    /// Shipped with Kalq (read-only). Always serialized; ignored on input for project files.
    #[serde(default)]
    pub builtin: bool,
}

fn default_group() -> String {
    "Custom".into()
}

const BUILTIN_SOURCES: [&str; 4] = [
    include_str!("../assets/visuals/waterfall.json"),
    include_str!("../assets/visuals/dumbbell.json"),
    include_str!("../assets/visuals/lollipop.json"),
    include_str!("../assets/visuals/slope.json"),
];

/// The read-only visual types embedded in the binary.
pub fn builtin_visuals() -> Vec<VisualDef> {
    BUILTIN_SOURCES
        .iter()
        .filter_map(|src| serde_json::from_str::<VisualDef>(src).ok())
        .map(|mut d| {
            d.builtin = true;
            d
        })
        .collect()
}

/// A built-in visual type by name.
pub fn builtin_visual(name: &str) -> Option<VisualDef> {
    builtin_visuals().into_iter().find(|d| d.name == name)
}

/// `^[a-z][a-z0-9_-]{0,40}$`
pub fn valid_visual_name(name: &str) -> bool {
    valid_ident(name, true)
}

fn valid_ident(s: &str, dash: bool) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && s.len() <= 41
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || (dash && c == '-'))
}

/// Rejects strings that could execute script when a renderer treats them as HTML.
fn unsafe_text(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    if l.contains("<script") || l.contains("javascript:") {
        return true;
    }
    // Inline event handlers (`onerror=`) only matter inside markup.
    if l.contains('<') {
        let b = l.as_bytes();
        for i in 0..b.len().saturating_sub(2) {
            if b[i] == b'o' && b[i + 1] == b'n' && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
                let mut j = i + 2;
                while j < b.len() && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j > i + 2 && j < b.len() && b[j] == b'=' {
                    return true;
                }
            }
        }
    }
    false
}

fn walk_strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|v| walk_strings(v, out)),
        Value::Object(o) => o.iter().for_each(|(k, v)| {
            out.push(k);
            walk_strings(v, out)
        }),
        _ => {}
    }
}

impl VisualDef {
    /// Validate a definition (optionally against the name in its path).
    pub fn validate(&self, expected_name: Option<&str>) -> Result<(), String> {
        if !valid_visual_name(&self.name) {
            return Err(
                "visual name must match ^[a-z][a-z0-9_-]{0,40}$ (lowercase letters, digits, '_' or '-')"
                    .into(),
            );
        }
        if let Some(expected) = expected_name {
            if expected != self.name {
                return Err(format!(
                    "visual name '{}' does not match the path name '{expected}'",
                    self.name
                ));
            }
        }
        if self.slots.is_empty() {
            return Err("a visual needs at least one slot".into());
        }
        let mut ids = BTreeSet::new();
        for slot in &self.slots {
            if !valid_ident(&slot.id, false) {
                return Err(format!(
                    "slot id '{}' must match ^[a-z][a-z0-9_]{{0,40}}$",
                    slot.id
                ));
            }
            if !ids.insert(slot.id.as_str()) {
                return Err(format!("duplicate slot id '{}'", slot.id));
            }
        }
        if !self.option.is_object() {
            return Err("option must be a JSON object (an ECharts option)".into());
        }
        let size = serde_json::to_string(self).map(|s| s.len()).unwrap_or(0);
        if size > MAX_DEF_BYTES {
            return Err(format!("visual definition is too large ({size} bytes)"));
        }
        let mut strings = vec![
            self.name.as_str(),
            self.label.as_str(),
            self.description.as_str(),
            self.group.as_str(),
        ];
        for slot in &self.slots {
            strings.push(&slot.label);
            if let Some(d) = &slot.description {
                strings.push(d);
            }
        }
        walk_strings(&self.option, &mut strings);
        if strings.iter().any(|s| unsafe_text(s)) {
            return Err("visual contains script content (<script, javascript: or on…= handlers are not allowed)".into());
        }
        if let Some(icon) = &self.icon {
            let l = icon.trim_start().to_ascii_lowercase();
            if !l.starts_with("<svg")
                || unsafe_text(icon)
                || l.contains("<foreignobject")
                || l.contains("<iframe")
                || l.contains("href")
            {
                return Err(
                    "icon must be a plain inline <svg> (no scripts, links or event handlers)"
                        .into(),
                );
            }
        }
        for d in &self.derive {
            let Derive::Waterfall {
                value, category, ..
            } = d;
            for id in std::iter::once(value).chain(category.iter()) {
                if !ids.contains(id.as_str()) {
                    return Err(format!("derive step references unknown slot '{id}'"));
                }
            }
        }
        Ok(())
    }

    /// Friendly error naming the first required slot left empty.
    pub fn check_slots(&self, slots: &BTreeMap<String, Encoding>) -> Result<(), String> {
        for slot in &self.slots {
            let filled = slots
                .get(&slot.id)
                .is_some_and(|e| !e.field.trim().is_empty());
            if slot.required && !filled {
                return Err(format!("Fill the {} slot", slot.display_label()));
            }
        }
        Ok(())
    }

    /// Filled slots with their effective encoding (slot default aggregate applied).
    fn filled<'a>(&'a self, spec: &'a ChartSpec) -> Vec<(&'a VisualSlot, Encoding)> {
        self.slots
            .iter()
            .filter_map(|slot| {
                let enc = spec.encodings.slots.get(&slot.id)?;
                if enc.field.trim().is_empty() {
                    return None;
                }
                let mut enc = enc.clone();
                if !enc.is_aggregated() {
                    if let Some(agg) = slot.aggregate {
                        enc.aggregate = agg;
                    }
                }
                Some((slot, enc))
            })
            .collect()
    }
}

/// DuckDB SQL for a custom visual: each filled slot `AS "<slot id>"`.
pub fn visual_sql(spec: &ChartSpec, def: &VisualDef, relation: &str, max_marks: usize) -> String {
    let filled = def.filled(spec);
    let rel = quote_ident(relation);
    if filled.is_empty() {
        let limit = if max_marks > 0 {
            format!(" LIMIT {max_marks}")
        } else {
            String::new()
        };
        return format!("SELECT * FROM {rel}{limit}");
    }
    let any_agg = filled.iter().any(|(_, e)| e.is_aggregated());
    let mut select = Vec::new();
    let mut group = Vec::new();
    for (i, (slot, enc)) in filled.iter().enumerate() {
        select.push(format!(
            "{} AS {}",
            measure_expr(enc),
            quote_ident(&slot.id)
        ));
        if any_agg && !enc.is_aggregated() {
            group.push((i + 1).to_string());
        }
    }
    let mut sql = format!("SELECT {} FROM {rel}", select.join(", "));
    if !group.is_empty() {
        sql.push_str(&format!(" GROUP BY {}", group.join(", ")));
    }
    let mut order: Vec<String> = filled
        .iter()
        .filter_map(|(slot, enc)| {
            enc.sort.filter(|s| *s != SortOrder::Data).map(|s| {
                let dir = if s == SortOrder::Desc { "DESC" } else { "ASC" };
                format!("{} {dir}", quote_ident(&slot.id))
            })
        })
        .collect();
    if order.is_empty() {
        if let Some((slot, _)) = filled.iter().find(|(s, e)| {
            matches!(
                s.kind,
                crate::visual::SlotKind::Category | crate::visual::SlotKind::Time
            ) && !(any_agg && e.is_aggregated())
        }) {
            order.push(format!("{} ASC", quote_ident(&slot.id)));
        }
    }
    if !order.is_empty() {
        sql.push_str(&format!(" ORDER BY {}", order.join(", ")));
    }
    if max_marks > 0 {
        sql.push_str(&format!(" LIMIT {max_marks}"));
    }
    sql
}

fn theme_tokens(dark: bool) -> BTreeMap<&'static str, &'static str> {
    let pairs: [(&str, &str, &str); 10] = [
        ("text", "#334155", "#dce2ed"),
        ("muted", "#64748b", "#94a3b8"),
        ("axis", "#cbd5e1", "#475569"),
        ("grid", "#e2e8f0", "#283244"),
        ("surface", "#ffffff", "#18202d"),
        ("accent", "#3A6FB0", "#6DB0F4"),
        ("accent2", "#E39A35", "#F0B45A"),
        ("positive", "#2C9E83", "#4FC3A1"),
        ("negative", "#C95A49", "#F28979"),
        ("neutral", "#94a3b8", "#64748b"),
    ];
    pairs
        .into_iter()
        .map(|(k, l, d)| (k, if dark { d } else { l }))
        .collect()
}

fn label_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Replace `{{ns.key}}` placeholders in every string. `lookup(ns, key)` returns the value; a string
/// made of exactly one placeholder takes the raw value, otherwise it is interpolated as text with
/// `<`/`>` neutralised (the text may end up in an HTML tooltip).
fn substitute(v: &mut Value, lookup: &dyn Fn(&str, &str) -> Option<Value>) {
    match v {
        Value::String(s) => {
            if !s.contains("{{") {
                return;
            }
            let t = s.trim();
            if t.starts_with("{{") && t.ends_with("}}") && t.matches("{{").count() == 1 {
                let inner = &t[2..t.len() - 2];
                if let Some((ns, key)) = inner.trim().split_once('.') {
                    if let Some(val) = lookup(ns, key) {
                        *v = val;
                        return;
                    }
                }
            }
            let mut out = String::with_capacity(s.len());
            let mut rest = s.as_str();
            while let Some(start) = rest.find("{{") {
                out.push_str(&rest[..start]);
                let after = &rest[start + 2..];
                let Some(end) = after.find("}}") else {
                    out.push_str(&rest[start..]);
                    rest = "";
                    break;
                };
                let inner = after[..end].trim();
                match inner.split_once('.').and_then(|(ns, key)| lookup(ns, key)) {
                    Some(val) => out.push_str(&label_of(&val).replace('<', "‹").replace('>', "›")),
                    None => out.push_str(&rest[start..start + 2 + end + 2]),
                }
                rest = &after[end + 2..];
            }
            out.push_str(rest);
            *s = out;
        }
        Value::Array(a) => a.iter_mut().for_each(|v| substitute(v, lookup)),
        Value::Object(o) => o.values_mut().for_each(|v| substitute(v, lookup)),
        _ => {}
    }
}

fn apply_derive(def: &VisualDef, data: &DataTable) -> DataTable {
    let mut out = data.clone();
    for step in &def.derive {
        let Derive::Waterfall {
            value,
            category,
            total,
        } = step;
        let Some(vi) = out.col_index(value) else {
            continue;
        };
        let ci = category.as_deref().and_then(|c| out.col_index(c));
        let mut running = 0.0;
        for row in &mut out.rows {
            let v = row.get(vi).and_then(Value::as_f64).unwrap_or(0.0);
            let (base, up, down) = if v >= 0.0 {
                (running, json!(v), Value::Null)
            } else {
                (running + v, Value::Null, json!(-v))
            };
            running += v;
            row.extend([json!(base), up, down, Value::Null]);
        }
        let width = out.columns.len();
        out.columns
            .extend(["wf_base", "wf_up", "wf_down", "wf_total"].map(String::from));
        if let Some(label) = total {
            let mut row = vec![Value::Null; width];
            if let Some(ci) = ci {
                row[ci] = json!(label);
            }
            row[vi] = json!(running);
            row.extend([json!(0), Value::Null, Value::Null, json!(running)]);
            out.rows.push(row);
        }
    }
    out
}

fn expand_repeats(option: &mut Value, data: &DataTable) {
    let Some(series) = option.get_mut("series").and_then(Value::as_array_mut) else {
        return;
    };
    let mut expanded = Vec::with_capacity(series.len());
    for s in series.drain(..) {
        let repeat = s.get("kalqRepeat").and_then(Value::as_str) == Some("row");
        if !repeat {
            expanded.push(s);
            continue;
        }
        for row in data.rows.iter().take(MAX_REPEAT) {
            let mut one = s.clone();
            if let Some(o) = one.as_object_mut() {
                o.remove("kalqRepeat");
            }
            substitute(&mut one, &|ns, key| {
                (ns == "row")
                    .then(|| data.col_index(key).and_then(|i| row.get(i)).cloned())
                    .flatten()
            });
            expanded.push(one);
        }
    }
    *series = expanded;
}

/// Render a custom visual's option for `data` (columns named by slot id).
pub fn visual_option(spec: &ChartSpec, def: &VisualDef, data: &DataTable) -> Value {
    let dark = spec.theme == crate::spec::Theme::Dark;
    let data = apply_derive(def, data);
    let mut option = if def.option.is_object() {
        def.option.clone()
    } else {
        json!({})
    };
    expand_repeats(&mut option, &data);
    let titles: BTreeMap<&str, String> = def
        .slots
        .iter()
        .map(|slot| {
            let title = spec
                .encodings
                .slots
                .get(&slot.id)
                .filter(|e| !e.field.trim().is_empty())
                .map(|e| e.display_title().to_string())
                .unwrap_or_else(|| slot.display_label().to_string());
            (slot.id.as_str(), title)
        })
        .collect();
    let tokens = theme_tokens(dark);
    substitute(&mut option, &|ns, key| match ns {
        "slot" => titles.get(key).map(|t| json!(t)),
        "theme" => tokens.get(key).map(|t| json!(t)),
        _ => None,
    });
    let mut source = vec![json!(data.columns)];
    source.extend(data.rows.iter().map(|r| json!(r)));
    let o = option.as_object_mut().expect("object option");
    let mut dataset = match o.remove("dataset") {
        Some(Value::Object(d)) => d,
        _ => Map::new(),
    };
    dataset.insert("source".into(), json!(source));
    o.insert("dataset".into(), Value::Object(dataset));
    o.entry("color")
        .or_insert_with(|| json!(crate::echarts::categorical_palette(spec.palette.as_deref())));
    o.entry("backgroundColor").or_insert(json!("transparent"));
    o.entry("animationDuration").or_insert(json!(450));
    let text = tokens["text"];
    let style = o.entry("textStyle").or_insert_with(|| json!({}));
    if let Some(st) = style.as_object_mut() {
        st.entry("fontFamily").or_insert(json!(
            "Inter, -apple-system, BlinkMacSystemFont, sans-serif"
        ));
        st.entry("color").or_insert(json!(text));
    }
    if let Some(t) = &spec.title {
        let title = o.entry("title").or_insert_with(|| json!({}));
        if title.is_object() {
            title["text"] = json!(t);
            if let Some(sub) = &spec.subtitle {
                title["subtext"] = json!(sub);
            }
            if title.get("textStyle").is_none() {
                title["textStyle"] = json!({"color": text, "fontSize": 14, "fontWeight": 600});
            }
        }
    }
    if let Some(tt) = o.get_mut("tooltip").filter(|t| t.is_object()) {
        let tm = tt.as_object_mut().expect("tooltip object");
        tm.entry("backgroundColor")
            .or_insert(json!(if dark { "#18202d" } else { "#ffffff" }));
        tm.entry("borderColor")
            .or_insert(json!(if dark { "#334155" } else { "#e2e8f0" }));
        tm.entry("textStyle")
            .or_insert(json!({"fontSize": 12, "color": text}));
        tm.entry("extraCssText").or_insert(json!(
            "box-shadow:0 8px 28px rgba(15,23,42,.12);border-radius:8px"
        ));
    }
    option
}
