// Mark catalog for the chart builder: id, label, one-line description, icon, gallery group, and the
// labelled field wells each visual type uses. Pure data (no DOM) so the state reducer and unit tests
// can import it under Node.

const svg = (body) =>
  `<svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;

const I = {
  bar: svg('<path d="M5 20V11M12 20V5M19 20v-7"/>'),
  line: svg('<path d="M3 17l5-6 4 3 8-9"/>'),
  area: svg('<path d="M3 19l5-7 4 3 8-9v13z" fill="currentColor" fill-opacity=".18"/>'),
  scatter: svg('<circle cx="6" cy="16" r="1.4"/><circle cx="11" cy="9" r="1.4"/><circle cx="16" cy="14" r="1.4"/><circle cx="19" cy="6" r="1.4"/>'),
  bubble: svg('<circle cx="8" cy="15" r="4"/><circle cx="16" cy="9" r="2.6"/><circle cx="17" cy="17" r="1.6"/>'),
  pie: svg('<path d="M12 3a9 9 0 109 9h-9z"/><path d="M15 2.5A9 9 0 0121.5 9H15z"/>'),
  donut: svg('<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3.5"/>'),
  heatmap: svg('<rect x="4" y="4" width="6" height="6"/><rect x="14" y="4" width="6" height="6" fill="currentColor" fill-opacity=".35"/><rect x="4" y="14" width="6" height="6" fill="currentColor" fill-opacity=".6"/><rect x="14" y="14" width="6" height="6"/>'),
  histogram: svg('<path d="M4 20v-5h3v5M10 20V6h4v14M17 20v-9h3v9"/>'),
  boxplot: svg('<rect x="8" y="8" width="8" height="8"/><path d="M12 3v5M12 16v5M8 12h8"/>'),
  treemap: svg('<rect x="3" y="4" width="10" height="16"/><rect x="13" y="4" width="8" height="8"/><rect x="13" y="12" width="8" height="8"/>'),
  sankey: svg('<path d="M3 6h4c6 0 6 10 14 10M3 14h4c6 0 6-4 14-4"/>'),
  radar: svg('<path d="M12 3l8 6-3 10H7L4 9z"/><path d="M12 8l4 3-1.5 5h-5L8 11z"/>'),
  funnel: svg('<path d="M3 5h18l-5 7v7l-8-3v-4z"/>'),
  gauge: svg('<path d="M4 17a8 8 0 1116 0"/><path d="M12 17l4-5"/>'),
  candlestick: svg('<path d="M7 4v16M17 4v16"/><rect x="5" y="8" width="4" height="7"/><rect x="15" y="6" width="4" height="9"/>'),
  scatter3d: svg('<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z"/><circle cx="10" cy="12" r="1.2"/><circle cx="14.5" cy="10" r="1.2"/>'),
  bar3d: svg('<path d="M5 19l4-2V9l-4 2zM11 17l4-2V6l-4 2zM17 15l3-1.5V8L17 9.5z"/>'),
  surface3d: svg('<path d="M3 15c3-4 5-6 9-3s6 1 9-3"/><path d="M3 19c3-4 5-6 9-3s6 1 9-3" stroke-opacity=".55"/><path d="M3 11c3-4 5-6 9-3s6 1 9-3" stroke-opacity=".35"/>'),
  line3d: svg('<path d="M4 18l4-9 5 5 4-8 3 3"/><path d="M4 18h16M4 18V5" stroke-opacity=".4"/>'),
  bar_race: svg('<path d="M4 6h10M4 12h14M4 18h7"/>'),
  polar_bar: svg('<circle cx="12" cy="12" r="9" stroke-opacity=".35"/><path d="M12 12V5M12 12l6 3M12 12l-5 4"/>'),
  polar_line: svg('<circle cx="12" cy="12" r="9" stroke-opacity=".35"/><path d="M12 5l5 3 3 6-6 4-6-2-2-6z"/>'),
  calendar: svg('<rect x="4" y="5" width="16" height="15" rx="2"/><path d="M4 10h16M9 3v4M15 3v4"/><circle cx="9" cy="14" r="1"/><circle cx="14" cy="14" r="1.8"/>'),
  ridgeline: svg('<path d="M3 9c3 0 3-4 6-4s3 4 6 4 3-2 6-2M3 16c3 0 3-5 6-5s3 5 6 5 3-3 6-3"/>'),
  parallel: svg('<path d="M5 4v16M12 4v16M19 4v16"/><path d="M5 8l7 8 7-9" stroke-opacity=".7"/>'),
  scatter_matrix: svg('<rect x="4" y="4" width="16" height="16"/><path d="M9.3 4v16M14.7 4v16M4 9.3h16M4 14.7h16"/>'),
  choropleth: svg('<path d="M3 6l5-2 8 3 5-2v13l-5 2-8-3-5 2z" fill="currentColor" fill-opacity=".14"/><path d="M8 4v13M16 7v13"/>'),
  geo_scatter: svg('<path d="M12 21s-6-5.6-6-10a6 6 0 1112 0c0 4.4-6 10-6 10z"/><circle cx="12" cy="11" r="2.2"/>'),
  globe: svg('<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c3 3.2 3 14.8 0 18M12 3c-3 3.2-3 14.8 0 18"/>'),
  custom: svg('<path d="M9 8l-4 4 4 4M15 8l4 4-4 4M13 6l-2 12"/>'),
  visual: svg('<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5" fill="currentColor" fill-opacity=".2"/><rect x="4" y="13" width="7" height="7" rx="1.5" fill="currentColor" fill-opacity=".2"/><path d="M16.5 13.5v6M13.5 16.5h6"/>'),
  plus: svg('<path d="M12 5v14M5 12h14"/>'),
};

export const MARK_ICONS = I;

export const MARK_GROUPS = [
  {
    label: "Compare & trend",
    marks: [
      ["bar", "Bar", "Compare values across categories."],
      ["line", "Line", "Show change over an ordered axis such as time."],
      ["area", "Area", "A line with the area filled, good for stacking."],
      ["polar_bar", "Polar bar", "Bars around a circle (angle = X, radius = Y)."],
      ["polar_line", "Polar line", "A line around a circle (angle = X, radius = Y)."],
      ["radar", "Radar", "Compare several measures on spokes."],
    ],
  },
  {
    label: "Relate & distribute",
    marks: [
      ["scatter", "Scatter", "Two numeric fields; add colour, size, shape."],
      ["bubble", "Bubble", "Scatter where size carries a third value."],
      ["histogram", "Histogram", "Bin one numeric field and count."],
      ["boxplot", "Box plot", "Median, quartiles and outliers per group."],
      ["ridgeline", "Ridgeline", "Stacked density curves, one per group."],
      ["heatmap", "Heatmap", "A grid of two fields, coloured by a value."],
    ],
  },
  {
    label: "Part of whole",
    marks: [
      ["pie", "Pie", "Shares of a total across a few categories."],
      ["donut", "Donut", "A pie with a hole, labels in the middle."],
      ["treemap", "Treemap", "Nested rectangles sized by value."],
      ["funnel", "Funnel", "Stages that narrow, like a conversion path."],
      ["sankey", "Sankey", "Flow between two categorical fields."],
      ["gauge", "Gauge", "A single value on a dial."],
    ],
  },
  {
    label: "Time",
    marks: [
      ["bar_race", "Bar race", "Ranked bars animated over a time field."],
      ["calendar", "Calendar", "Daily values on a calendar grid."],
      ["candlestick", "Candlestick", "Open, close, low, high over time."],
    ],
  },
  {
    label: "Location & maps",
    marks: [
      ["choropleth", "Filled map", "Colour each country by a value."],
      ["geo_scatter", "Map points", "Plot latitude and longitude on a world map."],
      ["globe", "Globe", "Points on a 3D globe you can spin."],
    ],
  },
  {
    label: "3D & many dimensions",
    marks: [
      ["scatter3d", "3D scatter", "Three numeric axes you can rotate."],
      ["bar3d", "3D bar", "Bars over an X by Y grid with height Z."],
      ["surface3d", "3D surface", "A continuous surface: height Z over X and Y."],
      ["line3d", "3D line", "A path through three numeric axes."],
      ["parallel", "Parallel", "One line per row across several fields."],
      ["scatter_matrix", "Scatter matrix", "Every pair of fields as small scatters."],
    ],
  },
  {
    label: "Custom",
    marks: [["custom", "ECharts option", "Write the ECharts option yourself."]],
  },
];

export const MARKS = Object.fromEntries(
  MARK_GROUPS.flatMap((g) =>
    g.marks.map(([id, label, desc]) => [id, { id, label, desc, icon: I[id] || I.bar, group: g.label }])
  )
);

/** One line shown under the wells telling the user how the mark reads its channels. */
export const MARK_HINTS = {
  calendar: "Date is bucketed to day; Value colours each day.",
  ridgeline: "Values is numeric; Group picks one density curve each.",
  parallel: "Drop several numeric fields on Dimensions; each becomes a vertical axis.",
  scatter_matrix: "Drop 2 or more numeric fields on Dimensions; Colour is optional.",
  polar_bar: "X is the angle, Y is the radius.",
  polar_line: "X is the angle, Y is the radius.",
  bar3d: "X and Y form the floor, Z is the bar height.",
  scatter3d: "Drag the chart to rotate; set the camera under Format.",
  surface3d: "X and Y form the floor grid, Z is the height; drag to rotate.",
  line3d: "Rows are joined in order; add a Time field to sort them.",
  bar_race: "Pick a Time field to animate the ranking.",
  candlestick: "Reads columns named open, close, low and high (or the next four columns).",
  choropleth: "Location takes country names or ISO codes; Colour is the value per country.",
  geo_scatter: "Latitude and longitude in decimal degrees; Size and Colour are optional.",
  globe: "Latitude and longitude in decimal degrees; drag to spin the globe.",
  custom: "Edit the ECharts option below; your data is available as dataset.source.",
};

/** WebGL marks: rendered with echarts-gl, exported as raster only. */
export const MARKS_3D = new Set(["scatter3d", "bar3d", "surface3d", "line3d", "globe"]);
export const MARKS_GEO = new Set(["choropleth", "geo_scatter", "globe"]);
export const MARKS_MULTI = new Set(["parallel", "scatter_matrix"]);
/** Marks that plot one point per row: no Y/size aggregation by default. */
export const RAW_MARKS = new Set(["scatter", "bubble", "scatter3d", "parallel", "scatter_matrix", "geo_scatter", "globe", "surface3d", "line3d"]);
/** Marks where Y is naturally summed per X. */
export const AGG_MARKS = new Set(["bar", "line", "area", "bar_race", "polar_bar", "polar_line"]);
export const MARKS_NO_SHELVES = new Set(["custom"]);

/** Channels, in display order. `primary` ones are always visible; the rest sit behind "More". */
export const CHANNEL_DEFS = [
  { id: "geo", label: "Location", geo: true },
  { id: "latitude", label: "Latitude", geo: true },
  { id: "longitude", label: "Longitude", geo: true },
  { id: "x", label: "X", primary: true },
  { id: "y", label: "Y", primary: true },
  { id: "z", label: "Z", only3d: true },
  { id: "color", label: "Color", primary: true },
  { id: "size", label: "Size", primary: true },
  { id: "time", label: "Time", primary: true },
  { id: "shape", label: "Shape" },
  { id: "opacity", label: "Opacity" },
  { id: "facet_row", label: "Facet row" },
  { id: "facet_col", label: "Facet col" },
  { id: "tooltip", label: "Tooltip", multi: true },
];

/** Field kinds the wells understand. `any` accepts every field. */
export const KIND_LABELS = {
  any: "any field",
  number: "number",
  category: "category",
  time: "date or time",
  country: "country",
  latitude: "latitude",
  longitude: "longitude",
};

// [channel, label, expected kind, required]
const W = (id, label, kind = "any", required = false) => ({ id, label, kind, required });
const CARTESIAN_EXTRA = ["shape", "opacity", "facet_row", "facet_col", "tooltip"];

/**
 * Field wells per mark: the channels the visual uses, in order, each with a label and the kind of
 * field it expects. `extra` lists optional channels that sit behind "More fields".
 */
export const MARK_WELLS = {
  bar: { wells: [W("x", "X axis", "any", true), W("y", "Y axis", "number", true), W("color", "Legend"), W("time", "Play axis", "time")], extra: ["size", ...CARTESIAN_EXTRA] },
  line: { wells: [W("x", "X axis", "any", true), W("y", "Y axis", "number", true), W("color", "Legend"), W("time", "Play axis", "time")], extra: ["size", ...CARTESIAN_EXTRA] },
  area: { wells: [W("x", "X axis", "any", true), W("y", "Y axis", "number", true), W("color", "Legend"), W("time", "Play axis", "time")], extra: ["size", ...CARTESIAN_EXTRA] },
  bar_race: { wells: [W("x", "Bars", "category", true), W("y", "Bar length", "number", true), W("time", "Play axis", "time", true), W("color", "Colour")], extra: CARTESIAN_EXTRA },
  polar_bar: { wells: [W("x", "Angle", "any", true), W("y", "Radius", "number", true), W("color", "Legend"), W("time", "Play axis", "time")], extra: CARTESIAN_EXTRA },
  polar_line: { wells: [W("x", "Angle", "any", true), W("y", "Radius", "number", true), W("color", "Legend"), W("time", "Play axis", "time")], extra: CARTESIAN_EXTRA },
  radar: { wells: [W("x", "Spokes", "category", true), W("y", "Value", "number", true), W("color", "Series", "category"), W("time", "Play axis", "time")], extra: ["tooltip"] },
  scatter: { wells: [W("x", "X axis", "number", true), W("y", "Y axis", "number", true), W("color", "Colour"), W("size", "Size", "number"), W("time", "Play axis", "time")], extra: CARTESIAN_EXTRA },
  bubble: { wells: [W("x", "X axis", "number", true), W("y", "Y axis", "number", true), W("size", "Bubble size", "number", true), W("color", "Colour"), W("time", "Play axis", "time")], extra: CARTESIAN_EXTRA },
  histogram: { wells: [W("x", "Values to bin", "number", true), W("color", "Group", "category"), W("time", "Play axis", "time")], extra: CARTESIAN_EXTRA },
  boxplot: { wells: [W("x", "Group", "category"), W("y", "Values", "number", true), W("color", "Colour", "category"), W("time", "Play axis", "time")], extra: CARTESIAN_EXTRA },
  ridgeline: { wells: [W("x", "Values", "number", true), W("color", "Group", "category", true), W("time", "Play axis", "time")], extra: ["tooltip"] },
  heatmap: { wells: [W("x", "Columns", "any", true), W("y", "Rows", "any", true), W("color", "Cell value", "number"), W("time", "Play axis", "time")], extra: CARTESIAN_EXTRA },
  pie: { wells: [W("x", "Slices", "category", true), W("y", "Value", "number", true), W("time", "Play axis", "time")], extra: ["tooltip"] },
  donut: { wells: [W("x", "Slices", "category", true), W("y", "Value", "number", true), W("time", "Play axis", "time")], extra: ["tooltip"] },
  treemap: { wells: [W("x", "Group", "category", true), W("size", "Size value", "number", true), W("color", "Parent", "category"), W("time", "Play axis", "time")], extra: ["y", "tooltip"] },
  funnel: { wells: [W("x", "Stage", "category", true), W("y", "Value", "number", true), W("time", "Play axis", "time")], extra: ["color", "tooltip"] },
  sankey: { wells: [W("x", "Source", "category", true), W("y", "Target", "category", true), W("size", "Flow value", "number"), W("time", "Play axis", "time")], extra: ["tooltip"] },
  gauge: { wells: [W("y", "Value", "number", true), W("time", "Play axis", "time")], extra: ["x", "color"] },
  calendar: { wells: [W("x", "Date", "time", true), W("color", "Value", "number", true)], extra: ["tooltip"] },
  candlestick: { wells: [W("x", "Date", "time", true), W("time", "Play axis", "time")], extra: ["tooltip"] },
  choropleth: { wells: [W("geo", "Location", "country", true), W("color", "Colour value", "number", true), W("time", "Play axis", "time"), W("tooltip", "Tooltip")], extra: [] },
  geo_scatter: { wells: [W("latitude", "Latitude", "latitude", true), W("longitude", "Longitude", "longitude", true), W("size", "Size", "number"), W("color", "Colour"), W("tooltip", "Tooltip")], extra: ["time"] },
  globe: { wells: [W("latitude", "Latitude", "latitude", true), W("longitude", "Longitude", "longitude", true), W("size", "Size", "number"), W("color", "Colour")], extra: ["tooltip"] },
  scatter3d: { wells: [W("x", "X axis", "number", true), W("y", "Y axis", "number", true), W("z", "Z axis", "number", true), W("color", "Colour"), W("size", "Size", "number"), W("time", "Play axis", "time")], extra: ["tooltip"] },
  bar3d: { wells: [W("x", "X (floor)", "any", true), W("y", "Y (floor)", "any", true), W("z", "Height", "number", true), W("color", "Colour")], extra: ["tooltip"] },
  surface3d: { wells: [W("x", "X axis", "number", true), W("y", "Y axis", "number", true), W("z", "Height (Z)", "number", true)], extra: [] },
  line3d: { wells: [W("x", "X axis", "number", true), W("y", "Y axis", "number", true), W("z", "Z axis", "number", true), W("color", "Colour"), W("time", "Order by", "time")], extra: ["tooltip"] },
  parallel: { wells: [W("tooltip", "Dimensions", "number", true), W("color", "Colour")], extra: [] },
  scatter_matrix: { wells: [W("tooltip", "Dimensions", "number", true), W("color", "Colour")], extra: [] },
  custom: { wells: [], extra: [] },
};

/** Wells for a mark (falls back to a generic X/Y layout). */
export function wellsFor(mark) {
  return MARK_WELLS[mark] || MARK_WELLS.bar;
}

/** Channel ids a mark actually reads (primary + extra), used to prune stale encodings. */
export function channelsFor(mark) {
  const w = wellsFor(mark);
  return new Set([...w.wells.map((x) => x.id), ...w.extra]);
}
