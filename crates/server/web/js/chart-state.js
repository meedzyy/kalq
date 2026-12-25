// Pure, deterministic state machine for the Chart Builder.
// Zero DOM dependencies so it runs identically in the browser and under Node unit tests.

import { CHANNEL_DEFS, MARK_HINTS } from "./chart-marks.js";

/** @type {readonly string[]} */
export const SINGLE_CHANNELS = Object.freeze(CHANNEL_DEFS.filter((c) => !c.multi).map((c) => c.id));

/**
 * Marks that plot raw points, distributions, or custom ECharts specs rather than summing Y per X.
 * Switching to or clearing one of these marks resets Y aggregation to `"none"`.
 * @type {ReadonlySet<string>}
 */
export const NON_AGG_MARKS = new Set([
  "scatter",
  "bubble",
  "scatter3d",
  "parallel",
  "scatter_matrix",
  "ridgeline",
  "boxplot",
  "histogram",
  "candlestick",
  "custom",
  "geo_scatter",
  "globe",
  "surface3d",
  "line3d",
]);

/**
 * @typedef {Object} ChartSource
 * @property {"table"|"sql"} kind
 * @property {string} name
 * @property {string} [sql]
 * @property {string} [label]
 */

/**
 * @typedef {Object} ChannelEncoding
 * @property {string} field
 * @property {string} [aggregate]
 * @property {string} [timeunit]
 * @property {string} [sort]
 * @property {string} [title]
 * @property {Record<string, any>} [scale]
 */

/**
 * @typedef {Object} ChartState
 * @property {ChartSource} source
 * @property {string} mark
 * @property {Record<string, ChannelEncoding | null>} enc
 * @property {string[]} tooltip
 * @property {string} yAgg
 * @property {Record<string, any>} style
 * @property {Record<string, any>} color_scale
 * @property {{ channel: string, n: number, other_label?: string } | null} top_n
 * @property {Record<string, any>} facet_opts
 * @property {Record<string, any>} view3d
 * @property {string} title
 * @property {string | null} autoTitle
 * @property {string} saveName
 * @property {string} subtitle
 * @property {string} source_note
 * @property {Array<Record<string, any>>} annotations
 * @property {string} raw_text
 * @property {number | null} max_marks
 * @property {boolean} showBarRaceTimePrompt
 * @property {number} suggestionsVersion
 * @property {string | null} visual custom visual type name (mark is then "custom")
 * @property {Record<string, { field: string, aggregate?: string }>} slots custom visual slot bindings
 */

/**
 * @typedef {Object} ChartAction
 * @property {string} type
 * @property {ChartSource | string} [source]
 * @property {string} [table]
 * @property {string} [mark]
 * @property {string} [channel]
 * @property {string | null} [field]
 * @property {boolean} [remove]
 * @property {string} [timeunit]
 * @property {string} [aggregate]
 * @property {Record<string, any>} [spec]
 * @property {string} [name]
 * @property {boolean} [autoTitle]
 * @property {number | null} [maxMarks]
 * @property {number | null} [max_marks]
 * @property {number | null} [value]
 * @property {string} [title]
 * @property {string} [saveName]
 * @property {string} [subtitle]
 * @property {string} [source_note]
 * @property {Array<Record<string, any>>} [annotations]
 */

/**
 * Default Y aggregation for a mark type.
 * @param {string} mark
 * @returns {"none"|"sum"}
 */
export function defaultAggForMark(mark) {
  return NON_AGG_MARKS.has(mark) ? "none" : "sum";
}

/**
 * Fresh empty encoding map with every single channel set to `null`.
 * @returns {Record<string, ChannelEncoding | null>}
 */
export function emptyEncodings() {
  /** @type {Record<string, ChannelEncoding | null>} */
  const enc = {};
  for (const ch of SINGLE_CHANNELS) enc[ch] = null;
  return enc;
}

/**
 * Normalize a source payload (string table name or `{ kind, name, sql?, label? }`).
 * @param {ChartSource | string | undefined} src
 * @param {string | undefined} fallbackTable
 * @returns {ChartSource}
 */
