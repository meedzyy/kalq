// Tile interactions (Power BI "Edit interactions"): how a click on one tile affects another,
// plus mark dimming for highlight mode. Pure functions: no DOM, unit-tested in node.

export const MODES = ["filter", "highlight", "none"];

export const MODE_INFO = {
  filter: { label: "Filter", tip: "Filter: keep only the rows matching the selection" },
  highlight: { label: "Highlight", tip: "Highlight: keep every mark, dim the ones outside the selection" },
  none: { label: "None", tip: "None: ignore clicks on the source tile" },
};

/** Tile kinds a click can come from, and kinds a click can affect. */
export const isSource = (tile) => tile?.kind === "chart" || tile?.kind === "map";
export const isTarget = (tile) => ["chart", "map", "kpi", "table"].includes(tile?.kind);
/** Modes offered for a target: a KPI has no marks to dim. */
export const modesFor = (tile) => (tile?.kind === "kpi" ? ["filter", "none"] : MODES);

/** Interaction of `tile` with clicks on tile `from`: per-source key, then "*", then filter (mirrors the server). */
export function interactionMode(tile, from) {
  const map = tile?.interactions;
  if (!map || typeof map !== "object") return "filter";
  const v = (from != null && map[from]) || map["*"];
  return MODES.includes(v) ? v : "filter";
}

/**
 * Set `tile.interactions[key] = mode`, keeping the map minimal: a per-source entry equal to the
 * tile default is dropped, a "*" of "filter" is dropped, and an empty map is removed.
 * Returns true when the effective configuration changed.
 */
export function setInteraction(tile, key, mode) {
  if (!MODES.includes(mode)) throw new Error(`use filter, highlight or none (got ${mode})`);
  const before = JSON.stringify(tile.interactions || {});
  const map = { ...(tile.interactions || {}) };
  if (key === "*") {
    if (mode === "filter") delete map["*"];
    else map["*"] = mode;
  } else {
    const dflt = MODES.includes(map["*"]) ? map["*"] : "filter";
    if (mode === dflt) delete map[key];
    else map[key] = mode;
  }
  if (Object.keys(map).length) tile.interactions = map;
  else delete tile.interactions;
  return JSON.stringify(tile.interactions || {}) !== before;
}

// ---------------------------------------------------------------- dimming

const DIM = 0.22;
const DIMMABLE = ["bar", "line", "pie", "scatter", "funnel", "treemap", "effectScatter", "pictorialBar", "heatmap"];
const eq = (a, b) => a != null && b != null && String(a).toLowerCase() === String(b).toLowerCase();

function axisCats(opt) {
  const ax = [].concat(opt.xAxis || [], opt.yAxis || []).find((a) => a && a.type === "category" && Array.isArray(a.data));
  return ax ? ax.data.map((d) => (d && typeof d === "object" ? d.value : d)) : null;
}

const dimObj = (obj) => ({ ...obj, itemStyle: { ...obj.itemStyle, opacity: DIM } });

/**
 * Core: dim every mark for which `keepName(name)` is false, and every series for which
 * `keepSeries(seriesName)` is false. Either predicate may be null (no constraint).
 */
export function dimOption(option, keepName, keepSeries) {
  if (!option || option.baseOption || (!keepName && !keepSeries)) return option;
  const cats = axisCats(option);
  const out = { ...option };
  out.series = (option.series || []).map((s) => {
    if (s.type === "map") {
      if (!keepName) return s;
      return {
        ...s,
        selectedMode: "multiple",
        select: { itemStyle: { borderColor: "#f59e0b", borderWidth: 2 }, label: { show: false } },
        data: (s.data || []).map((d) => ({ ...d, selected: keepName(String(d.name)) })),
      };
    }
    if (!Array.isArray(s.data) || !DIMMABLE.includes(s.type)) return s;
    const pieLike = s.type === "pie" || s.type === "funnel" || s.type === "treemap";
    const seriesOff = keepSeries && !pieLike && s.name !== undefined && !keepSeries(String(s.name));
    if (seriesOff) {
      return { ...s, itemStyle: { ...s.itemStyle, opacity: DIM }, lineStyle: { ...s.lineStyle, opacity: DIM }, areaStyle: s.areaStyle ? { ...s.areaStyle, opacity: DIM * 0.5 } : s.areaStyle, data: s.data.map((d) => dimObj(d && typeof d === "object" && !Array.isArray(d) ? d : { value: d })) };
    }
    // pie/funnel slices are named after the colour (or x) field: both predicates apply to the slice name
    const test = pieLike ? (n) => (!keepName || keepName(n)) && (!keepSeries || keepSeries(n)) : keepName;
    if (!test) return s;
    return {
      ...s,
      data: s.data.map((d, i) => {
        const obj = d && typeof d === "object" && !Array.isArray(d) ? d : { value: d };
        const name = obj.name ?? (cats ? cats[i] : Array.isArray(d) ? d[0] : undefined);
        if (name === undefined || test(String(name))) return obj;
        return dimObj(obj);
      }),
    };
  });
  return out;
}

/** Fade every mark that is not part of the tile's own cross-filter selection (values of its clicked field). */
export function highlightOption(option, values) {
  if (!values?.length) return option;
  const want = new Set(values.map(String));
  return dimOption(option, (n) => want.has(n), null);
}

/**
 * Highlight-mode dimming from a render result: `highlights` = [{field, values}] (server output).
 * Each entry is matched to the chart role carrying that field (x/geo -> mark names, color -> series).
 * Entries for fields the chart does not show are ignored (the server reports them in cross_note).
 */
export function highlightByField(option, highlights, fields = {}) {
  if (!option || !highlights?.length) return option;
  const byName = [];
  const bySeries = [];
  for (const hl of highlights) {
    if (!hl || !Array.isArray(hl.values) || !hl.values.length) continue;
    const set = new Set(hl.values.map(String));
    if (eq(hl.field, fields.x) || eq(hl.field, fields.geo) || eq(hl.field, fields.time)) byName.push(set);
    else if (eq(hl.field, fields.color)) bySeries.push(set);
  }
  const all = (sets) => (sets.length ? (n) => sets.every((s) => s.has(n)) : null);
  return dimOption(option, all(byName), all(bySeries));
}

/** Row predicate for table tiles: true when the row matches every highlight on a shown column. */
export function rowMatcher(columns, highlights) {
  const tests = [];
  for (const hl of highlights || []) {
    const i = (columns || []).findIndex((c) => eq(c, hl?.field));
    if (i >= 0 && Array.isArray(hl.values)) tests.push([i, new Set(hl.values.map(String))]);
  }
  if (!tests.length) return null;
  return (row) => tests.every(([i, set]) => set.has(String(row[i])));
}
