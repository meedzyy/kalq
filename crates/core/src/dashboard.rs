//! Dashboard YAML model. Inline specs remain JSON values to keep core independent of viz.
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dashboard {
    pub name: String,
    pub title: String,
    pub version: u32,
    pub theme: String,
    pub filters: Vec<DashboardFilter>,
    /// What-if / field parameters substituted into tile SQL, titles, formats and specs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<DashboardParameter>,
    pub cross_filter: bool,
    pub pages: Vec<DashboardPage>,
}
impl Default for Dashboard {
    fn default() -> Self {
        Self {
            name: String::new(),
            title: String::new(),
            version: 2,
            theme: "auto".into(),
            filters: vec![],
            parameters: vec![],
            cross_filter: true,
            pages: vec![],
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardFilter {
    pub id: String,
    pub field: String,
    pub label: String,
    pub kind: String,
    pub source: Option<String>,
    pub default: Value,
    pub scope: Value,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardPage {
    pub id: String,
    pub title: String,
    pub columns: u32,
    /// Drill-through target: not shown as a tab.
    #[serde(skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// Show a back button (returns to the page the viewer drilled from).
    #[serde(skip_serializing_if = "is_false")]
    pub back: bool,
    pub tiles: Vec<DashboardTile>,
}
fn is_false(b: &bool) -> bool {
    !*b
}
impl Default for DashboardPage {
    fn default() -> Self {
        Self {
            id: "main".into(),
            title: String::new(),
            columns: 12,
            hidden: false,
            back: false,
            tiles: vec![],
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardTile {
    pub id: String,
    pub kind: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub title: Option<String>,
    pub sql: Option<String>,
    pub chart: Option<String>,
    pub spec: Option<Value>,
    pub markdown: Option<String>,
    pub filter: Option<String>,
    pub format: BTreeMap<String, Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
/// Interaction modes a tile accepts from cross-filter clicks (`interactions` in tile YAML).
const INTERACTION_MODES: [&str; 3] = ["filter", "highlight", "none"];
/// `interactions: {"*": mode, "<source tile id>": mode}`; missing means `filter`.
fn validate_interactions(t: &DashboardTile) -> Result<()> {
    let Some(v) = t.extra.get("interactions") else {
        return Ok(());
    };
    let map = v.as_object().ok_or_else(|| {
        crate::Error::Invalid(format!(
            "tile '{}': interactions must map a source tile id (or \"*\") to filter, highlight or none",
            t.id
        ))
    })?;
    for (source, mode) in map {
        if !mode
            .as_str()
            .is_some_and(|m| INTERACTION_MODES.contains(&m))
        {
            return Err(crate::Error::Invalid(format!(
                "tile '{}': interaction for '{source}' is {mode}; use filter, highlight or none",
                t.id
            )));
        }
    }
    Ok(())
}
impl Dashboard {
    pub fn from_yaml(text: &str) -> Result<Self> {
        let value: serde_yaml::Value = serde_yaml::from_str(text)?;
        let legacy = if value.is_sequence() {
            Some(value.clone())
        } else {
            value.get("charts").cloned()
        };
        if let Some(v) = legacy {
            let names: Vec<String> = serde_yaml::from_value(v)?;
            let tiles = names
                .into_iter()
                .enumerate()
                .map(|(i, n)| DashboardTile {
                    id: format!("tile_{}", i + 1),
                    kind: "chart".into(),
                    chart: Some(n),
                    x: (i as u32 % 2) * 6,
                    y: (i as u32 / 2) * 5,
                    w: 6,
                    h: 5,
                    ..Default::default()
                })
                .collect();
            return Ok(Self {
                name: value
                    .get("name")
                    .and_then(serde_yaml::Value::as_str)
                    .unwrap_or("")
                    .into(),
                title: value
                    .get("title")
                    .and_then(serde_yaml::Value::as_str)
                    .unwrap_or("")
                    .into(),
                theme: value
                    .get("theme")
                    .and_then(serde_yaml::Value::as_str)
                    .unwrap_or("auto")
                    .into(),
                pages: vec![DashboardPage {
                    tiles,
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        let dashboard: Self = serde_yaml::from_value(value)?;
        dashboard.validate()?;
        Ok(dashboard)
    }
    pub fn validate(&self) -> Result<()> {
        use std::collections::BTreeSet;
        let invalid = |s: &str| crate::Error::Invalid(s.into());
        if self.version != 2 {
            return Err(invalid("dashboard version must be 2"));
        }
        if !matches!(self.theme.as_str(), "auto" | "light" | "dark") {
            return Err(invalid("dashboard theme must be auto, light or dark"));
        }
        let mut filters = BTreeSet::new();
        for f in &self.filters {
            if f.id.is_empty() || f.field.is_empty() || !filters.insert(&f.id) {
                return Err(invalid(
                    "filter ids must be nonempty and unique; field is required",
                ));
            }
        }
        let params = validate_parameters(&self.parameters)?;
        let page_ids: BTreeSet<&str> = self.pages.iter().map(|p| p.id.as_str()).collect();
        let mut pages = BTreeSet::new();
        for p in &self.pages {
            if p.id.is_empty() || p.columns == 0 || !pages.insert(&p.id) {
                return Err(invalid(
                    "page ids must be nonempty and unique; columns must be positive",
                ));
            }
            let mut tiles = BTreeSet::new();
            for t in &p.tiles {
                if t.id.is_empty() || !tiles.insert(&t.id) {
                    return Err(invalid(
                        "tile ids must be nonempty and unique within a page",
                    ));
                }
                validate_interactions(t)?;
                validate_tile_kind(t)?;
                validate_on_click(t, &params, &page_ids)?;
            }
        }
        Ok(())
    }
    pub fn to_yaml(&self) -> Result<String> {
        Ok(serde_yaml::to_string(self)?)
    }
    pub fn load(path: &std::path::Path) -> Result<Self> {
        Self::from_yaml(&std::fs::read_to_string(path)?)
    }
    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        self.validate()?;
        crate::atomic_write(path, self.to_yaml()?.as_bytes())
    }
}

// ------------------------------------------------------------------------------------------
// Parameters: `parameters:` in dashboard YAML.
// `values` are data values (substituted as quoted SQL literals); `options` are author-defined
// choices whose `value` is substituted raw (field parameters: column names / expressions).
// ------------------------------------------------------------------------------------------

/// One dashboard parameter. Unknown keys are rejected.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DashboardParameter {
    pub id: String,
    pub label: String,
    /// `select` (one value) or `multi` (a list, substituted as an SQL `IN` list).
    pub kind: String,
    /// `{sql: "..."}` (first column, in query order) or a literal list of scalars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<ParamOption>>,
    /// A value, a list (multi), or `"first"` / `"last"`.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub default: Value,
    /// Offer a play button that steps through the values (select only).
    #[serde(skip_serializing_if = "is_false")]
    pub play: bool,
    /// Most values a multi parameter may hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
}

/// An author-defined parameter choice. `value` is substituted into SQL as written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParamOption {
    pub label: String,
    pub value: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Text substituted for `{{id}}` (`sql`) and `{{id.label}}` (`label`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParamBinding {
    pub sql: String,
    pub label: String,
}

fn invalid(msg: String) -> crate::Error {
    crate::Error::Invalid(msg)
}
/// Message of an `Invalid` error without the "invalid project:" prefix.
pub fn invalid_message(e: crate::Error) -> String {
    match e {
        crate::Error::Invalid(m) => m,
        e => e.to_string(),
    }
}

/// Single-quoted SQL literal for a scalar; `None` for arrays/objects.
pub fn sql_literal(v: &Value) -> Option<String> {
    Some(match v {
        Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Null => "NULL".into(),
        _ => return None,
    })
}

/// Display text of a scalar (strings unquoted).
pub fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Lenient equality: identical JSON, or the same text (`"2020"` matches `2020`).
fn same(a: &Value, b: &Value) -> bool {
    a == b || (!a.is_array() && !a.is_object() && value_text(a) == value_text(b))
}

fn valid_param_id(id: &str) -> bool {
    let mut c = id.chars();
    c.next().is_some_and(|f| f.is_ascii_lowercase())
        && c.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

impl DashboardParameter {
    pub fn is_multi(&self) -> bool {
        self.kind == "multi"
    }
    /// SQL of `values: {sql: ...}`, if any.
    pub fn values_sql(&self) -> Option<&str> {
        self.values.as_ref()?.get("sql")?.as_str()
    }
    /// Allowed values known without running SQL (static list or option values).
    pub fn static_choices(&self) -> Option<Vec<Value>> {
        if let Some(o) = &self.options {
            return Some(o.iter().map(|o| o.value.clone()).collect());
        }
        self.values.as_ref()?.as_array().cloned()
    }
    /// `label`, or the id when no label is set.
    pub fn display_label(&self) -> &str {
        if self.label.is_empty() {
            &self.id
        } else {
            &self.label
        }
    }
    fn find<'a>(&self, allowed: &'a [Value], v: &Value) -> Result<&'a Value> {
        allowed.iter().find(|a| same(a, v)).ok_or_else(|| {
            invalid(format!(
                "parameter '{}': {} is not one of its allowed values",
                self.id,
                Value::to_string(v)
            ))
        })
    }
    /// Canonical default given the allowed values (`first`/`last` resolved; missing -> first
    /// value for select, empty list for multi).
    pub fn resolve_default(&self, allowed: &[Value]) -> Result<Value> {
        match &self.default {
            Value::Null if self.is_multi() => Ok(json!([])),
            Value::Null => Ok(allowed.first().cloned().unwrap_or(Value::Null)),
            Value::String(s)
                if (s == "first" || s == "last") && !allowed.iter().any(|a| same(a, &json!(s))) =>
            {
                let v = if s == "first" {
                    allowed.first()
                } else {
                    allowed.last()
                };
                let v = v.cloned().unwrap_or(Value::Null);
                Ok(if self.is_multi() { json!([v]) } else { v })
            }
            d => self
                .bind(allowed, Some(d))
                .map_err(|e| invalid(format!("default of {}", invalid_message(e)))),
        }
    }
    /// Validate a provided value against `allowed`, returning the canonical value
    /// (missing -> default). Multi parameters take a list (a scalar is a one-item list).
    pub fn bind(&self, allowed: &[Value], provided: Option<&Value>) -> Result<Value> {
        let Some(v) = provided.filter(|v| !v.is_null()) else {
            return self.resolve_default(allowed);
        };
        if self.is_multi() {
            let items = match v {
                Value::Array(a) => a.clone(),
                other => vec![other.clone()],
            };
            let max = self.max.unwrap_or(u32::MAX) as usize;
            if items.len() > max {
                return Err(invalid(format!(
                    "parameter '{}' takes at most {max} values",
                    self.id
                )));
            }
            let mut out: Vec<Value> = vec![];
            for i in &items {
                let c = self.find(allowed, i)?.clone();
                if !out.contains(&c) {
                    out.push(c)
                }
            }
            Ok(Value::Array(out))
        } else {
            if v.is_array() || v.is_object() {
                return Err(invalid(format!(
                    "parameter '{}' takes a single value",
                    self.id
                )));
            }
            Ok(self.find(allowed, v)?.clone())
        }
    }
    /// Option chosen for a (canonical) value, when the parameter has options.
    pub fn option_for(&self, v: &Value) -> Option<&ParamOption> {
        self.options.as_ref()?.iter().find(|o| same(&o.value, v))
    }
    /// Substitution text for a canonical value.
    pub fn binding(&self, v: &Value) -> ParamBinding {
        let one = |v: &Value| -> (String, String) {
            match self.option_for(v) {
                Some(o) => (value_text(&o.value), o.label.clone()),
                None => (
                    sql_literal(v).unwrap_or_else(|| "NULL".into()),
                    value_text(v),
                ),
            }
        };
        match v {
            Value::Array(items) => {
                let parts: Vec<_> = items.iter().map(one).collect();
                let sql: Vec<_> = parts.iter().map(|p| p.0.as_str()).collect();
                let label: Vec<_> = parts.iter().map(|p| p.1.as_str()).collect();
                let sql = if self.options.is_some() {
                    sql.join(", ")
                } else if sql.is_empty() {
                    "(NULL)".into()
                } else {
                    format!("({})", sql.join(","))
                };
                ParamBinding {
                    sql,
                    label: label.join(", "),
                }
            }
            v => {
                let (sql, label) = one(v);
                ParamBinding { sql, label }
            }
        }
    }
    fn validate(&self) -> Result<()> {
        let p = |m: String| invalid(format!("parameter '{}': {m}", self.id));
        if !valid_param_id(&self.id) {
            return Err(invalid(format!(
                "parameter id '{}' must match ^[a-z][a-z0-9_]*$ (lowercase letter first, then lowercase letters, digits or _)",
                self.id
            )));
        }
        if !matches!(self.kind.as_str(), "select" | "multi") {
            return Err(p(format!("kind '{}' must be select or multi", self.kind)));
        }
        match (&self.values, &self.options) {
            (Some(_), Some(_)) => return Err(p("give values or options, not both".into())),
            (None, None) => return Err(p("needs values ({sql: ...} or a list) or options".into())),
            (Some(Value::Array(a)), None) => {
                if a.is_empty() || a.iter().any(|v| v.is_array() || v.is_object()) {
                    return Err(p("values must be a nonempty list of scalars".into()));
                }
            }
            (Some(Value::Object(o)), None) => {
                if o.len() != 1 || !o.get("sql").is_some_and(Value::is_string) {
                    return Err(p("values must be {sql: \"SELECT ...\"} or a list".into()));
                }
            }
            (Some(_), None) => {
                return Err(p("values must be {sql: \"SELECT ...\"} or a list".into()))
            }
            (None, Some(o)) => {
                if o.is_empty() {
                    return Err(p("options must not be empty".into()));
                }
                for (i, opt) in o.iter().enumerate() {
                    if opt.label.is_empty()
                        || !matches!(
                            opt.value,
                            Value::String(_) | Value::Number(_) | Value::Bool(_)
                        )
                        || value_text(&opt.value).trim().is_empty()
                    {
                        return Err(p(format!(
                            "option {} needs a label and a nonempty scalar value",
                            i + 1
                        )));
                    }
                    if o[..i].iter().any(|x| same(&x.value, &opt.value)) {
                        return Err(p(format!(
                            "option value '{}' is repeated",
                            value_text(&opt.value)
                        )));
                    }
                }
            }
        }
        if let Some(max) = self.max {
            if !self.is_multi() {
                return Err(p("max applies to multi parameters only".into()));
            }
            if max == 0 {
                return Err(p("max must be at least 1".into()));
            }
        }
        if self.play && self.is_multi() {
            return Err(p("play applies to select parameters only".into()));
        }
        if let Some(allowed) = self.static_choices() {
            self.resolve_default(&allowed)?;
        } else if self.is_multi() && !matches!(self.default, Value::Array(_) | Value::Null) {
            return Err(p("a multi parameter's default must be a list".into()));
        } else if let Value::Array(a) = &self.default {
            if !self.is_multi() {
                return Err(p("a select parameter's default must be one value".into()));
            }
            if a.len() > self.max.unwrap_or(u32::MAX) as usize {
                return Err(p("default has more values than max".into()));
            }
        }
        Ok(())
    }
}

fn validate_parameters(
    params: &[DashboardParameter],
) -> Result<BTreeMap<&str, &DashboardParameter>> {
    let mut out = BTreeMap::new();
    for p in params {
        p.validate()?;
        if out.insert(p.id.as_str(), p).is_some() {
            return Err(invalid(format!("parameter id '{}' is repeated", p.id)));
        }
    }
    Ok(out)
}

/// Tile kinds with extra required keys: `rank` needs sql; `gallery` takes chart name lists.
fn validate_tile_kind(t: &DashboardTile) -> Result<()> {
    let e = |m: &str| invalid(format!("tile '{}': {m}", t.id));
    if let Some(l) = t.extra.get("limit") {
        if !l.as_u64().is_some_and(|n| n > 0) {
            return Err(e("limit must be a positive whole number"));
        }
    }
    let names = |v: &Value| {
        v.as_array()
            .is_some_and(|a| a.iter().all(|n| n.as_str().is_some_and(|s| !s.is_empty())))
    };
    match t.kind.as_str() {
        "rank" if t.sql.as_deref().is_none_or(|s| s.trim().is_empty()) => Err(e(
            "rank tiles need sql returning label, value[, sub] ordered by value descending",
        )),
        "gallery" => {
            if t.extra.get("charts").is_some_and(|v| !names(v)) {
                return Err(e("gallery charts must be a list of saved chart names"));
            }
            if let Some(g) = t.extra.get("groups") {
                let map_ok = |v: &Value| v.as_object().is_some_and(|m| m.values().all(names));
                let ok = map_ok(g)
                    || g.as_array().is_some_and(|a| {
                        a.iter()
                            .all(|x| map_ok(x) && x.as_object().is_some_and(|m| m.len() == 1))
                    });
                if !ok {
                    return Err(e(
                        "gallery groups must map a group label to a list of saved chart names (or be an ordered list of one-label maps)",
                    ));
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// `on_click`: `{set, value}` | `{set, from}` | `{drill, set?, from?|value?}`.
fn validate_on_click(
    t: &DashboardTile,
    params: &BTreeMap<&str, &DashboardParameter>,
    pages: &std::collections::BTreeSet<&str>,
) -> Result<()> {
    let Some(v) = t.extra.get("on_click") else {
        return Ok(());
    };
    let e = |m: String| invalid(format!("tile '{}' on_click: {m}", t.id));
    let o = v.as_object().ok_or_else(|| {
        e("must be {set: <parameter>, value: ...}, {set: <parameter>, from: name|<field>} or {drill: <page>, set: ..., from: ...}".into())
    })?;
    if let Some(k) = o
        .keys()
        .find(|k| !matches!(k.as_str(), "set" | "value" | "from" | "drill"))
    {
        return Err(e(format!(
            "unknown key '{k}' (use set, value, from, drill)"
        )));
    }
    if let Some(d) = o.get("drill") {
        let d = d.as_str().unwrap_or("");
        if !pages.contains(d) {
            return Err(e(format!("drill target page '{d}' does not exist")));
        }
    }
    match o.get("set") {
        None => {
            if o.get("drill").is_none() {
                return Err(e("needs set (a parameter id) or drill (a page id)".into()));
            }
            if o.contains_key("value") || o.contains_key("from") {
                return Err(e("value/from need set: <parameter>".into()));
            }
        }
        Some(s) => {
            let id = s.as_str().unwrap_or("");
            let p = params
                .get(id)
                .ok_or_else(|| e(format!("set names unknown parameter '{id}'")))?;
            match (o.get("value"), o.get("from")) {
                (Some(_), Some(_)) => return Err(e("give value or from, not both".into())),
                (None, None) => return Err(e("set needs value or from".into())),
                (None, Some(f)) => {
                    if !f.as_str().is_some_and(|f| !f.trim().is_empty()) {
                        return Err(e("from must be \"name\" or a field name".into()));
                    }
                }
                (Some(v), None) => {
                    if let Some(allowed) = p.static_choices() {
                        p.bind(&allowed, Some(v))
                            .map_err(|x| e(invalid_message(x)))?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Parameter ids referenced as `{{id}}` / `{{id.label}}` in `s`.
pub fn referenced_params(s: &str) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else { break };
        let inner = after[..j].trim();
        let id = inner.strip_suffix(".label").unwrap_or(inner);
        if valid_param_id(id) {
            out.insert(id.to_owned());
        }
        rest = &after[j + 2..];
    }
    out
}

/// Replace `{{id}}` with the binding's SQL text and `{{id.label}}` with its label, in one
/// left-to-right pass (substituted text is never re-scanned). Unknown ids are left as written.
pub fn substitute(s: &str, bindings: &BTreeMap<String, ParamBinding>) -> String {
    if !s.contains("{{") {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            out.push_str(&rest[i..]);
            return out;
        };
        let inner = after[..j].trim();
        let (id, label) = match inner.strip_suffix(".label") {
            Some(id) => (id, true),
            None => (inner, false),
        };
        match bindings.get(id) {
            Some(b) => out.push_str(if label { &b.label } else { &b.sql }),
            None => out.push_str(&rest[i..i + 2 + j + 2]),
        }
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    out
}

/// [`substitute`] applied to every string inside a JSON value.
pub fn substitute_value(v: &Value, bindings: &BTreeMap<String, ParamBinding>) -> Value {
    match v {
        Value::String(s) => Value::String(substitute(s, bindings)),
        Value::Array(a) => Value::Array(a.iter().map(|v| substitute_value(v, bindings)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), substitute_value(v, bindings)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Parameter ids referenced anywhere inside a JSON value.
pub fn referenced_params_value(v: &Value, out: &mut std::collections::BTreeSet<String>) {
    match v {
        Value::String(s) => out.extend(referenced_params(s)),
        Value::Array(a) => a.iter().for_each(|v| referenced_params_value(v, out)),
        Value::Object(o) => o.values().for_each(|v| referenced_params_value(v, out)),
        _ => {}
    }
}

impl DashboardTile {
    /// Parameter ids this tile's own fields reference (saved charts are checked by callers).
    pub fn referenced_params(&self) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        for s in [&self.title, &self.sql, &self.markdown]
            .into_iter()
            .flatten()
        {
            out.extend(referenced_params(s));
        }
        for v in self.format.values().chain(self.spec.iter()) {
            referenced_params_value(v, &mut out);
        }
        out
    }
    /// Copy with every parameter placeholder substituted (sql, title, markdown, format, spec).
    pub fn substituted(&self, bindings: &BTreeMap<String, ParamBinding>) -> Self {
        let mut t = self.clone();
        let sub = |s: &mut Option<String>| {
            if let Some(x) = s {
                *x = substitute(x, bindings)
            }
        };
        sub(&mut t.title);
        sub(&mut t.sql);
        sub(&mut t.markdown);
        for v in t.format.values_mut() {
            *v = substitute_value(v, bindings);
        }
        if let Some(s) = &mut t.spec {
            *s = substitute_value(s, bindings);
        }
        t
    }
}

#[cfg(test)]
mod param_tests {
    use super::*;
    const BASE: &str = r#"
parameters:
- {id: year, label: Year, kind: select, values: [2023, 2024, 2025], default: last, play: true}
- {id: metric, label: Indicator, kind: select, options: [{label: GDP, value: gdp_usd/1e9, format: {prefix: "$"}}, {label: Inflation, value: inflation}]}
- {id: countries, kind: multi, values: {sql: "SELECT country FROM t"}, default: [A, B], max: 3}
pages:
- id: main
  tiles:
  - {id: k, kind: kpi, sql: "SELECT 1 v", on_click: {set: metric, value: inflation}}
  - {id: m, kind: chart, sql: "SELECT 1", on_click: {drill: profile, set: country_x, from: name}}
- id: profile
  hidden: true
  back: true
  tiles: []
"#;
    fn parse(y: &str) -> Result<Dashboard> {
        Dashboard::from_yaml(y)
    }
    #[test]
    fn validates_parameters_and_on_click() {
        let err = parse(BASE).unwrap_err().to_string();
        assert!(err.contains("unknown parameter 'country_x'"), "{err}");
        let ok = BASE.replace("country_x", "countries");
        let d = parse(&ok).unwrap();
        assert!(d.pages[1].hidden && d.pages[1].back);
        assert_eq!(Dashboard::from_yaml(&d.to_yaml().unwrap()).unwrap(), d);
        let year = &d.parameters[0];
        assert_eq!(
            year.resolve_default(&year.static_choices().unwrap())
                .unwrap(),
            json!(2025)
        );
        for (bad, why) in [
            ("id: year", "id: Year"),
            (
                "values: [2023, 2024, 2025], default: last",
                "values: [2023], default: 1999",
            ),
            ("kind: select, values: [2023", "kind: pick, values: [2023"),
            ("max: 3", "max: 3, colour: red"),
            ("max: 3", "max: 3, values: [1]"),
            ("value: inflation}}", "value: unemployment}}"),
            ("drill: profile", "drill: nowhere"),
            ("from: name", "from: name, value: x"),
        ] {
            let y = ok.replacen(bad, why, 1);
            assert!(parse(&y).is_err(), "should reject {why}");
        }
        let unknown = parse(&ok.replacen("max: 3", "max: 3, colour: red", 1)).unwrap_err();
        assert!(
            unknown.to_string().contains("unknown field `colour`"),
            "{unknown}"
        );
        let rank = ok.replace("kind: kpi, sql: \"SELECT 1 v\"", "kind: rank");
        assert!(parse(&rank)
            .unwrap_err()
            .to_string()
            .contains("rank tiles need sql"));
    }
    #[test]
    fn substitution_quotes_and_rejects_unknown_values() {
        let d = parse(&BASE.replace("country_x", "countries")).unwrap();
        let (year, metric, countries) = (&d.parameters[0], &d.parameters[1], &d.parameters[2]);
        let allowed = vec![json!("A"), json!("B"), json!("O'Brien"), json!("D")];
        let mut b = BTreeMap::new();
        let y = year
            .bind(&year.static_choices().unwrap(), Some(&json!("2024")))
            .unwrap();
        assert_eq!(y, json!(2024));
        b.insert("year".to_string(), year.binding(&y));
        let m = metric
            .bind(&metric.static_choices().unwrap(), None)
            .unwrap();
        b.insert("metric".to_string(), metric.binding(&m));
        let c = countries
            .bind(&allowed, Some(&json!(["O'Brien", "A"])))
            .unwrap();
        b.insert("countries".to_string(), countries.binding(&c));
        let sql = "SELECT {{metric}} v FROM t WHERE year={{ year }} AND country IN {{countries}} -- {{metric.label}} {{nope}}";
        assert_eq!(
            substitute(sql, &b),
            "SELECT gdp_usd/1e9 v FROM t WHERE year=2024 AND country IN ('O''Brien','A') -- GDP {{nope}}"
        );
        assert_eq!(substitute("{{countries.label}}", &b), "O'Brien, A");
        assert_eq!(
            referenced_params(sql).into_iter().collect::<Vec<_>>(),
            ["countries", "metric", "nope", "year"]
        );
        // injection attempts are rejected, never substituted
        for evil in [json!("x'); DROP TABLE t; --"), json!(["A", "' OR 1=1 --"])] {
            assert!(countries.bind(&allowed, Some(&evil)).is_err());
        }
        assert!(metric
            .bind(
                &metric.static_choices().unwrap(),
                Some(&json!("1; DROP TABLE t"))
            )
            .is_err());
        assert!(countries
            .bind(&allowed, Some(&json!(["A", "B", "D", "O'Brien"])))
            .unwrap_err()
            .to_string()
            .contains("at most 3"));
        assert_eq!(countries.binding(&json!([])).sql, "(NULL)");
        let t = DashboardTile {
            title: Some("{{metric.label}} in {{year}}".into()),
            spec: Some(json!({"source":{"sql":"SELECT {{metric}} v"}})),
            ..Default::default()
        };
        let s = t.substituted(&b);
        assert_eq!(s.title.as_deref(), Some("GDP in 2024"));
        assert_eq!(s.spec.unwrap()["source"]["sql"], "SELECT gdp_usd/1e9 v");
    }
}
