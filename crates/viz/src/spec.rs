//! Declarative chart specification (`ChartSpec`) and tabular data container (`DataTable`).
//!
//! The spec follows a Vega-Lite-shaped grammar extended with `z` (3D) and `time` (animation frames)
//! channels, designed for ergonomic YAML/JSON authoring by humans, CLIs, and AI agents.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::visual::VisualDef;

/// Supported chart mark types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Bar,
    Line,
    Area,
    Scatter,
    Bubble,
    Pie,
    Donut,
    Heatmap,
    Histogram,
    Boxplot,
    Treemap,
    Sankey,
    Radar,
    Funnel,
    Gauge,
    Candlestick,
    Scatter3d,
    BarRace,
    Custom,
    PolarBar,
    PolarLine,
    Calendar,
    Ridgeline,
    Parallel,
    ScatterMatrix,
    Bar3d,
    Choropleth,
    GeoScatter,
    /// 3D surface over a numeric (x, y) grid; z is averaged per cell (echarts-gl).
    Surface3d,
    /// 3D polyline through (x, y, z) points ordered by `time` (else x); one line per color value.
    Line3d,
    /// Points on a shaded 3D globe from latitude/longitude (echarts-gl, no external texture).
    Globe,
}

impl Mark {
    /// Returns `true` if the mark uses a 2D cartesian coordinate system (`xAxis`/`yAxis`).
    pub fn is_cartesian(self) -> bool {
        matches!(
            self,
            Self::Bar
                | Self::Line
                | Self::Area
                | Self::Scatter
                | Self::Bubble
                | Self::Heatmap
                | Self::Histogram
                | Self::Boxplot
                | Self::Candlestick
                | Self::BarRace
        )
    }

    /// Returns `true` if the mark is a scatter-like raw point mark eligible for reservoir sampling.
    pub fn is_scatter_like(self) -> bool {
        matches!(
            self,
            Self::Scatter
                | Self::Bubble
                | Self::Scatter3d
                | Self::Bar3d
                | Self::Parallel
                | Self::ScatterMatrix
                | Self::Custom
                | Self::Line3d
                | Self::Globe
        )
    }

    /// Returns `true` if the mark requires `echarts-gl` for WebGL 3D rendering.
    pub fn requires_gl(self) -> bool {
        matches!(
            self,
            Self::Scatter3d | Self::Bar3d | Self::Surface3d | Self::Line3d | Self::Globe
        )
    }

    /// Returns `true` if the mark renders on an echarts-gl `grid3D` (x/y/z axes).
    pub fn uses_grid3d(self) -> bool {
        matches!(
            self,
            Self::Scatter3d | Self::Bar3d | Self::Surface3d | Self::Line3d
        )
    }
}

/// Aggregation operation pushed down to DuckDB SQL.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggregate {
    #[default]
    None,
    Sum,
    Mean,
    Count,
    Min,
    Max,
    Median,
}

impl Aggregate {
    /// Returns `true` if this encoding performs an aggregation.
    pub fn is_aggregated(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Binning configuration for histograms or binned axes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BinSpec {
    /// Simple on/off flag (`bin: true` uses 20 bins by default).
    Enabled(bool),
    /// Explicit bin count (`bin: 30`).
    Count(u32),
    /// Detailed bin configuration (`bin: { max_bins: 25 }` or `bin: { step: 5.0 }`).
    Config {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_bins: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<f64>,
    },
}

impl BinSpec {
    /// Default number of bins when binning is enabled without an explicit count.
    pub const DEFAULT_BINS: u32 = 20;

    /// Returns `true` if binning is active.
    pub fn is_enabled(&self) -> bool {
        !matches!(self, Self::Enabled(false))
    }

    /// Returns the requested bin count if binning is enabled and not fixed-step.
    pub fn bin_count(&self) -> Option<u32> {
        match self {
            Self::Enabled(false) => None,
            Self::Enabled(true) => Some(Self::DEFAULT_BINS),
            Self::Count(n) => Some((*n).max(1)),
            Self::Config { max_bins, step } => {
                if step.is_some() {
                    None
                } else {
                    Some(max_bins.unwrap_or(Self::DEFAULT_BINS).max(1))
                }
            }
        }
    }

    /// Returns the fixed bin step size if configured and positive.
    pub fn step(&self) -> Option<f64> {
        match self {
            Self::Config { step: Some(s), .. } if *s > 0.0 && s.is_finite() => Some(*s),
            _ => None,
        }
    }
}

/// Sort direction for an encoded channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[serde(alias = "ascending")]
    Asc,
    #[serde(alias = "descending")]
    Desc,
    /// Keep distinct values in the order in which the rows introduce them.
    Data,
}

/// Color theme preference for rendered charts and HTML pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    #[default]
    Auto,
}

