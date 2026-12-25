//! Standalone offline single-file HTML rendering for charts and dashboards.
//!
//! Inlines Apache ECharts 6.1.0 (and `echarts-gl` 2.1.0 when a 3D mark is present) directly
//! from vendored assets via `include_str!`, with safe `<script>` JSON escaping and
//! light/dark theme support via `prefers-color-scheme`.

use serde_json::Value;

use crate::echarts::to_echarts_option_with_order;
use crate::spec::{ChartSpec, DataTable, Theme};
use crate::SortTerm;

/// Natural Earth 110m admin-0 countries, public domain, keyed by ISO_A3.
pub const WORLD_GEOJSON: &str = include_str!("../assets/world.geojson");

/// Register the public-domain world map after loading ECharts (also for Studio).
pub fn world_map_script() -> String {
    format!("echarts.registerMap('world', {});", WORLD_GEOJSON)
}

/// Vendored Apache ECharts 6.1.0 bundle with the world map registered (also used by Studio).
pub const ECHARTS_JS: &str = concat!(
    include_str!("../assets/echarts.min.js"),
    ";echarts.registerMap('world',",
    include_str!("../assets/world.geojson"),
    ");"
);

/// Vendored ECharts version string.
pub const ECHARTS_VERSION: &str = "6.1.0";

/// Vendored `echarts-gl` 2.1.0 minified browser bundle (BSD-3-Clause / MIT).
pub const ECHARTS_GL_JS: &str = include_str!("../assets/echarts-gl.min.js");

/// Vendored `echarts-gl` version string.
pub const ECHARTS_GL_VERSION: &str = "2.1.0";

/// Serializes a JSON value for safe embedding inside an HTML `<script>` tag.
///
/// Escapes `<`, `>`, `&`, U+2028, and U+2029 so untrusted data cannot break out of
/// `<script>...</script>` (e.g. via `</script>` or `<!--`) or cause JS syntax errors.
pub fn to_safe_script_json(value: &Value) -> String {
    let raw = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(ch),
        }
    }
    out
}

/// Escapes text for safe insertion into HTML element content or attributes.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn theme_attr(theme: Theme) -> &'static str {
    match theme {
        Theme::Light => "light",
        Theme::Dark => "dark",
        Theme::Auto => "auto",
    }
}

fn base_styles(theme: Theme) -> &'static str {
    match theme {
        Theme::Light => {
            r#"
:root {
  --bg: #f8fafc;
  --card: #ffffff;
  --border: #e2e8f0;
  --text: #0f172a;
  --muted: #64748b;
  --shadow: 0 1px 3px rgba(15, 23, 42, 0.06), 0 1px 2px rgba(15, 23, 42, 0.04);
}
"#
        }
        Theme::Dark => {
            r#"
:root {
  --bg: #0b1120;
  --card: #111827;
  --border: #1f2937;
  --text: #f8fafc;
  --muted: #94a3b8;
  --shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
}
"#
        }
        Theme::Auto => {
            r#"
:root {
  --bg: #f8fafc;
  --card: #ffffff;
  --border: #e2e8f0;
  --text: #0f172a;
  --muted: #64748b;
  --shadow: 0 1px 3px rgba(15, 23, 42, 0.06), 0 1px 2px rgba(15, 23, 42, 0.04);
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #0b1120;
    --card: #111827;
    --border: #1f2937;
    --text: #f8fafc;
    --muted: #94a3b8;
    --shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
  }
}
"#
        }
    }
}

/// Renders a single chart as a completely self-contained, offline single-file HTML document.
pub fn render_html(spec: &ChartSpec, data: &DataTable) -> String {
    render_html_with_order(spec, data, &[])
}