function normalizeSource(src, fallbackTable) {
  if (typeof src === "string") return { kind: "table", name: src };
  if (src && typeof src === "object") {
    return {
      kind: src.kind === "sql" ? "sql" : "table",
      name: src.name || "",
      ...(src.sql !== undefined ? { sql: src.sql } : {}),
      ...(src.label !== undefined ? { label: src.label } : {}),
    };
  }
  return { kind: "table", name: fallbackTable || "" };
}

/**
 * Normalize `max_marks`: `null` = server default, `0` = all rows, positive int = explicit limit.
 * @param {unknown} raw
 * @returns {number | null}
 */
function normalizeMaxMarks(raw) {
  if (raw === null || raw === undefined || raw === "") return null;
  const n = Number(raw);
  if (!Number.isFinite(n) || n < 0) return null;
  return Math.floor(n);
}

/**
 * Deep-enough clone of an encodings map so reducers never mutate previous state.
 * @param {Record<string, ChannelEncoding | null>} enc
 * @returns {Record<string, ChannelEncoding | null>}
 */
function cloneEncodings(enc) {
  /** @type {Record<string, ChannelEncoding | null>} */
  const out = {};
  for (const ch of SINGLE_CHANNELS) {
    const e = enc[ch];
    out[ch] = e ? { ...e, ...(e.scale ? { scale: { ...e.scale } } : {}) } : null;
  }
  return out;
}

/**
 * Create a clean initial `ChartState`.
 * @param {Partial<ChartState>} [overrides]
 * @returns {ChartState}
 */
export function initialChartState(overrides = {}) {
  const mark = overrides.mark || "bar";
  const enc = overrides.enc ? cloneEncodings({ ...emptyEncodings(), ...overrides.enc }) : emptyEncodings();
  return {
    source: normalizeSource(overrides.source, undefined),
    mark,
    enc,
    tooltip: Array.isArray(overrides.tooltip) ? [...overrides.tooltip] : [],
    yAgg: overrides.yAgg ?? defaultAggForMark(mark),
    style: overrides.style ? { ...overrides.style } : {},
    color_scale: overrides.color_scale ? { ...overrides.color_scale } : {},
    top_n: overrides.top_n ? { ...overrides.top_n } : null,
    facet_opts: overrides.facet_opts ? { ...overrides.facet_opts } : {},
    view3d: overrides.view3d ? { ...overrides.view3d } : {},
    title: overrides.title || "",
    autoTitle: overrides.autoTitle ?? null,
    saveName: overrides.saveName || "",
    subtitle: overrides.subtitle || "",
    source_note: overrides.source_note || "",
    annotations: Array.isArray(overrides.annotations) ? overrides.annotations.map((a) => ({ ...a })) : [],
    raw_text: overrides.raw_text || "",
    max_marks: normalizeMaxMarks(overrides.max_marks),
    showBarRaceTimePrompt: mark === "bar_race" && !enc.time?.field,
    suggestionsVersion: overrides.suggestionsVersion ?? 0,
    visual: mark === "custom" && overrides.visual ? String(overrides.visual) : null,
    slots: cloneSlots(overrides.slots),
  };
}

/**
 * Copy a slot map, dropping entries without a field.
 * @param {Record<string, any> | undefined | null} slots
 * @returns {Record<string, { field: string, aggregate?: string }>}
 */
function cloneSlots(slots) {
  /** @type {Record<string, { field: string, aggregate?: string }>} */
  const out = {};
  if (!slots || typeof slots !== "object") return out;
  for (const [id, v] of Object.entries(slots)) {
    if (!v?.field) continue;
    out[id] = { field: String(v.field), ...(v.aggregate ? { aggregate: String(v.aggregate) } : {}) };
  }
  return out;
}

/**
 * Pure reducer for Chart Builder state transitions.
 * @param {ChartState} state
 * @param {ChartAction} action
 * @returns {ChartState}
 */