/// Single visual channel encoding.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Encoding {
    pub field: String,
    #[serde(default)]
    pub timeunit: Option<TimeUnit>,
    #[serde(default)]
    pub scale: Scale,
    #[serde(default)]
    pub aggregate: Aggregate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure_sql: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin: Option<BinSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SortOrder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl Encoding {
    /// Creates a new unaggregated encoding for `field`.
    pub fn new(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            ..Self::default()
        }
    }

    /// Sets the aggregation function.
    pub fn with_aggregate(mut self, aggregate: Aggregate) -> Self {
        self.aggregate = aggregate;
        self
    }

    /// Sets a pre-aggregated DuckDB SQL measure expression.
    pub fn with_measure_sql(mut self, sql: impl Into<String>) -> Self {
        self.measure_sql = Some(sql.into());
        self
    }

    /// Sets the binning specification.
    pub fn with_bin(mut self, bin: BinSpec) -> Self {
        self.bin = Some(bin);
        self
    }

    /// Sets the sort order.
    pub fn with_sort(mut self, sort: SortOrder) -> Self {
        self.sort = Some(sort);
        self
    }

    /// Sets the display title for the axis/legend/tooltip.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Display label for this encoding (explicit `title`, falling back to `field`).
    pub fn display_title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.field)
    }

    /// Returns `true` if binning is enabled on this channel.
    pub fn is_binned(&self) -> bool {
        self.bin.as_ref().is_some_and(BinSpec::is_enabled)
    }

    /// Returns `true` if this channel performs an aggregation or carries a pre-aggregated measure expression.
    pub fn is_aggregated(&self) -> bool {
        self.aggregate.is_aggregated()
            || self
                .measure_sql
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }
}

/// Channel encodings mapping data columns to visual properties.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Encodings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geo: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub longitude: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latitude: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facet_row: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facet_col: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tooltip: Vec<Encoding>,
    /// Named slots of a custom visual type (`mark: custom` + `visual: <name>`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<String, Encoding>,
}

/// Declarative chart specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartSpec {
    pub mark: Mark,
    #[serde(default)]
    pub source_note: Option<String>,
    #[serde(default)]
    pub annotations: Vec<Annotation>,
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub color_scale: ColorScale,
    #[serde(default)]
    pub top_n: Option<TopN>,
    #[serde(default)]
    pub facet_opts: FacetOptions,
    #[serde(default)]
    pub view3d: View3d,
    #[serde(default)]
    pub raw_option: Option<Value>,
    #[serde(default)]
    pub max_marks: Option<usize>,

    #[serde(default, alias = "encoding")]
    pub encodings: Encodings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<String>,
    /// Custom visual type name (`mark: custom`), resolved from built-ins or `visuals/<name>.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<String>,
    /// The resolved visual definition (runtime only; filled by the caller that owns the project).
    #[serde(skip)]
    pub visual_def: Option<Box<VisualDef>>,
}

impl ChartSpec {
    /// The resolved custom visual, when this is a `custom` chart bound to one.
    pub fn custom_visual(&self) -> Option<&VisualDef> {
        if self.mark == Mark::Custom {
            self.visual_def.as_deref()
        } else {
            None
        }
    }

    /// Validate required map channels before querying/rendering a user-authored spec.
    pub fn validate(&self) -> Result<(), String> {
        let e = &self.encodings;
        match self.mark {
            Mark::Choropleth if e.geo.is_none() || e.color.is_none() => Err(
                "choropleth requires geo (country ISO3 code or name) and color encodings".into(),
            ),
            Mark::GeoScatter
                if e.longitude.as_ref().or(e.x.as_ref()).is_none()
                    || e.latitude.as_ref().or(e.y.as_ref()).is_none() =>
            {
                Err("geo_scatter requires longitude and latitude encodings (or x/y)".into())
            }
            Mark::Surface3d if e.x.is_none() || e.y.is_none() || e.z.is_none() => Err(
                "surface3d requires numeric x, y and z encodings (z is averaged per x/y cell)"
                    .into(),
            ),
            Mark::Line3d if e.x.is_none() || e.y.is_none() || e.z.is_none() => {
                Err("line3d requires x, y and z encodings".into())
            }
            Mark::Globe
                if e.longitude.as_ref().or(e.x.as_ref()).is_none()
                    || e.latitude.as_ref().or(e.y.as_ref()).is_none() =>
            {
                Err("globe requires longitude and latitude encodings (or x/y)".into())
            }
            Mark::Custom if self.visual.is_some() => match self.visual_def.as_deref() {
                None => Err(format!(
                    "unknown visual type '{}'",
                    self.visual.as_deref().unwrap_or_default()
                )),
                Some(def) => def.check_slots(&self.encodings.slots),
            },
            _ => Ok(()),
        }
    }