/// Render offline HTML with sort intent from the query that produced the rows.
pub fn render_html_with_order(spec: &ChartSpec, data: &DataTable, intent: &[SortTerm]) -> String {
    let option = to_echarts_option_with_order(spec, data, intent);
    let safe_json = to_safe_script_json(&option);
    let page_title = escape_html(spec.title.as_deref().unwrap_or("Chart"));
    let theme_mode = theme_attr(spec.theme);
    let styles = base_styles(spec.theme);

    let gl_script = if spec.mark.requires_gl() {
        format!("<script>{ECHARTS_GL_JS}</script>\n")
    } else {
        String::new()
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en" data-theme="{theme_mode}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{page_title}</title>
<style>{styles}
* {{ box-sizing: border-box; }}
html, body {{
  margin: 0;
  padding: 0;
  width: 100%;
  height: 100%;
  background: var(--bg);
  color: var(--text);
  font-family: Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
  -webkit-font-smoothing: antialiased;
}}
.kalq-page {{
  display: flex;
  flex-direction: column;
  min-height: 100vh;
  padding: 20px;
}}
.kalq-card {{
  flex: 1;
  display: flex;
  flex-direction: column;
  background: var(--card);
  border: 1px solid var(--border);
  border-radius: 12px;
  box-shadow: var(--shadow);
  padding: 16px;
  min-height: 520px;
}}
#kalq-chart {{
  width: 100%;
  flex: 1;
  min-height: 480px;
}}
</style>
</head>
<body>
<main class="kalq-page">
  <section class="kalq-card">
    <div id="kalq-chart" role="img" aria-label="{page_title}"></div>
  </section>
</main>
<script>{ECHARTS_JS}</script>
{gl_script}<script>
(function() {{
  var option = {safe_json};
  var mode = "{theme_mode}";
  var container = document.getElementById("kalq-chart");
  var mq = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
  var chart = null;

  function isDark() {{
    if (mode === "dark") return true;
    if (mode === "light") return false;
    return !!(mq && mq.matches);
  }}


  function prepareOption(opt, dark) {{
    if (opt.baseOption) prepareOption(opt.baseOption, dark);
    (opt.options || []).forEach(function(frame) {{ prepareOption(frame, dark); }});
    var color = dark ? '#dce2ed' : '#334155';
    if (opt.textStyle) opt.textStyle.color = color;
    if (opt.tooltip) {{
      opt.tooltip.backgroundColor = dark ? '#18202d' : '#ffffff';
      opt.tooltip.borderColor = dark ? '#334155' : '#e2e8f0';
      opt.tooltip.textStyle = {{fontSize:12, color:color}};
      opt.tooltip.valueFormatter = function(v) {{ return typeof v === "number" ? String(Number(v.toPrecision(12))) : v; }};
    }}
    ["xAxis", "yAxis", "xAxis3D", "yAxis3D", "zAxis3D"].forEach(function(key) {{
      var axes = opt[key] ? (Array.isArray(opt[key]) ? opt[key] : [opt[key]]) : [];
      axes.forEach(function(axis) {{
        axis.axisLabel = Object.assign({{}}, axis.axisLabel, {{color:color, fontSize:11, formatter:function(v) {{return typeof v === "number" ? String(Number((axis.kalqSqrt ? v*v : v).toPrecision(12))) : v;}}}});
      }});
    }});
    (opt.graphic || []).forEach(function(g) {{ if (g.style) g.style.fill = color; }});
  }}

  function mount() {{
    if (chart) chart.dispose();
    chart = echarts.init(container, isDark() ? "dark" : null, {{ renderer: "canvas" }});
    var opt = Object.assign({{}}, option, {{ backgroundColor: "transparent" }});
    if (opt.baseOption) {{
      opt.baseOption = Object.assign({{}}, opt.baseOption, {{ backgroundColor: "transparent" }});
    }}
    prepareOption(opt, isDark());
    chart.setOption(opt);
  }}

  mount();
  if (mode === "auto" && mq && mq.addEventListener) {{
    mq.addEventListener("change", mount);
  }}
  if (typeof ResizeObserver !== "undefined") {{
    new ResizeObserver(function() {{ if (chart) chart.resize(); }}).observe(container);
  }} else {{
    window.addEventListener("resize", function() {{ if (chart) chart.resize(); }});
  }}
}})();
</script>
</body>
</html>
"#
    )
}