export function reduceChartState(state, action) {
  if (!action || typeof action.type !== "string") return state;

  switch (action.type) {
    case "SET_SOURCE": {
      const nextMark = action.mark || state.mark || "bar";
      const nextSource = normalizeSource(action.source, action.table);
      return {
        ...initialChartState({
          source: nextSource,
          mark: nextMark,
          visual: action.mark ? null : state.visual,
          suggestionsVersion: (state.suggestionsVersion || 0) + 1,
        }),
      };
    }

    case "SET_MARK": {
      const nextMark = action.mark || "bar";
      if (nextMark === state.mark && !state.visual) return state;
      const enc = cloneEncodings(state.enc);
      let yAgg = state.yAgg;
      if (NON_AGG_MARKS.has(nextMark)) {
        yAgg = "none";
        if (enc.y) enc.y = { ...enc.y, aggregate: "none" };
        if (enc.size) enc.size = { ...enc.size, aggregate: "none" };
      } else if (NON_AGG_MARKS.has(state.mark)) {
        yAgg = "sum";
        if (enc.y && (!enc.y.aggregate || enc.y.aggregate === "none")) {
          enc.y = { ...enc.y, aggregate: "sum" };
        }
        if (enc.size && enc.size.aggregate === "none") {
          const rest = { ...enc.size };
          delete rest.aggregate;
          enc.size = rest;
        }
      }
      return {
        ...state,
        mark: nextMark,
        enc,
        yAgg,
        visual: null,
        slots: {},
        showBarRaceTimePrompt: nextMark === "bar_race" && !enc.time?.field,
      };
    }

    case "SET_VISUAL": {
      if (!action.visual) return state;
      const same = state.mark === "custom" && state.visual === action.visual;
      return {
        ...state,
        mark: "custom",
        visual: String(action.visual),
        slots: same ? cloneSlots(state.slots) : cloneSlots(action.slots),
        yAgg: "none",
        showBarRaceTimePrompt: false,
      };
    }

    case "SET_SLOT": {
      if (!state.visual || !action.slot) return state;
      const slots = cloneSlots(state.slots);
      if (action.remove || !action.field) {
        delete slots[action.slot];
      } else {
        const prev = slots[action.slot];
        const agg = action.aggregate !== undefined ? action.aggregate : prev && prev.field === action.field ? prev.aggregate : undefined;
        slots[action.slot] = { field: action.field, ...(agg ? { aggregate: agg } : {}) };
      }
      return { ...state, slots };
    }

    case "SET_CHANNEL": {
      const ch = action.channel;
      if (!ch) return state;
      if (ch === "tooltip") {
        const field = action.field;
        let nextTooltip;
        if (action.remove) {
          nextTooltip = state.tooltip.filter((f) => f !== field);
        } else if (!field) {
          nextTooltip = [];
        } else if (state.tooltip.includes(field)) {
          nextTooltip = [...state.tooltip];
        } else {
          nextTooltip = [...state.tooltip, field];
        }
        return { ...state, tooltip: nextTooltip };
      }
      if (!SINGLE_CHANNELS.includes(ch)) return state;
      const enc = cloneEncodings(state.enc);
      const field = action.field;
      if (!field) {
        enc[ch] = null;
      } else {
        const prev = state.enc[ch];
        const same = !!(prev && prev.field === field);
        /** @type {ChannelEncoding} */
        const next = same ? { ...prev, ...(prev.scale ? { scale: { ...prev.scale } } : {}) } : { field };
        if (ch === "y") {
          next.aggregate =
            next.aggregate || (NON_AGG_MARKS.has(state.mark) ? "none" : prev?.aggregate || state.yAgg || defaultAggForMark(state.mark));
        }
        if (ch === "size" && !prev && NON_AGG_MARKS.has(state.mark)) {
          next.aggregate = "none";
        }
        if (ch === "time" && !same && action.timeunit) {
          next.timeunit = action.timeunit;
        }
        enc[ch] = next;
      }
      return {
        ...state,
        enc,
        showBarRaceTimePrompt: state.mark === "bar_race" && !enc.time?.field,
      };
    }

    case "SET_AGG": {
      const ch = action.channel || "y";
      const agg = action.aggregate || defaultAggForMark(state.mark);
      const enc = cloneEncodings(state.enc);
      if (enc[ch]) {
        enc[ch] = { ...enc[ch], aggregate: agg };
      }
      return {
        ...state,
        enc,
        yAgg: ch === "y" ? agg : state.yAgg,
      };
    }

    case "CLEAR": {
      return initialChartState({
        source: state.source,
        mark: state.mark,
        visual: state.visual,
        suggestionsVersion: state.suggestionsVersion,
      });
    }

    case "LOAD_SAVED": {
      const spec = action.spec || {};
      const mark = spec.mark || "bar";
      const enc = emptyEncodings();
      const rawEnc = spec.encodings || {};
      for (const ch of SINGLE_CHANNELS) {
        const e = rawEnc[ch];
        if (!e?.field) continue;
        /** @type {ChannelEncoding} */
        const o = { field: e.field };
        for (const k of ["aggregate", "timeunit", "sort", "title", "scale"]) {
          if (e[k] !== undefined && e[k] !== null) {
            o[k] = k === "scale" && typeof e[k] === "object" ? { ...e[k] } : e[k];
          }
        }
        if (o.aggregate === "auto" && ch !== "y") delete o.aggregate;
        enc[ch] = o;
      }
      const title = spec.title || "";
      const yAgg = rawEnc.y?.aggregate || defaultAggForMark(mark);
      const source = action.source ? normalizeSource(action.source, undefined) : state.source;
      return {
        source,
        mark,
        enc,
        tooltip: Array.isArray(rawEnc.tooltip) ? rawEnc.tooltip.map((t) => t?.field).filter(Boolean) : [],
        yAgg,
        style: spec.style ? { ...spec.style } : {},
        color_scale: spec.color_scale ? { ...spec.color_scale } : {},
        top_n: spec.top_n ? { ...spec.top_n } : null,
        facet_opts: spec.facet_opts ? { ...spec.facet_opts } : {},
        view3d: spec.view3d ? { ...spec.view3d } : {},
        title,
        autoTitle: action.autoTitle && title ? title : null,
        saveName: action.name || "",
        subtitle: spec.subtitle || "",
        source_note: spec.source_note || "",
        annotations: Array.isArray(spec.annotations) ? spec.annotations.map((a) => ({ ...a })) : [],
        raw_text: spec.raw_option ? JSON.stringify(spec.raw_option, null, 2) : "",
        max_marks: normalizeMaxMarks(spec.max_marks),
        showBarRaceTimePrompt: mark === "bar_race" && !enc.time?.field,
        suggestionsVersion: state.suggestionsVersion,
        visual: mark === "custom" && spec.visual ? String(spec.visual) : null,
        slots: mark === "custom" && spec.visual ? cloneSlots(rawEnc.slots) : {},
      };
    }

    case "SET_MAX_MARKS": {
      const raw = action.maxMarks !== undefined ? action.maxMarks : action.max_marks !== undefined ? action.max_marks : action.value;
      return {
        ...state,
        max_marks: normalizeMaxMarks(raw),
      };
    }

    case "SET_TITLE": {
      return {
        ...state,
        title: action.title ?? "",
        autoTitle: null,
      };
    }

    case "SET_SAVE_NAME": {
      return {
        ...state,
        saveName: action.saveName ?? "",
      };
    }

    default:
      return state;
  }
}

