//! `kalq-viz` — declarative visualisation specification, DuckDB aggregation SQL compiler,
//! Apache ECharts 6.x option compiler, and standalone offline HTML renderer.
#![forbid(unsafe_code)]

pub mod echarts;
pub mod geo;
pub mod html;
mod order;
pub mod spec;
pub mod sql;
pub mod visual;

pub use echarts::to_echarts_option;
pub use html::{
    escape_html, render_dashboard_html, render_dashboard_items_html, render_html,
    to_safe_script_json, DashboardItem, ECHARTS_GL_JS, ECHARTS_GL_VERSION, ECHARTS_JS,
    ECHARTS_VERSION,
};
pub use order::SortTerm;
pub use spec::{
    resolve_palette, Aggregate, BinSpec, ChartSpec, DataTable, Encoding, Encodings, Mark,
    SortOrder, Theme,
};
pub use sql::{aggregation_sql, quote_ident};
pub use visual::{builtin_visual, builtin_visuals, VisualDef, VisualSlot};