/// One card of a standalone dashboard: a rendered chart, or a chart that could not be rendered
/// and shows its error in place so the other cards still render.
#[derive(Debug, Clone, Copy)]
pub enum DashboardItem<'a> {
    Chart(&'a ChartSpec, &'a DataTable),
    Error { title: &'a str, message: &'a str },
}

/// Renders a multi-chart responsive dashboard as a single standalone offline HTML file.
pub fn render_dashboard_html(title: &str, charts: &[(ChartSpec, DataTable)]) -> String {
    let items: Vec<DashboardItem<'_>> = charts
        .iter()
        .map(|(s, d)| DashboardItem::Chart(s, d))
        .collect();
    render_dashboard_items_html(title, &items)
}

/// [`render_dashboard_html`] with error cards for charts that failed.
pub fn render_dashboard_items_html(title: &str, items: &[DashboardItem<'_>]) -> String {
    render_dashboard_items_html_with_order(title, items, std::iter::repeat(&[][..]))
}

/// Render offline dashboard cards with one sort intent slice per card.
pub fn render_dashboard_items_html_with_order<'a>(
    title: &str,
    items: &[DashboardItem<'_>],
    intents: impl IntoIterator<Item = &'a [SortTerm]>,
) -> String {
    let charts: Vec<(&ChartSpec, &DataTable)> = items
        .iter()
        .filter_map(|i| match i {
            DashboardItem::Chart(s, d) => Some((*s, *d)),
            DashboardItem::Error { .. } => None,
        })
        .collect();
    let escaped_title = escape_html(title);
    let needs_gl = charts.iter().any(|(spec, _)| spec.mark.requires_gl());

    // Use the first chart's theme if consistent, else Auto
    let theme = charts
        .first()
        .map(|(s, _)| s.theme)
        .filter(|&t| charts.iter().all(|(s, _)| s.theme == t))
        .unwrap_or(Theme::Auto);
    let theme_mode = theme_attr(theme);
    let styles = base_styles(theme);

    let mut cards_html = String::new();
    let mut configs_json = Vec::with_capacity(charts.len());

    let mut idx = 0usize;
    let mut intents = intents.into_iter();
    for item in items {
        let intent = intents.next().unwrap_or_default();
        let (spec, data) = match item {
            DashboardItem::Chart(s, d) => (*s, *d),
            DashboardItem::Error { title, message } => {
                cards_html.push_str(&format!(
                    "  <section class=\"kalq-card kalq-card-error\" role=\"alert\"><h2>{}</h2><p>This chart could not be drawn:</p><p class=\"kalq-error-msg\">{}</p></section>\n",
                    escape_html(title),
                    escape_html(message)
                ));
                continue;
            }
        };
        let opt = to_echarts_option_with_order(spec, data, intent);
        let safe_opt = to_safe_script_json(&opt);
        let label = escape_html(spec.title.as_deref().unwrap_or("Chart"));
        let chart_theme = theme_attr(spec.theme);
        cards_html.push_str(&format!(
            "  <section class=\"kalq-card\"><div id=\"kalq-chart-{idx}\" class=\"kalq-chart\" role=\"img\" aria-label=\"{label}\"></div></section>\n"
        ));
        configs_json.push(format!(
            "{{ id: \"kalq-chart-{idx}\", mode: \"{chart_theme}\", option: {safe_opt} }}"
        ));
        idx += 1;
    }

    let gl_script = if needs_gl {
        format!("<script>{ECHARTS_GL_JS}</script>\n")
    } else {
        String::new()
    };

    let configs_array = configs_json.join(",\n    ");

    format!(
        r#"<!DOCTYPE html>
<html lang="en" data-theme="{theme_mode}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{escaped_title}</title>
<style>{styles}
* {{ box-sizing: border-box; }}
html, body {{
  margin: 0;
  padding: 0;
  background: var(--bg);
  color: var(--text);
  font-family: Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
  -webkit-font-smoothing: antialiased;
}}
.kalq-header {{
  padding: 20px 24px 8px;
}}
.kalq-header h1 {{
  margin: 0;
  font-size: 1.5rem;
  font-weight: 650;
  letter-spacing: -0.02em;
}}
.kalq-grid {{
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(460px, 100%), 1fr));
  gap: 20px;
  padding: 16px 24px 28px;
}}
.kalq-card-error h2 {{
  margin: 0 0 8px;
  font-size: 1rem;
  font-weight: 600;
}}
.kalq-card-error p {{
  margin: 0 0 6px;
  color: var(--muted);
}}
.kalq-card-error .kalq-error-msg {{
  color: var(--text);
  border-left: 3px solid #dc2626;
  padding: 6px 10px;
  overflow-wrap: anywhere;
}}
.kalq-card {{
  background: var(--card);
  border: 1px solid var(--border);
  border-radius: 12px;
  box-shadow: var(--shadow);
  padding: 16px;
}}
.kalq-chart {{
  width: 100%;
  height: 420px;
}}
/* Last, so the phone rules win over the base rules above (same specificity). */
@media (max-width: 520px) {{
  .kalq-header {{ padding: 16px 14px 4px; }}
  .kalq-grid {{ gap: 14px; padding: 12px 14px 20px; }}
  .kalq-card {{ padding: 10px; }}
  .kalq-chart {{ height: 340px; }}
}}
</style>
</head>
<body>
<header class="kalq-header">
  <h1>{escaped_title}</h1>
</header>
<main class="kalq-grid">
{cards_html}</main>
<script>{ECHARTS_JS}</script>
{gl_script}<script>
(function() {{
  var configs = [
    {configs_array}
  ];
  var mq = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
  var instances = [];

  function isDark(mode) {{
    if (mode === "dark") return true;
    if (mode === "light") return false;
    return !!(mq && mq.matches);
  }}


  function prepareOption(opt, dark) {{
    if (opt.baseOption) prepareOption(opt.baseOption, dark);
    (opt.options || []).forEach(function(frame) {{ prepareOption(frame, dark); }});
    var color = dark ? '#dce2ed' : '#334155';
    if (opt.textStyle) opt.textStyle.color = color;
    if (opt.tooltip) {{
      opt.tooltip.backgroundColor = dark ? '#18202d' : '#ffffff';
      opt.tooltip.borderColor = dark ? '#334155' : '#e2e8f0';
      opt.tooltip.textStyle = {{fontSize:12, color:color}};
      opt.tooltip.valueFormatter = function(v) {{ return typeof v === "number" ? String(Number(v.toPrecision(12))) : v; }};
    }}
    ["xAxis", "yAxis", "xAxis3D", "yAxis3D", "zAxis3D"].forEach(function(key) {{
      var axes = opt[key] ? (Array.isArray(opt[key]) ? opt[key] : [opt[key]]) : [];
      axes.forEach(function(axis) {{
        axis.axisLabel = Object.assign({{}}, axis.axisLabel, {{color:color, fontSize:11, formatter:function(v) {{return typeof v === "number" ? String(Number((axis.kalqSqrt ? v*v : v).toPrecision(12))) : v;}}}});
      }});
    }});
    (opt.graphic || []).forEach(function(g) {{ if (g.style) g.style.fill = color; }});
  }}

  function mountAll() {{
    instances.forEach(function(c) {{ c.dispose(); }});
    instances = configs.map(function(cfg) {{
      var el = document.getElementById(cfg.id);
      var chart = echarts.init(el, isDark(cfg.mode) ? "dark" : null, {{ renderer: "canvas" }});
      var opt = Object.assign({{}}, cfg.option, {{ backgroundColor: "transparent" }});
      if (opt.baseOption) {{
        opt.baseOption = Object.assign({{}}, opt.baseOption, {{ backgroundColor: "transparent" }});
      }}
      prepareOption(opt, isDark(cfg.mode));
      chart.setOption(opt);
      return chart;
    }});
  }}

  mountAll();
  if (mq && mq.addEventListener) {{
    mq.addEventListener("change", mountAll);
  }}
  window.addEventListener("resize", function() {{
    instances.forEach(function(c) {{ c.resize(); }});
  }});
}})();
</script>
</body>
</html>
"#
    )
}