/**
 * Contextual guidance text under the shelves.
 * Hides the Bar race "Pick a Time field" prompt once a `time` field is assigned.
 * @param {ChartState} state
 * @returns {string}
 */
export function chartHintText(state) {
  if (state.mark === "bar_race") {
    return state.showBarRaceTimePrompt
      ? MARK_HINTS.bar_race
      : "Use Play, Pause, or the frame scrubber below to step through frames.";
  }
  if (state.visual) return "";
  return MARK_HINTS[state.mark] || "";
}

/**
 * Format a visible sampling badge when rows were sampled or truncated below total rows.
 * Returns `null` when all rows are plotted or data is aggregated.
 * @param {{ sampled?: boolean, aggregated?: boolean, rows_plotted?: number, rows_source?: number, total_rows?: number } | null | undefined} meta
 * @param {number} [rowsFallback]
 * @returns {string | null}
 */
export function formatSamplingBadge(meta, rowsFallback) {
  if (!meta) return null;
  const total = meta.rows_source ?? meta.total_rows ?? null;
  const plotted = meta.rows_plotted ?? rowsFallback ?? null;
  const isTruncated = !meta.aggregated && total !== null && plotted !== null && Number(plotted) < Number(total);
  if (!meta.sampled && !isTruncated) return null;
  if (total !== null && plotted !== null) {
    return `Showing ${Number(plotted).toLocaleString("en-US")} sampled of ${Number(total).toLocaleString("en-US")} rows`;
  }
  if (plotted !== null) {
    return `Showing ${Number(plotted).toLocaleString("en-US")} sampled rows`;
  }
  return "Showing sampled rows";
}