    /// Creates a minimal `ChartSpec` for the given `mark`.
    pub fn new(mark: Mark) -> Self {
        Self {
            mark,
            source_note: None,
            annotations: Vec::new(),
            style: Style::default(),
            color_scale: ColorScale::default(),
            top_n: None,
            facet_opts: FacetOptions::default(),
            view3d: View3d::default(),
            raw_option: None,
            max_marks: None,
            encodings: Encodings::default(),
            title: None,
            subtitle: None,
            theme: Theme::Auto,
            palette: None,
            visual: None,
            visual_def: None,
        }
    }
}

/// Columnar-header + row-oriented JSON data table passed to the chart renderer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DataTable {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

impl DataTable {
    /// Creates a new `DataTable`.
    pub fn new(columns: Vec<String>, rows: Vec<Vec<Value>>) -> Self {
        Self { columns, rows }
    }

    /// Finds the index of a column by exact name.
    pub fn col_index(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c == name)
    }

    /// Finds the index of a column by case-insensitive name.
    pub fn col_index_ignore_case(&self, name: &str) -> Option<usize> {
        self.columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case(name))
    }

    /// Number of data rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Returns `true` if there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Resolves a named color palette into hex color strings.
///
/// Supported palettes: `"default"` / `"editorial"`, `"vibrant"`, `"pastel"`,
/// `"colorblind"` (Okabe-Ito), `"monochrome"`, `"earth"`.
pub fn resolve_palette(name: Option<&str>) -> &'static [&'static str] {
    match name.map(str::to_ascii_lowercase).as_deref() {
        Some("vibrant") => &[
            "#2563EB", "#F97316", "#10B981", "#EC4899", "#8B5CF6", "#EAB308", "#06B6D4", "#EF4444",
        ],
        Some("pastel") => &[
            "#60A5FA", "#FBBF24", "#34D399", "#F472B6", "#A78BFA", "#FB923C", "#2DD4BF", "#F87171",
        ],
        Some("colorblind" | "okabe_ito" | "okabe-ito") => &[
            "#0072B2", "#E69F00", "#009E73", "#D55E00", "#CC79A7", "#56B4E9", "#F0E442", "#000000",
        ],
        Some("monochrome" | "slate") => &[
            "#0F172A", "#334155", "#475569", "#64748B", "#94A3B8", "#CBD5E1", "#1E293B", "#E2E8F0",
        ],
        Some("earth") => &[
            "#2D6A4F", "#D97706", "#9A3412", "#40916C", "#B45309", "#52796F", "#C2410C", "#74C69D",
        ],
        _ => &[
            // Refined default ("editorial") palette
            "#5474B4", "#40998C", "#CB9A50", "#BE7182", "#8A79B1", "#6F9B73", "#C58363", "#588FA7",
            "#A46B94", "#9B9C59",
        ],
    }
}

/// Calendar units compiled into DuckDB expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeUnit {
    Year,
    Quarter,
    Month,
    Week,
    Day,
    Hour,
    Dayofweek,
    Monthofyear,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scale {
    #[serde(rename = "type")]
    pub kind: ScaleType,
    pub zero: Option<bool>,
    pub reverse: Option<bool>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScaleType {
    #[default]
    Auto,
    Linear,
    Log,
    Sqrt,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub point_size: Option<f64>,
    pub opacity: Option<f64>,
    pub line_width: Option<f64>,
    pub smooth: Option<bool>,
    pub stack: Option<bool>,
    pub show_labels: Option<bool>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorScale {
    #[serde(rename = "type")]
    pub kind: ColorScaleType,
    pub scheme: Option<String>,
    pub mid: Option<f64>,
    /// Number of equal-count groups for `type: quantile` (default 7).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<u32>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorScaleType {
    #[default]
    Auto,
    Categorical,
    Sequential,
    Diverging,
    /// Equal-count groups (rank bands): a piecewise legend of `steps` colours.
    Quantile,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TopN {
    pub channel: String,
    pub n: usize,
    pub other_label: String,
}
impl Default for TopN {
    fn default() -> Self {
        Self {
            channel: "color".into(),
            n: 10,
            other_label: "Other".into(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FacetOptions {
    pub shared_x: bool,
    pub shared_y: bool,
    pub columns: Option<usize>,
}
impl Default for FacetOptions {
    fn default() -> Self {
        Self {
            shared_x: true,
            shared_y: true,
            columns: None,
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View3d {
    pub alpha: Option<f64>,
    pub beta: Option<f64>,
    pub distance: Option<f64>,
    pub auto_rotate: Option<bool>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Annotation {
    pub kind: String,
    pub x: Option<Value>,
    pub y: Option<Value>,
    pub x2: Option<Value>,
    pub label: Option<String>,
    pub color: Option<String>,
}
/// Actual render counts; source count is unknown until the caller supplies it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartMeta {
    pub rows_source: Option<u64>,
    pub rows_plotted: u64,
    pub sampled: bool,
    pub aggregated: bool,
    pub notes: Vec<String>,
    /// Choropleth only: distinct geo values that matched no ISO3 code or country name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unmatched_geo: Option<u64>,
}
