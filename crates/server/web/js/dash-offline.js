/*
 * Kalq dashboard runtime shared by Studio and offline exports.
 *
 * Packaging contract (read before editing):
 *  - This is a CLASSIC script with NO import/export statements. The server inlines it verbatim into
 *    exported dashboard HTML (after ECharts) and calls `KalqOffline.mount(payload, rootEl)`.
 *  - Studio and the node unit tests load it for its side effect (`import "./dash-offline.js"`) and read
 *    `globalThis.KalqOffline`. Top-level code must therefore never touch `document`/`window`.
 *  - Shared pieces: `core` (pure helpers, unit-tested), `ui` (DOM builders used by Studio tiles AND the
 *    offline page, so both look the same), `css.components` (styles for `ui`, injected by both),
 *    `css.tokens` + `css.app` (offline only: Studio already has the design tokens and its own chrome).
 *  - Everything is self-contained: no network, no eval, works from file://.
 */
(function (root) {
  "use strict";

  // =====================================================================================
  // core: pure helpers (no DOM)
  // =====================================================================================

  const PALETTE = ["#4064ee", "#10aa91", "#ed883c", "#9055e9", "#e45076", "#369dbc"];
  const isObj = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
  const str = (v) => (v === null || v === undefined ? "" : String(v));
  const lc = (v) => str(v).toLowerCase();
  const clone = (v) => (v === undefined ? v : JSON.parse(JSON.stringify(v)));

  /** Options of a parameter definition as [{label, value, format?, group?}]. */
  function optionsOf(def) {
    if (!def) return [];
    const mk = (o) => (isObj(o) ? { label: str(o.label ?? o.value), value: o.value ?? o.label, format: o.format, group: o.group } : { label: str(o), value: o });
    if (Array.isArray(def.options) && def.options.length) return def.options.map(mk);
    if (Array.isArray(def.values)) {
      // `labels` (parallel to `values`) come from a second SQL column: show the label, keep the value
      const labels = Array.isArray(def.labels) && def.labels.length === def.values.length ? def.labels : null;
      return def.values.map((v, i) => (labels && !isObj(v) ? { label: str(labels[i] ?? v), value: v } : mk(v)));
    }
    return [];
  }

  /** Normalise a raw parameter definition (YAML or /params payload). */
  function normParam(d) {
    const kind = d && d.kind === "multi" ? "multi" : "select";
    const max = Number(d && d.max);
    return { id: str(d && d.id), label: str((d && (d.label || d.id)) || ""), kind, options: optionsOf(d), default: d ? d.default : undefined, play: !!(d && d.play), max: Number.isFinite(max) && max > 0 ? max : null, sql: d && typeof d.values === "string" ? d.values : d && isObj(d.values) && typeof d.values.sql === "string" ? d.values.sql : null, pages: d && Array.isArray(d.pages) ? d.pages.map(String) : null };
  }
  const normParams = (defs) => (Array.isArray(defs) ? defs.filter((d) => d && d.id).map(normParam) : []);

  /** Option matching `raw` by value, then label (case-insensitive). */
  function findOption(def, raw) {
    if (raw === undefined || raw === null || !def) return null;
    const opts = def.options || optionsOf(def);
    const s = str(raw);
    return opts.find((o) => str(o.value) === s) || opts.find((o) => o.label === s) || opts.find((o) => lc(o.label) === s.toLowerCase()) || null;
  }

  function defaultOf(def) {
    const opts = def.options || [];
    if (def.kind === "multi") {
      const d = def.default;
      return coerceParam(def, Array.isArray(d) ? d : d === undefined || d === null || d === "" ? [] : [d]);
    }
    const d = Array.isArray(def.default) ? def.default[0] : def.default;
    if ((d === "last" || d === "first") && opts.length && !findOption(def, d)) return opts[d === "last" ? opts.length - 1 : 0].value;
    const o = findOption(def, d);
    if (o) return o.value;
    if (d !== undefined && d !== null && !opts.length) return d;
    return opts.length ? opts[0].value : null;
  }

  /** Clamp a value to what the definition allows (unknown values fall back to the default). */
  function coerceParam(def, v) {
    const opts = def.options || [];
    if (def.kind === "multi") {
      const arr = Array.isArray(v) ? v : v === undefined || v === null || v === "" ? [] : [v];
      const out = [];
      for (const x of arr) {
        const o = findOption(def, x);
        const val = o ? o.value : opts.length ? undefined : x;
        if (val !== undefined && !out.some((y) => str(y) === str(val))) out.push(val);
      }
      return def.max ? out.slice(0, def.max) : out;
    }
    const raw = Array.isArray(v) ? v[0] : v;
    const o = findOption(def, raw);
    if (o) return o.value;
    if (!opts.length && raw !== undefined && raw !== null && raw !== "") return raw;
    return defaultOf(def);
  }

  /** Full parameter state: defaults overlaid with `raw` (coerced). */
  function paramState(defs, raw) {
    const out = {};
    for (const d of defs) out[d.id] = raw && Object.prototype.hasOwnProperty.call(raw, d.id) ? coerceParam(d, raw[d.id]) : defaultOf(d);
    return out;
  }

  const sameValue = (a, b) => JSON.stringify(a) === JSON.stringify(b);

  /** URL form: JSON of the values that differ from the defaults ("" when all default). */
  function encodeParams(state, defs) {
    const out = {};
    for (const d of defs) if (state && Object.prototype.hasOwnProperty.call(state, d.id) && !sameValue(state[d.id], defaultOf(d))) out[d.id] = state[d.id];
    return Object.keys(out).length ? JSON.stringify(out) : "";
  }
  function decodeParams(text, defs) {
    let raw = null;
    try {
      raw = text ? JSON.parse(text) : null;
    } catch (_) {
      raw = null;
    }
    return paramState(defs, isObj(raw) ? raw : null);
  }

  function labelOf(def, v) {
    if (!def) return str(v);
    if (Array.isArray(v)) return v.map((x) => (findOption(def, x) || { label: str(x) }).label).join(", ");
    const o = findOption(def, v);
    return o ? o.label : str(v);
  }
  const selectedOption = (def, state) => (def && def.kind !== "multi" ? findOption(def, state[def.id]) : null);

  const TOKEN = /\{\{\s*([A-Za-z_][\w-]*)(?:\.(label|value))?\s*\}\}/g;
  /** Replace {{id}} / {{id.value}} with the value and {{id.label}} with its label. Unknown ids stay. */
  function substitute(text, state, defs) {
    if (typeof text !== "string" || text.indexOf("{{") < 0) return text;
    return text.replace(TOKEN, (m, id, part) => {
      const def = defs.find((d) => d.id === id);
      if (!def || !state || !Object.prototype.hasOwnProperty.call(state, id)) return m;
      const v = state[id];
      if (part === "label") return labelOf(def, v);
      return Array.isArray(v) ? v.map(str).join(", ") : str(v);
    });
  }

  /** Parameter ids referenced by any string inside `obj` ({{id}}) or by an on_click `set`. */
  function refsOf(obj) {
    const out = new Set();
    const walk = (v, key) => {
      if (typeof v === "string") {
        if (key === "set") out.add(v);
        let m;
        TOKEN.lastIndex = 0;
        while ((m = TOKEN.exec(v))) out.add(m[1]);
      } else if (Array.isArray(v)) v.forEach((x) => walk(x, null));
      else if (isObj(v)) for (const k of Object.keys(v)) walk(v[k], k);
    };
    walk(obj, null);
    return out;
  }

  /** Parameters relevant on `page`: explicit `pages` lists win, otherwise anything the page references. */
  function paramsForPage(page, defs) {
    if (!page) return [];
    // a drill's `set` belongs to the target page, so it does not make the control show here
    const tiles = (page.tiles || []).filter((t) => !(t.kind === "text" && (t.modal || t.footer))).map((t) => (isObj(t.on_click) && t.on_click.drill ? { ...t, on_click: null } : t));
    const refs = refsOf({ title: page.title, description: page.description, tiles });
    return defs.filter((d) => (d.pages ? d.pages.includes(page.id) : refs.has(d.id)));
  }

  /**
   * The page's "hero" text tile: a full-width markdown tile in the top row that starts with a heading.
   * In view mode it becomes the page heading (title + description beside the parameter controls).
   */
  function heroTile(page) {
    const cols = (page && page.columns) || 12;
    const t = ((page && page.tiles) || []).find((x) => x.kind === "text" && !x.modal && !x.footer && (x.y || 0) === 0 && (x.x || 0) === 0 && (x.w || 0) >= cols && /^\s*#{1,3}\s/.test(x.markdown || ""));
    return t || null;
  }
  /** Split hero markdown into {title, body}: first heading line and the rest. */
  function heroParts(md) {
    const lines = str(md).split(/\r?\n/);
    const i = lines.findIndex((l) => /^\s*#{1,3}\s/.test(l));
    if (i < 0) return { title: "", body: str(md) };
    return { title: lines[i].replace(/^\s*#{1,3}\s+/, "").trim(), body: lines.slice(i + 1).join("\n").trim() };
  }

  /**
   * Buttons for a drill-through page (Atlas "View history" / "Add to comparison"): for each select
   * parameter this page uses, find a multi parameter elsewhere whose choices contain the selected
   * item (by label, then value) and the first visible page that uses it. Returns
   * [{label, primary, set, value, page}] where `value` is the new multi value.
   */
  function pageActions(dash, page, defs, state) {
    if (!dash || !page || !(page.back || page.hidden)) return [];
    const out = [];
    const pages = (dash.pages || []).filter((p) => !p.hidden);
    for (const sd of paramsForPage(page, defs)) {
      if (sd.kind === "multi") continue;
      const opt = findOption(sd, state[sd.id]);
      const label = opt ? opt.label : str(state[sd.id]);
      for (const md of defs) {
        if (md.kind !== "multi") continue;
        const hit = findOption(md, label) || findOption(md, state[sd.id]);
        if (!hit) continue;
        const target = pages.find((p) => paramsForPage(p, defs).some((d) => d.id === md.id));
        if (!target) continue;
        const cur = Array.isArray(state[md.id]) ? state[md.id] : [];
        const has = cur.some((v) => str(v) === str(hit.value));
        const full = md.max && cur.length >= md.max;
        out.push({ label: "View history", primary: true, set: md.id, value: [hit.value], page: target.id });
        out.push({ label: has ? "Open comparison" : full ? "Replace last comparison" : "Add to comparison", primary: false, set: md.id, value: has ? cur.slice() : full ? cur.slice(0, md.max - 1).concat([hit.value]) : cur.concat([hit.value]), page: target.id });
        return out;
      }
    }
    return out;
  }

  /** Value a click stands for. `from`: "name" | "value" | "series" | a field/column name. */
  function datumValue(from, datum) {
    if (!datum) return undefined;
    if (from === undefined || from === null || from === "name" || from === "label") return datum.name;
    if (from === "value") return datum.value;
    if (from === "series") return datum.series;
    const f = datum.fields || {};
    const key = lc(from);
    if (datum.row && isObj(datum.row)) {
      const k = Object.keys(datum.row).find((x) => lc(x) === key);
      if (k !== undefined) return datum.row[k];
    }
    if (datum.data && isObj(datum.data)) {
      const k = Object.keys(datum.data).find((x) => lc(x) === key);
      if (k !== undefined) return datum.data[k];
    }
    if (lc(f.color) === key && datum.series !== undefined) return datum.series;
    if (lc(f.x) === key || lc(f.geo) === key || lc(f.time) === key) return datum.name;
    return datum.name;
  }

  /**
   * Resolve a tile `on_click` against the clicked datum.
   * Returns {set, value, drill, multi} or null when nothing should happen.
   */
  function resolveClick(onClick, datum, defs) {
    if (!isObj(onClick)) return null;
    const set = onClick.set ? str(onClick.set) : null;
    const drill = onClick.drill ? str(onClick.drill) : null;
    if (!set && !drill) return null;
    let value;
    if (Object.prototype.hasOwnProperty.call(onClick, "value")) value = onClick.value;
    else value = datumValue(onClick.from, datum);
    let multi = false;
    if (set) {
      const def = (defs || []).find((d) => d.id === set);
      if (!def) return drill ? { set: null, value: undefined, drill, multi: false } : null;
      multi = def.kind === "multi";
      if (value === undefined || value === null || value === "") return drill ? { set: null, value: undefined, drill, multi: false } : null;
      const o = findOption(def, value);
      if (o) value = o.value;
      else if ((def.options || []).length) return drill ? { set: null, value: undefined, drill, multi: false } : null;
    }
    return { set, value, drill, multi };
  }

  /** Next state after applying a resolved click. */
  function applyClick(state, action, defs) {
    if (!action || !action.set) return state;
    const def = defs.find((d) => d.id === action.set);
    const next = { ...state };
    if (def && def.kind === "multi") {
      const cur = Array.isArray(state[def.id]) ? state[def.id].slice() : [];
      if (!cur.some((v) => str(v) === str(action.value))) {
        if (def.max && cur.length >= def.max) cur[cur.length - 1] = action.value;
        else cur.push(action.value);
      }
      next[def.id] = coerceParam(def, cur);
    } else next[action.set] = def ? coerceParam(def, action.value) : action.value;
    return next;
  }

  /** Offline snapshot key: JSON of the dependency values in `deps` order. */
  function stateKey(deps, valueOf) {
    return JSON.stringify((deps || []).map((id) => {
      const v = valueOf(id);
      return v === undefined ? null : v;
    }));
  }

  /** Pick the snapshot for the current state; falls back to the first one (flagged `exact: false`). */
  function lookupState(entry, valueOf) {
    if (!entry || !isObj(entry.states)) return { res: null, exact: false };
    const key = stateKey(entry.deps, valueOf);
    if (Object.prototype.hasOwnProperty.call(entry.states, key)) return { res: entry.states[key], exact: true, key };
    // tolerate unset filters encoded as [] vs null
    const alt = stateKey(entry.deps, (id) => {
      const v = valueOf(id);
      if (v === undefined || v === null) return [];
      if (Array.isArray(v) && !v.length) return null;
      return v;
    });
    if (Object.prototype.hasOwnProperty.call(entry.states, alt)) return { res: entry.states[alt], exact: true, key: alt };
    const first = Object.keys(entry.states)[0];
    return { res: first === undefined ? null : entry.states[first], exact: false, key: first };
  }

  /** Keep only the series/rows of the selected multi values (labels or values match, case-insensitive). */
  function applyClientMulti(res, selected, def) {
    const cm = res && res.client_multi;
    if (!cm) return res;
    const keep = new Set();
    for (const v of selected || []) {
      keep.add(lc(v));
      const o = def ? findOption(def, v) : null;
      if (o) keep.add(lc(o.label));
    }
    const ok = (n) => keep.has(lc(n));
    const out = { ...res };
    if (cm.by === "rows") {
      if (res.table) {
        const cols = res.table.columns || [];
        let i = cm.field ? cols.findIndex((c) => lc(c) === lc(cm.field)) : -1;
        if (i < 0) i = 0;
        const rows = (res.table.rows || []).filter((r) => ok(r[i]));
        out.table = { ...res.table, rows, total: rows.length };
      }
      if (res.rank) {
        const rows = (res.rank.rows || []).filter((r) => ok(r.key ?? r.label) || ok(r.label));
        out.rank = { ...res.rank, rows, total: rows.length };
      }
      return out;
    }
    const filt = (o) => {
      if (!isObj(o)) return o;
      const c = { ...o };
      if (Array.isArray(o.series)) c.series = o.series.filter((s) => !s || s.name === undefined || ok(s.name));
      if (isObj(o.legend) && Array.isArray(o.legend.data)) c.legend = { ...o.legend, data: o.legend.data.filter((d) => ok(isObj(d) ? d.name : d)) };
      return c;
    };
    if (res.option) {
      const o = filt(res.option);
      if (o.baseOption) o.baseOption = filt(o.baseOption);
      if (Array.isArray(o.options)) o.options = o.options.map(filt);
      out.option = o;
    }
    return out;
  }

  /** Colour series named after the selected multi values in selection order (matches the chips). */
  function colorBySelection(option, labels, palette) {
    if (!isObj(option) || !labels || !labels.length) return option;
    const pal = palette || PALETTE;
    const idx = new Map(labels.map((l, i) => [lc(l), i]));
    const series = Array.isArray(option.series) ? option.series : null;
    if (!series || !series.length || !series.every((s) => s && idx.has(lc(s.name)))) return option;
    const legend = isObj(option.legend) ? option.legend : option.legend === undefined ? {} : null;
    const order = series.map((s) => s.name).sort((a, b) => idx.get(lc(a)) - idx.get(lc(b)));
    return {
      ...option,
      ...(legend ? { legend: { ...legend, data: order } } : {}),
      series: series.map((s) => {
        const c = pal[idx.get(lc(s.name)) % pal.length];
        return { ...s, itemStyle: { ...(s.itemStyle || {}), color: c }, lineStyle: { ...(s.lineStyle || {}), color: c } };
      }),
    };
  }

  // ---- number formatting (Studio-compatible format objects: {kind, prefix, suffix, decimals, thousands, scale})

  function fmt(v, f) {
    if (v === null || v === undefined || v === "" || !Number.isFinite(+v)) return "–";
    let n = +v;
    const o = typeof f === "string" ? { kind: f } : f || {};
    const thousands = o.thousands !== false;
    let s;
    try {
      if (o.kind === "percent") {
        if (o.scale === "fraction") n *= 100;
        const d = o.decimals ?? 1;
        s = new Intl.NumberFormat("en-US", { minimumFractionDigits: d, maximumFractionDigits: d, useGrouping: thousands }).format(n) + "%";
      } else if (o.kind === "currency") {
        const d = o.decimals ?? 2;
        s = new Intl.NumberFormat("en-US", { style: "currency", currency: str(o.currency || "USD").toUpperCase(), minimumFractionDigits: d, maximumFractionDigits: d, useGrouping: thousands }).format(n);
      } else if (o.compact || (o.decimals === undefined && Math.abs(n) >= 1e6)) {
        s = new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: o.decimals ?? 2 }).format(n);
      } else {
        const d = o.decimals ?? (Number.isInteger(n) ? 0 : 2);
        s = new Intl.NumberFormat("en-US", { minimumFractionDigits: o.decimals ?? 0, maximumFractionDigits: d, useGrouping: thousands }).format(n);
      }
    } catch (_) {
      s = String(n);
    }
    return `${o.prefix || ""}${s}${o.suffix || ""}`;
  }

  /** Format to use for a tile: explicit tile/result format, else the selected option's format of a referenced param. */
  function formatFor(tile, res, defs, state) {
    if (res && isObj(res.format)) return res.format;
    if (tile && isObj(tile.format) && Object.keys(tile.format).length) return tile.format;
    const refs = refsOf(tile || {});
    for (const d of defs || []) {
      if (!refs.has(d.id)) continue;
      const o = selectedOption(d, state || {});
      if (o && o.format) return typeof o.format === "string" ? { kind: o.format } : o.format;
    }
    return tile && typeof tile.format === "string" ? { kind: tile.format } : {};
  }

  /** Rank tile model: rows with display text and bar widths relative to the largest |value|. */
  function rankModel(rank, opts) {
    const o = opts || {};
    const all = Array.isArray(rank && rank.rows) ? rank.rows : [];
    const limit = Number(o.limit) > 0 ? Number(o.limit) : all.length;
    const rows = all.slice(0, limit);
    const max = rows.reduce((m, r) => Math.max(m, Math.abs(+r.value) || 0), 0) || 1;
    return {
      total: rank && Number.isFinite(+rank.total) ? +rank.total : all.length,
      rows: rows.map((r, i) => ({
        n: i + 1,
        label: str(r.label),
        key: r.key ?? r.label,
        sub: r.sub === undefined || r.sub === null ? "" : str(r.sub),
        value: r.value,
        text: fmt(r.value, o.format),
        pct: Number.isFinite(+r.value) ? Math.max(0, Math.min(100, (Math.abs(+r.value) / max) * 100)) : 0,
        neg: +r.value < 0,
      })),
    };
  }

  // ---- gallery

  /** "Economies" -> "economy", "Countries" -> "country", "Years" -> "year". */
  function singular(label) {
    const w = lc(label).trim();
    if (/ies$/.test(w)) return w.slice(0, -3) + "y";
    if (/(ss|us|is)$/.test(w)) return w;
    if (/(ch|sh|x)es$/.test(w)) return w.slice(0, -2);
    return w.replace(/s$/, "");
  }

  function hideRawAxisNames(c) {
    const rawName = (n) => typeof n === "string" && /^[a-z_][a-z0-9_]*$/.test(n);
    for (const ax of ["xAxis", "yAxis"]) {
      if (!c[ax]) continue;
      const one = (a) => (isObj(a) && rawName(a.name) ? { ...a, name: "" } : a);
      c[ax] = Array.isArray(c[ax]) ? c[ax].map(one) : one(c[ax]);
    }
  }

  /**
   * Card-sized chart polish shared by Studio tiles and the offline page: the tile menu owns
   * export, so hide the toolbox; drop slider dataZoom (wheel/drag zoom stays); drop axis names
   * that are raw column identifiers ("value", "year"); hide line markers on long series; keep
   * the legend compact at the top-left and give the grid just enough room for it.
   */
  function tilePolish(option) {
    if (!isObj(option)) return option;
    const fix = (o) => {
      if (!isObj(o)) return o;
      const c = { ...o };
      if (c.toolbox) c.toolbox = Array.isArray(c.toolbox) ? c.toolbox.map((t) => ({ ...t, show: false })) : { ...c.toolbox, show: false };
      if (c.dataZoom) {
        const dz = [].concat(c.dataZoom).filter((z) => !(isObj(z) && (z.type === "slider" || z.type === undefined)));
        c.dataZoom = dz;
      }
      hideRawAxisNames(c);
      const series = Array.isArray(c.series) ? c.series : null;
      const isLine = series && series.length && series.every((x) => isObj(x) && x.type === "line");
      if (isLine) {
        const xa = Array.isArray(c.xAxis) ? c.xAxis[0] : c.xAxis;
        const ds = Array.isArray(c.dataset) ? c.dataset[c.dataset.length - 1] : c.dataset;
        const rows = isObj(ds) && Array.isArray(ds.source) ? ds.source.length : 0;
        const pts = (x) => (Array.isArray(x.data) ? x.data.length : isObj(xa) && Array.isArray(xa.data) ? xa.data.length : rows ? rows / series.length : 0);
        c.series = series.map((x) => (pts(x) > 24 && x.showSymbol === undefined ? { ...x, showSymbol: false } : x));
        const legend = Array.isArray(c.legend) ? null : c.legend;
        const hasLegend = series.length > 1 && (!legend || legend.show !== false);
        if (hasLegend) c.legend = { ...(legend || {}), type: "scroll", top: 0, left: 0, right: "auto", bottom: "auto", orient: "horizontal", icon: "roundRect", itemWidth: 12, itemHeight: 4, itemGap: 14 };
        const g = Array.isArray(c.grid) ? null : c.grid;
        if (!Array.isArray(c.grid)) c.grid = { ...(g || {}), top: hasLegend ? 36 : 14, left: 8, right: 14, bottom: 6, containLabel: true };
      }
      return c;
    };
    // Never mutate the caller's option (a timeline keeps its axes under baseOption).
    const out = fix(option);
    return isObj(out.baseOption) ? { ...out, baseOption: fix(out.baseOption) } : out;
  }

  /**
   * Fit value-axis ticks to the chart's height so labels never overlap in short tiles: about one
   * tick per 40 px of plot (1 to 5 intervals), and ECharts drops any label that still collides.
   * Axes that set their own splitNumber or interval are left alone. `heightPx` is the chart
   * element's height; 0 or unknown leaves the option unchanged.
   */
  function fitAxes(option, heightPx) {
    const H = Number(heightPx) || 0;
    if (!isObj(option) || H <= 0) return option;
    const num = (v, d) => (typeof v === "number" && Number.isFinite(v) ? v : d);
    const fix = (o) => {
      if (!isObj(o) || !o.yAxis) return o;
      const g = Array.isArray(o.grid) ? o.grid[0] : o.grid;
      // grid margins plus the x-axis label row that containLabel adds inside them
      const overhead = num(isObj(g) ? g.top : undefined, 60) + num(isObj(g) ? g.bottom : undefined, 60) + 22;
      const split = Math.max(1, Math.min(5, Math.floor((H - overhead) / 40)));
      const one = (a) => {
        // a value axis: type "value", or no type and no category `data` list
        if (!isObj(a) || (a.type !== undefined && a.type !== "value") || (a.type === undefined && Array.isArray(a.data))) return a;
        if (a.splitNumber !== undefined || a.interval !== undefined) return a;
        return { ...a, splitNumber: split, axisLabel: { ...(isObj(a.axisLabel) ? a.axisLabel : {}), hideOverlap: true } };
      };
      return { ...o, yAxis: Array.isArray(o.yAxis) ? o.yAxis.map(one) : one(o.yAxis) };
    };
    // Never mutate the caller's option (a timeline keeps its axes under baseOption).
    const out = fix(option);
    return isObj(out.baseOption) ? { ...out, baseOption: fix(out.baseOption) } : out;
  }

  /** Year-like columns print as 2025, not 2,025. */
  const isYearCol = (name) => /(^|[^a-z])(year|yr|fy)([^a-z]|$)/i.test(str(name));

  function galleryGroups(items) {
    const out = [];
    for (const it of items || []) if (it && it.group && !out.includes(it.group)) out.push(it.group);
    return out;
  }
  function matches(text, q) {
    const words = lc(q).trim().split(/\s+/).filter(Boolean);
    const t = lc(text);
    return words.every((w) => t.includes(w));
  }
  /** group: null = all; saved: Set of names; onlySaved: only bookmarks. */
  function filterGallery(items, { group = null, query = "", saved = null, onlySaved = false } = {}) {
    return (items || []).filter((it) => it && (!group || it.group === group) && (!onlySaved || (saved && saved.has(it.name))) && matches(`${it.title || it.name} ${it.group || ""} ${it.mark || ""}`, query));
  }
  function toggleSaved(list, name) {
    const arr = Array.isArray(list) ? list.slice() : [];
    const i = arr.indexOf(name);
    if (i >= 0) arr.splice(i, 1);
    else arr.push(name);
    return arr;
  }

  // ---- chart option helpers

  const firstOf = (v) => (Array.isArray(v) ? v[0] : v);
  function readSubtext(t) {
    const item = Array.isArray(t) ? t.find((x) => x && x.subtext) : t;
    return item && typeof item.subtext === "string" ? item.subtext.trim() : "";
  }
  /** Drop ECharts titles (the card header shows them) and return the subtitle. */
  function stripTitles(opt) {
    if (!isObj(opt)) return { option: opt, subtitle: "", title: "" };
    const t = opt.baseOption ? opt.baseOption.title : opt.title;
    const title = str((firstOf(t) || {}).text);
    let subtitle = readSubtext(t);
    const tl = opt.baseOption && opt.baseOption.timeline;
    if (tl && Array.isArray(tl.data) && tl.data.length && subtitle) {
      const f = str(tl.data[0]);
      if (subtitle === f) subtitle = "";
      else if (f && subtitle.endsWith(` — ${f}`)) subtitle = subtitle.slice(0, -(f.length + 3)).trim();
    }
    const out = { ...opt };
    delete out.title;
    if (out.baseOption) {
      out.baseOption = { ...out.baseOption };
      delete out.baseOption.title;
    }
    if (Array.isArray(out.options)) out.options = out.options.map((fr) => (isObj(fr) ? (({ title: _t, ...rest }) => rest)(fr) : fr));
    return { option: out, subtitle, title };
  }

  const isMapOption = (o) => isObj(o) && ((Array.isArray(o.series) ? o.series : [o.series]).some((s) => s && s.type === "map") || !!o.geo);

  /** Legend model for a visualMap: piecewise (quantile groups) or continuous. */
  function legendModel(option, format) {
    if (!isObj(option)) return null;
    const vm = firstOf(option.visualMap || (option.baseOption && option.baseOption.visualMap));
    if (!isObj(vm)) return null;
    const colorsOf = (v) => {
      const c = v && v.inRange && v.inRange.color;
      return Array.isArray(c) ? c : typeof c === "string" ? [c] : null;
    };
    const lbl = (n) => (Number.isFinite(+n) ? fmt(n, format) : str(n));
    if (vm.type === "piecewise" || Array.isArray(vm.pieces) || Array.isArray(vm.categories)) {
      let pieces = Array.isArray(vm.pieces) ? vm.pieces.slice() : (vm.categories || []).map((c) => ({ value: c, label: str(c) }));
      const inColors = colorsOf(vm) || [];
      const num = (v) => v !== undefined && v !== null && v !== "" && Number.isFinite(+v);
      pieces = pieces.map((p, i) => ({ ...p, _i: i, min: num(p.min) ? p.min : num(p.gte) ? p.gte : p.gt, max: num(p.max) ? p.max : num(p.lte) ? p.lte : p.lt }));
      // a piece with only an upper bound is the lowest band
      const lo = (p) => (num(p.min) ? +p.min : num(p.max) ? -Infinity : num(p.value) ? +p.value : p._i);
      pieces.sort((a, b) => lo(a) - lo(b));
      const n = pieces.length;
      const items = pieces.map((p, i) => ({
        color: p.color || (inColors.length ? inColors[Math.round((i / Math.max(1, n - 1)) * (inColors.length - 1))] : PALETTE[0]),
        label: p.label ? str(p.label) : Number.isFinite(+p.min) || Number.isFinite(+p.max) ? `${Number.isFinite(+p.min) ? lbl(p.min) : "≤"} – ${Number.isFinite(+p.max) ? lbl(p.max) : "+"}` : str(p.value),
      }));
      const first = pieces[0] || {};
      const last = pieces[n - 1] || {};
      const [dmin, dmax] = dataRange(option);
      const split = (l, k) => str(l).split(/\s+[\u2013-]\s+/)[k] || str(l);
      return {
        type: "piecewise",
        items,
        lo: Number.isFinite(dmin) ? lbl(dmin) : num(first.min) ? lbl(first.min) : items[0] ? split(items[0].label, 0) : "",
        hi: Number.isFinite(dmax) ? lbl(dmax) : num(last.max) ? lbl(last.max) : items[n - 1] ? split(items[n - 1].label, 1) : "",
      };
    }
    const colors = colorsOf(vm) || ["#dfe9ff", "#1d339f"];
    return { type: "continuous", colors, lo: lbl(vm.min ?? 0), hi: lbl(vm.max ?? 100) };
  }

  /** [min, max] of the numeric values plotted by map series (NaN when none). */
  function dataRange(option) {
    let lo = Infinity;
    let hi = -Infinity;
    const o = option.baseOption || option;
    for (const s of [].concat(o.series || [])) {
      if (!s || s.type !== "map" || !Array.isArray(s.data)) continue;
      for (const d of s.data) {
        const v = isObj(d) ? (Array.isArray(d.value) ? d.value[d.value.length - 1] : d.value) : d;
        if (v !== null && v !== undefined && v !== "" && Number.isFinite(+v)) {
          lo = Math.min(lo, +v);
          hi = Math.max(hi, +v);
        }
      }
    }
    return lo <= hi ? [lo, hi] : [NaN, NaN];
  }

  /** Map tiles: hide the ECharts visualMap (an HTML legend replaces it) and enable panning. */
  function mapPrep(option) {
    if (!isMapOption(option)) return option;
    const hideVm = (vm) => (Array.isArray(vm) ? vm.map((v) => ({ ...v, show: false })) : isObj(vm) ? { ...vm, show: false } : vm);
    const fix = (o) => {
      if (!isObj(o)) return o;
      const c = { ...o };
      if (c.visualMap) c.visualMap = hideVm(c.visualMap);
      // Antarctica (ATA / "Antarctica") only wastes a band of the card: hide it and crop the world to 60°S.
      const world = (s) => s.map === "world" && !s.boundingCoords && !s.center;
      const hideAta = (s) => [...(s.regions || []), ...["ATA", "Antarctica"].map((name) => ({ name, silent: true, itemStyle: { opacity: 0 }, emphasis: { disabled: true }, label: { show: false } }))];
      if (Array.isArray(c.series)) c.series = c.series.map((s) => (s && s.type === "map" ? { scaleLimit: { min: 1, max: 9 }, ...s, roam: s.roam === false ? false : "move", left: s.left ?? 8, right: s.right ?? 8, top: s.top ?? 8, bottom: s.bottom ?? 8, ...(world(s) ? { boundingCoords: [[-180, 84], [180, -58]], regions: hideAta(s) } : {}) } : s));
      return c;
    };
    const out = fix(option);
    if (out.baseOption) out.baseOption = fix(out.baseOption);
    return out;
  }

  // Both gallery renderers strip the chart heading for the dialog. In build_faceted_option,
  // captions are also titles, positioned just above their grids. Restore only their text and
  // placement, keeping the raw column names out of the space between rows.
  function facetCaptions(raw) {
    if (raw.baseOption || !Array.isArray(raw.grid) || raw.grid.length < 2 || !Array.isArray(raw.title)) return [];
    const pct = (v) => typeof v === "string" && /^\d+(?:\.\d+)?%$/.test(v);
    // Rust rounds grid and caption tops independently. At ties the 3.5 point gap
    // can appear as 3.4 or 3.6, so index all three positions in the same column.
    const positions = new Set();
    for (const g of raw.grid) {
      if (!isObj(g) || !pct(g.left) || !pct(g.top)) continue;
      const tenths = Math.round(parseFloat(g.top) * 10) - 35;
      for (const delta of [-1, 0, 1]) positions.add(g.left + "/" + ((tenths + delta) / 10).toFixed(1) + "%");
    }
    return raw.title
      .filter((t) => isObj(t) && typeof t.text === "string" && pct(t.left) && pct(t.top) && positions.has(t.left + "/" + t.top))
      .map(({ text, left, top }) => ({ text, left, top, padding: 0, textStyle: { fontSize: 12, fontWeight: 600 } }));
  }

  // Give the scroll region one plain-text description from the same captions we draw.
  function facetDescription(captions) {
    const names = captions.map((t) => t.text.trim()).filter(Boolean);
    return names.length ? "Panels: " + names.join(", ") : "";
  }

  function facetLabel(title, hint = "scroll horizontally") {
    const name = str(title).trim();
    return (name && name.toLowerCase() !== "chart" ? name + " chart" : "Chart") + ", " + hint;
  }

  /** Line charts with many series get All/None + per-series toggles in the detail view. */
  function seriesToggles(option) {
    const o = isObj(option) ? option.baseOption || option : null;
    const s = o && Array.isArray(o.series) ? o.series : [];
    const lines = s.filter((x) => x && x.type === "line" && x.name !== undefined);
    if (lines.length < 8) return null;
    return [...new Set(lines.map((x) => str(x.name)))];
  }

  function csv(columns, rows) {
    const q = (v) => {
      const s = v === null || v === undefined ? "" : typeof v === "object" ? JSON.stringify(v) : String(v);
      return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
    };
    return [columns.map(q).join(","), ...rows.map((r) => r.map(q).join(","))].join("\n") + "\n";
  }
  // Long whole numbers arrive as text, so that no digit is lost.
  const isWhole = (v) => (typeof v === "number" ? Number.isSafeInteger(v) : typeof v === "string" && /^-?\d+$/.test(v));
  function sortRows(rows, i, dir) {
    return rows.slice().sort((a, b) => {
      const x = a[i];
      const y = b[i];
      if (x === y) return 0;
      if (x === null || x === undefined) return 1;
      if (y === null || y === undefined) return -1;
      if (isWhole(x) && isWhole(y)) {
        const p = BigInt(x);
        const q = BigInt(y);
        return p === q ? 0 : (p < q ? -1 : 1) * dir;
      }
      return (typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y), undefined, { numeric: true })) * dir;
    });
  }
  const searchRows = (rows, q) => (q && q.trim() ? rows.filter((r) => matches(r.map(str).join(" "), q)) : rows);

  /** Page that a parameter drills to (first tile on_click that sets it and drills). */
  function drillFor(dash, paramId) {
    for (const p of (dash && dash.pages) || []) for (const t of p.tiles || []) if (isObj(t.on_click) && t.on_click.drill && t.on_click.set === paramId) return { page: t.on_click.drill, set: paramId };
    return null;
  }

  /** Search palette entries over pages, tiles, parameter values and gallery charts. */
  function searchItems({ dash, defs, gallery, state }) {
    const items = [];
    const visible = ((dash && dash.pages) || []).filter((p) => !p.hidden);
    for (const p of visible) items.push({ kind: "page", label: substitute(p.title || p.id, state, defs), sub: "Page", page: p.id });
    for (const p of (dash && dash.pages) || []) {
      for (const t of p.tiles || []) {
        if (t.kind === "text" && t.footer) continue;
        const title = substitute(t.title || (t.kind === "text" && t.modal ? "About" : ""), state, defs);
        if (!title) continue;
        items.push({ kind: t.kind === "text" && t.modal ? "about" : "tile", label: title, sub: `${p.hidden ? "Detail" : p.title || p.id}`, page: p.id, tile: t.id });
      }
    }
    for (const g of gallery || []) items.push({ kind: "chart", label: g.title || g.name, sub: [g.group, g.mark].filter(Boolean).join(" · ") || "Chart", chart: g.name });
    for (const d of defs || []) {
      if (d.play && d.options.length > 40) continue;
      const drill = drillFor(dash, d.id);
      for (const o of d.options) items.push({ kind: "param", label: o.label, sub: `${d.label}${o.group ? ` · ${o.group}` : ""}`, param: d.id, value: o.value, drill: drill ? drill.page : null });
    }
    return items;
  }
  const KIND_RANK = { page: 0, about: 1, param: 2, tile: 3, chart: 4 };
  function searchFilter(items, q, limit) {
    const query = lc(q).trim();
    let out = items.filter((it) => matches(`${it.label} ${it.sub || ""}`, query));
    if (!query) out = out.filter((it) => it.kind === "page" || it.kind === "about" || it.kind === "tile");
    else {
      const score = (it) => (lc(it.label).startsWith(query) ? 0 : lc(it.label).includes(query) ? 1 : 2) * 10 + (KIND_RANK[it.kind] ?? 5);
      out = out.map((it, i) => [score(it), i, it]).sort((a, b) => a[0] - b[0] || a[1] - b[1]).map((x) => x[2]);
    }
    return out.slice(0, limit || 60);
  }

  /** Index of the next frame for a play control; -1 when finished. */
  const nextPlay = (i, n) => (n <= 0 ? -1 : i + 1 < n ? i + 1 : -1);

  const core = {
    PALETTE,
    optionsOf,
    normParam,
    normParams,
    findOption,
    defaultOf,
    coerceParam,
    paramState,
    encodeParams,
    decodeParams,
    labelOf,
    selectedOption,
    substitute,
    refsOf,
    paramsForPage,
    heroTile,
    heroParts,
    pageActions,
    datumValue,
    resolveClick,
    applyClick,
    stateKey,
    lookupState,
    applyClientMulti,
    colorBySelection,
    fmt,
    formatFor,
    rankModel,
    galleryGroups,
    singular,
    isYearCol,
    tilePolish,
    facetCaptions,
    facetDescription,
    facetLabel,
    fitAxes,
    filterGallery,
    toggleSaved,
    matches,
    stripTitles,
    isMapOption,
    legendModel,
    mapPrep,
    seriesToggles,
    csv,
    sortRows,
    searchRows,
    drillFor,
    searchItems,
    searchFilter,
    nextPlay,
    sameValue,
    clone,
  };

  // =====================================================================================
  // ui: DOM builders shared by Studio and the offline page
  // =====================================================================================

  function h(tag, attrs, ...kids) {
    const el = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") el.className = v;
      else if (k === "text") el.textContent = v;
      else if (k === "style" && isObj(v)) Object.assign(el.style, v);
      else if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2), v);
      else el.setAttribute(k, v === true ? "" : v);
    }
    for (const kid of kids.flat(Infinity)) if (kid !== null && kid !== undefined && kid !== false) el.append(kid.nodeType ? kid : document.createTextNode(String(kid)));
    return el;
  }

  const ICONS = {
    play: '<path d="M8 5.5v13l10.5-6.5z" fill="currentColor" stroke="none"/>',
    pause: '<path d="M8.5 5.5v13M15.5 5.5v13" stroke-width="2.6"/>',
    search: '<path d="M21 21l-4.6-4.6M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0"/>',
    moon: '<path d="M20.5 14.5A8.5 8.5 0 0 1 9.5 3.5a8.5 8.5 0 1 0 11 11"/>',
    sun: '<path d="M12 3v1.5M12 19.5V21M3 12h1.5M19.5 12H21M5.6 5.6l1.1 1.1M17.3 17.3l1.1 1.1M5.6 18.4l1.1-1.1M17.3 6.7l1.1-1.1M16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0"/>',
    info: '<path d="M21.5 12a9.5 9.5 0 1 1-19 0 9.5 9.5 0 0 1 19 0M12 11v6M12 7.2v.4"/>',
    close: '<path d="M6 6l12 12M18 6L6 18"/>',
    plus: '<path d="M12 5v14M5 12h14"/>',
    minus: '<path d="M5 12h14"/>',
    reset: '<path d="M4 12a8 8 0 1 0 2.4-5.7M4 4.5V9h4.5"/>',
    bookmark: '<path d="M6.5 3.5h11v17l-5.5-3.8-5.5 3.8z"/>',
    bookmarked: '<path d="M6.5 3.5h11v17l-5.5-3.8-5.5 3.8z" fill="currentColor"/>',
    download: '<path d="M12 3.5v11m-4.5-4.5 4.5 4.5 4.5-4.5M4.5 15v5h15v-5"/>',
    back: '<path d="M19 12H5m6-6-6 6 6 6"/>',
    next: '<path d="M5 12h14m-6-6 6 6-6 6"/>',
    expand: '<path d="M4 9V4h5M20 15v5h-5M15 4h5v5M9 20H4v-5"/>',
    collapse: '<path d="M9 4v5H4M15 20v-5h5M20 9h-5V4M4 15h5v5"/>',
    caret: '<path d="M7 10l5 5 5-5"/>',
    up: '<path d="M12 19V5m-6 6 6-6 6 6"/>',
    down: '<path d="M12 5v14m-6-6 6 6 6-6"/>',
    globe: '<path d="M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M3 12h18M12 3c-4.5 5-4.5 13 0 18M12 3c4.5 5 4.5 13 0 18"/>',
  };
  function icon(name, size) {
    const s = size || 16;
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("width", s);
    svg.setAttribute("height", s);
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.9");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("class", `kq-i kq-i-${name}`);
    svg.innerHTML = ICONS[name] || "";
    return svg;
  }

  const reducedMotion = () => {
    try {
      return !!(root.matchMedia && root.matchMedia("(prefers-reduced-motion: reduce)").matches);
    } catch (_) {
      return false;
    }
  };

  function downloadBlob(blob, filename) {
    const url = URL.createObjectURL(blob);
    const a = h("a", { href: url, download: filename });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 2000);
  }
  const safeFile = (s) => str(s).replace(/[^\p{L}\p{N}._ -]+/gu, "").trim().replace(/\s+/g, "-").slice(0, 80) || "chart";

  // ---- anchored popover (search select)

  let openPop = null;
  function closePop() {
    if (!openPop) return;
    const p = openPop;
    openPop = null;
    p.cleanup();
  }
  function popover(anchor, build, { label = "Options", className = "" } = {}) {
    closePop();
    const box = h("div", { class: `kq-pop ${className}`, role: "dialog", "aria-label": label });
    const host = anchor.closest("dialog") || document.body;
    host.append(box);
    const place = () => {
      const r = anchor.getBoundingClientRect();
      const w = Math.max(r.width, box.offsetWidth);
      const left = Math.max(8, Math.min(r.left, innerWidth - w - 8));
      const below = innerHeight - r.bottom;
      box.style.left = `${left}px`;
      box.style.minWidth = `${Math.max(220, r.width)}px`;
      if (below < 280 && r.top > below) {
        box.style.top = "";
        box.style.bottom = `${innerHeight - r.top + 6}px`;
      } else {
        box.style.bottom = "";
        box.style.top = `${r.bottom + 6}px`;
      }
    };
    const away = (e) => {
      if (!box.contains(e.target) && !anchor.contains(e.target)) closePop();
    };
    const key = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        closePop();
        anchor.focus();
      }
    };
    const pop = {
      box,
      cleanup: () => {
        box.remove();
        document.removeEventListener("pointerdown", away, true);
        box.removeEventListener("keydown", key);
        removeEventListener("resize", place);
        anchor.setAttribute("aria-expanded", "false");
      },
    };
    openPop = pop;
    build(box, closePop);
    place();
    anchor.setAttribute("aria-expanded", "true");
    setTimeout(() => document.addEventListener("pointerdown", away, true), 0);
    box.addEventListener("keydown", key);
    addEventListener("resize", place);
    return pop;
  }

  /** Searchable option list inside a popover (keyboard: arrows, Enter, Esc). */
  function listPicker(box, items, current, onPick, { placeholder = "Search…", close } = {}) {
    const input = h("input", { type: "search", class: "kq-pop-search", placeholder, "aria-label": placeholder });
    const list = h("div", { class: "kq-pop-list", role: "listbox" });
    let active = 0;
    let shown = [];
    const paint = () => {
      shown = items.filter((it) => matches(`${it.label} ${it.group || ""}`, input.value)).slice(0, 300);
      list.textContent = "";
      let lastGroup = null;
      shown.forEach((it, i) => {
        if (it.group && it.group !== lastGroup && !input.value) list.append(h("div", { class: "kq-pop-group", text: it.group }));
        lastGroup = it.group;
        const on = str(it.value) === str(current);
        list.append(h("button", { type: "button", role: "option", class: `kq-opt${i === active ? " active" : ""}${on ? " on" : ""}`, "aria-selected": on ? "true" : "false", "data-value": str(it.value), onclick: () => (onPick(it), close && close()) }, h("span", { text: it.label }), it.sub ? h("small", { text: it.sub }) : null));
      });
      if (!shown.length) list.append(h("div", { class: "kq-pop-empty", text: "No matches" }));
    };
    input.addEventListener("input", () => ((active = 0), paint()));
    input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        active = Math.max(0, Math.min(shown.length - 1, active + (e.key === "ArrowDown" ? 1 : -1)));
        paint();
        list.querySelector(".kq-opt.active")?.scrollIntoView({ block: "nearest" });
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (shown[active]) {
          onPick(shown[active]);
          close && close();
        }
      }
    });
    const ci = items.findIndex((it) => str(it.value) === str(current));
    if (ci > 0) active = 0;
    paint();
    box.append(input, list);
    setTimeout(() => {
      input.focus();
      list.querySelector(".kq-opt.on")?.scrollIntoView({ block: "center" });
    }, 0);
  }

  // ---- play controller

  function createPlayer(onState) {
    const p = {
      id: null,
      timer: null,
      isPlaying: (id) => p.id === id && !!p.timer,
      stop() {
        clearInterval(p.timer);
        p.timer = null;
        const was = p.id;
        p.id = null;
        if (was && onState) onState(was, false);
      },
      /** values: allowed values in order; get/set read and write the current value. */
      toggle(id, values, get, set) {
        if (p.isPlaying(id)) return p.stop();
        p.stop();
        if (!values.length) return;
        let i = values.findIndex((v) => str(v) === str(get()));
        if (i < 0 || i >= values.length - 1) {
          i = 0;
          set(values[0]);
        }
        p.id = id;
        const step = reducedMotion() ? 1400 : 800;
        p.timer = setInterval(() => {
          const cur = values.findIndex((v) => str(v) === str(get()));
          const n = nextPlay(cur < 0 ? i : cur, values.length);
          if (n < 0) return p.stop();
          i = n;
          set(values[n]);
          if (nextPlay(n, values.length) < 0) p.stop();
        }, step);
        if (onState) onState(id, true);
      },
    };
    return p;
  }

  // ---- parameter controls

  /**
   * One parameter control. ctx: {player, onPick(def, value), pickDialog(def)?}
   *  - play params: Play button + slider + value label (keyboard: slider arrows, Space/Enter on Play)
   *  - multi: coloured chips with x and "+ Add" (search dialog, honours max)
   *  - select with <= 3 options: segmented control; long lists: searchable combobox; else <select>.
   */
  function paramControl(def, value, onChange, ctx) {
    const c = ctx || {};
    const wrap = h("div", { class: `kq-param kq-param-${def.kind}${def.play ? " kq-param-play" : ""}`, "data-param": def.id });
    const opts = def.options;
    const cap = h("span", { class: "kq-param-label", text: def.label });
    if (def.kind === "multi") {
      const vals = Array.isArray(value) ? value : [];
      const chips = h("div", { class: "kq-chips", role: "list", "aria-label": def.label });
      vals.forEach((v, i) => {
        const color = PALETTE[i % PALETTE.length];
        chips.append(
          h(
            "span",
            { class: "kq-chip", role: "listitem", "data-value": str(v) },
            h("i", { class: "kq-dot", style: { background: color }, "aria-hidden": "true" }),
            h("span", { class: "kq-chip-label", text: labelOf(def, v) }),
            vals.length > 1 ? h("button", { type: "button", class: "kq-chip-x", "aria-label": `Remove ${labelOf(def, v)}`, title: "Remove", onclick: () => onChange(vals.filter((x) => str(x) !== str(v))) }, icon("close", 13)) : null
          )
        );
      });
      const full = def.max && vals.length >= def.max;
      const add = h("button", { type: "button", class: "kq-link kq-add", "data-add": def.id, title: full ? `Up to ${def.max}; picking another replaces the last` : "" }, icon("plus", 14), full ? "Replace" : `Add ${singular(def.label) || "value"}`);
      add.addEventListener("click", () =>
        searchDialog({
          title: `Add ${singular(def.label)}`,
          placeholder: `Search ${lc(def.label)}…`,
          items: opts.filter((o) => !vals.some((v) => str(v) === str(o.value))).map((o) => ({ label: o.label, sub: o.group || str(o.value), value: o.value })),
          onPick: (it) => {
            const next = vals.slice();
            if (def.max && next.length >= def.max) next[next.length - 1] = it.value;
            else next.push(it.value);
            onChange(next);
          },
        })
      );
      chips.append(add);
      wrap.append(chips);
      return wrap;
    }
    if (def.play && opts.length > 1) {
      const idx = Math.max(0, opts.findIndex((o) => str(o.value) === str(value)));
      const playing = !!(c.player && c.player.isPlaying(def.id));
      const btn = h("button", { type: "button", class: "kq-play-btn", "aria-label": playing ? `Pause ${def.label}` : `Play through ${def.label}`, "aria-pressed": playing ? "true" : "false", title: playing ? "Pause" : "Play" }, icon(playing ? "pause" : "play", 16));
      btn.addEventListener("click", () => c.player && c.player.toggle(def.id, opts.map((o) => o.value), () => (c.get ? c.get(def.id) : value), (v) => onChange(v)));
      const range = h("input", { type: "range", class: "kq-play-range", min: 0, max: opts.length - 1, step: 1, value: idx, "aria-label": def.label, "aria-valuetext": opts[idx] ? opts[idx].label : "" });
      const out = h("b", { class: "kq-play-val", "aria-live": "polite", text: opts[idx] ? opts[idx].label : "" });
      range.style.setProperty("--kq-fill", `${(idx / Math.max(1, opts.length - 1)) * 100}%`);
      range.addEventListener("input", () => {
        const o = opts[+range.value];
        out.textContent = o ? o.label : "";
        range.style.setProperty("--kq-fill", `${(+range.value / Math.max(1, opts.length - 1)) * 100}%`);
        if (c.player && c.player.isPlaying(def.id)) c.player.stop();
        if (o) onChange(o.value);
      });
      wrap.append(btn, h("span", { class: "kq-play-min", text: opts[0].label }), range, out);
      return wrap;
    }
    if (opts.length && opts.length <= 3) {
      const seg = h("div", { class: "kq-seg", role: "radiogroup", "aria-label": def.label });
      opts.forEach((o) => {
        const on = str(o.value) === str(value);
        seg.append(h("button", { type: "button", role: "radio", class: `kq-seg-btn${on ? " on" : ""}`, "aria-checked": on ? "true" : "false", tabindex: on ? "0" : "-1", "data-value": str(o.value), text: o.label, onclick: () => onChange(o.value) }));
      });
      seg.addEventListener("keydown", (e) => {
        const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
        if (!d) return;
        e.preventDefault();
        const i = opts.findIndex((o) => str(o.value) === str(value));
        const n = opts[(i + d + opts.length) % opts.length];
        onChange(n.value);
        setTimeout(() => document.querySelector(`.kq-param[data-param="${def.id}"] .kq-seg-btn.on`)?.focus(), 0);
      });
      wrap.append(cap, seg);
      return wrap;
    }
    if (opts.length > 12) {
      const cur = findOption(def, value);
      const btn = h("button", { type: "button", class: "kq-combo", "aria-haspopup": "listbox", "aria-expanded": "false", "aria-label": `${def.label}: ${cur ? cur.label : "choose"}` }, h("span", { class: "kq-combo-val", text: cur ? cur.label : "Choose…" }), icon("caret", 14));
      btn.addEventListener("click", () => popover(btn, (box, close) => listPicker(box, opts.map((o) => ({ label: o.label, value: o.value, group: o.group })), value, (it) => onChange(it.value), { placeholder: `Search ${lc(def.label)}…`, close }), { label: def.label }));
      btn.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          const i = opts.findIndex((o) => str(o.value) === str(value));
          const n = opts[Math.max(0, Math.min(opts.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))];
          if (n) onChange(n.value);
        }
      });
      wrap.append(cap, btn);
      return wrap;
    }
    const sel = h("select", { class: "kq-select", "aria-label": def.label });
    let lastGroup = null;
    let grp = null;
    for (const o of opts) {
      const opt = h("option", { value: str(o.value), text: o.label });
      if (str(o.value) === str(value)) opt.selected = true;
      if (o.group) {
        if (o.group !== lastGroup) {
          grp = h("optgroup", { label: o.group });
          sel.append(grp);
          lastGroup = o.group;
        }
        grp.append(opt);
      } else sel.append(opt);
    }
    if (!opts.length) sel.append(h("option", { value: str(value), text: str(value) || "—" }));
    sel.addEventListener("change", () => {
      const o = opts.find((x) => str(x.value) === sel.value);
      onChange(o ? o.value : sel.value);
    });
    wrap.append(cap, sel);
    return wrap;
  }

  // ---- dialogs

  function modal(title, body, { wide = false, className = "", onClose, head } = {}) {
    closePop();
    const dlg = h("dialog", { class: `kq-modal${wide ? " wide" : ""} ${className}`, "aria-label": typeof title === "string" ? title : "Dialog" });
    const close = h("button", { type: "button", class: "kq-icon-btn kq-close", "aria-label": "Close", onclick: () => dlg.close() }, icon("close", 18));
    dlg.append(h("div", { class: "kq-modal-head" }, h("div", { class: "kq-modal-title" }, typeof title === "string" ? h("h2", { text: title }) : title), head || null, close), h("div", { class: "kq-modal-body" }, body));
    dlg.addEventListener("click", (e) => {
      if (e.target === dlg) dlg.close();
    });
    dlg.addEventListener("close", () => {
      dlg.remove();
      if (onClose) onClose();
    });
    (document.querySelector(".kq-app") || document.body).append(dlg);
    dlg.showModal();
    return dlg;
  }

  /** Command-palette style search. items: [{label, sub, kind?}] ; onPick(item). */
  function searchDialog({ title = "Search", placeholder = "Search…", items, onPick, hint, filter }) {
    const input = h("input", { type: "search", class: "kq-pal-input", placeholder, "aria-label": placeholder, autocomplete: "off" });
    const list = h("div", { class: "kq-pal-list", role: "listbox", "aria-label": "Results" });
    const body = h("div", { class: "kq-pal" }, h("div", { class: "kq-pal-field" }, icon("search", 18), input), list, hint ? h("p", { class: "kq-pal-hint", text: hint }) : null);
    let shown = [];
    let active = 0;
    const KLABEL = { page: "Page", tile: "Tile", param: "Value", chart: "Chart", about: "Info" };
    const pick = (it) => {
      dlg.close();
      onPick(it);
    };
    const paint = () => {
      shown = filter ? filter(items, input.value) : items.filter((it) => matches(`${it.label} ${it.sub || ""}`, input.value)).slice(0, 80);
      active = Math.min(active, Math.max(0, shown.length - 1));
      list.textContent = "";
      shown.forEach((it, i) =>
        list.append(
          h(
            "button",
            { type: "button", role: "option", class: `kq-pal-item${i === active ? " active" : ""}`, "aria-selected": i === active ? "true" : "false", "data-kind": it.kind || "", onclick: () => pick(it), onmousemove: () => i !== active && ((active = i), mark()) },
            it.kind ? h("span", { class: `kq-pal-kind k-${it.kind}`, text: KLABEL[it.kind] || it.kind }) : null,
            h("span", { class: "kq-pal-label", text: it.label }),
            it.sub ? h("small", { text: it.sub }) : null
          )
        )
      );
      if (!shown.length) list.append(h("p", { class: "kq-pal-empty", text: "No results found." }));
    };
    const mark = () => list.querySelectorAll(".kq-pal-item").forEach((b, i) => (b.classList.toggle("active", i === active), b.setAttribute("aria-selected", i === active ? "true" : "false")));
    input.addEventListener("input", () => ((active = 0), paint()));
    input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        active = Math.max(0, Math.min(shown.length - 1, active + (e.key === "ArrowDown" ? 1 : -1)));
        mark();
        list.children[active]?.scrollIntoView({ block: "nearest" });
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (shown[active]) pick(shown[active]);
      }
    });
    const dlg = modal(title, body, { className: "kq-search" });
    paint();
    input.focus();
    return dlg;
  }

  // ---- tiles

  function sparkline(vals, color) {
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("class", "kq-spark");
    svg.setAttribute("viewBox", "-2 0 116 54");
    svg.setAttribute("preserveAspectRatio", "none");
    svg.setAttribute("aria-hidden", "true");
    const v = (vals || []).map(Number).filter(Number.isFinite);
    if (v.length < 2) return svg;
    const lo = Math.min(...v);
    const hi = Math.max(...v);
    const pts = v.map((x, i) => [((i * 110) / (v.length - 1)).toFixed(2), (46 - (38 * (x - lo)) / (hi - lo || 1)).toFixed(2)]);
    const id = `kqg${Math.random().toString(36).slice(2, 8)}`;
    svg.innerHTML = `<defs><linearGradient id="${id}" x2="0" y2="1"><stop stop-color="${color}" stop-opacity=".24"/><stop offset="1" stop-color="${color}" stop-opacity="0"/></linearGradient></defs><polygon points="0,54 ${pts.map((p) => p.join(",")).join(" ")} 110,54" fill="url(#${id})"/><polyline points="${pts.map((p) => p.join(",")).join(" ")}" stroke="${color}" fill="none" stroke-linejoin="round" stroke-linecap="round" stroke-width="2.3" vector-effect="non-scaling-stroke"/><circle cx="110" cy="${pts[pts.length - 1][1]}" r="3.2" fill="${color}"/>`;
    return svg;
  }

  /** KPI card body. opts: {format, goodDown, color, vs, deltaMode: "pct"|"pp"} */
  function kpi(k, opts) {
    const o = opts || {};
    const f = o.format || {};
    const d = k && k.delta_pct;
    const abs = k && k.delta;
    const pp = o.deltaMode === "pp" || (o.deltaMode !== "pct" && (f.kind === "percent" || /^\s*%/.test(str(f.suffix))));
    const shown = pp ? abs : d;
    const has = shown !== null && shown !== undefined && Number.isFinite(+shown);
    const dir = has ? Math.sign(+shown) : 0;
    const good = o.goodDown ? -dir : dir;
    const txt = has ? (pp ? `${fmt(Math.abs(+shown), { decimals: 2 })} pp` : `${fmt(Math.abs(+shown), { decimals: Math.abs(+shown) < 10 ? 2 : 1 })}%`) : "";
    const delta = has
      ? h("span", { class: `kq-kpi-delta ${good > 0 ? "pos" : good < 0 ? "neg" : "flat"}`, title: abs !== null && abs !== undefined ? `Change: ${fmt(abs, f)}` : "" }, dir ? icon(dir > 0 ? "up" : "down", 13) : null, h("span", { text: txt }), h("span", { class: "kq-sr", text: dir > 0 ? " increase" : dir < 0 ? " decrease" : " no change" }))
      : null;
    const color = o.color || PALETTE[0];
    return h("div", { class: "kq-kpi" }, h("strong", { class: "kq-kpi-value kpi-value", text: fmt(k && k.value, f) }), h("div", { class: "kq-kpi-foot" }, delta, h("small", { class: "kq-kpi-vs", text: has ? o.vs || "vs prior" : "No prior comparison" })), sparkline(k && k.spark, color));
  }

  /** Atlas-style ranked list. model: core.rankModel(); opts: {onPick(row), selected (key), clickable} */
  function rankList(model, opts) {
    const o = opts || {};
    const list = h("ol", { class: "kq-rank" });
    for (const r of model.rows) {
      const on = o.selected !== undefined && o.selected !== null && (str(r.key) === str(o.selected) || r.label === str(o.selected));
      const row = h(
        o.clickable ? "button" : "div",
        { class: `kq-rank-row${on ? " on" : ""}`, type: o.clickable ? "button" : undefined, "data-label": r.label, title: o.clickable ? `${r.label}: ${r.text}` : undefined, onclick: o.clickable ? () => o.onPick && o.onPick(r) : undefined },
        h("small", { class: "kq-rank-no", text: String(r.n) }),
        h("span", { class: "kq-rank-label" }, h("span", { class: "kq-rank-name", text: r.label }), r.sub ? h("small", { class: "kq-rank-sub", text: r.sub }) : null),
        h("span", { class: `kq-track${r.neg ? " neg" : ""}`, "aria-hidden": "true" }, h("i", { style: { width: `${r.pct.toFixed(1)}%` } })),
        h("b", { class: "kq-rank-val", text: r.text })
      );
      list.append(h("li", {}, row));
    }
    if (!model.rows.length) list.append(h("li", { class: "kq-empty", text: "No observations for this selection." }));
    return list;
  }

  function mapLegend(lg) {
    if (!lg) return null;
    const el = h("div", { class: "kq-legend", role: "img" });
    if (lg.type === "piecewise") {
      el.setAttribute("aria-label", `Colour scale in ${lg.items.length} groups from ${lg.lo} to ${lg.hi}`);
      el.append(h("span", { class: "kq-legend-lo", text: lg.lo }), h("span", { class: "kq-legend-scale", title: `${lg.items.length} groups, low to high` }, lg.items.map((it) => h("i", { style: { background: it.color }, title: it.label }))), h("span", { class: "kq-legend-hi", text: lg.hi }));
    } else {
      el.setAttribute("aria-label", `Colour scale from ${lg.lo} to ${lg.hi}`);
      el.append(h("span", { class: "kq-legend-lo", text: lg.lo }), h("span", { class: "kq-legend-grad", style: { background: `linear-gradient(90deg, ${lg.colors.join(", ")})` } }), h("span", { class: "kq-legend-hi", text: lg.hi }));
    }
    el.append(h("i", { class: "kq-legend-na", "aria-hidden": "true" }), h("span", { text: "No data" }));
    return el;
  }

  /** + / - / reset overlay driving the map series (or geo) zoom of an ECharts instance. */
  function zoomControls(getInst) {
    const apply = (k) => {
      const inst = getInst();
      if (!inst) return;
      const opt = inst.getOption() || {};
      const series = (opt.series || []).map((s) => (s && s.type === "map" ? s : null));
      const geo = (opt.geo || [])[0];
      const cur = geo ? geo.zoom || 1 : (series.find(Boolean) || {}).zoom || 1;
      const z = k === 0 ? 1 : Math.max(1, Math.min(9, cur * k));
      const patch = {};
      if (geo) patch.geo = [{ zoom: z, ...(k === 0 ? { center: null } : {}) }];
      if (series.some(Boolean)) patch.series = series.map((s) => (s ? { zoom: z, ...(k === 0 ? { center: null } : {}) } : {}));
      inst.setOption(patch);
    };
    return h(
      "div",
      { class: "kq-zoom", role: "group", "aria-label": "Map zoom" },
      h("button", { type: "button", class: "kq-icon-btn", "aria-label": "Zoom in", title: "Zoom in", onclick: (e) => (e.stopPropagation(), apply(1.4)) }, icon("plus", 16)),
      h("button", { type: "button", class: "kq-icon-btn", "aria-label": "Zoom out", title: "Zoom out", onclick: (e) => (e.stopPropagation(), apply(1 / 1.4)) }, icon("minus", 16)),
      h("button", { type: "button", class: "kq-icon-btn", "aria-label": "Reset map", title: "Reset", onclick: (e) => (e.stopPropagation(), apply(0)) }, icon("reset", 16))
    );
  }

  /**
   * Searchable, sortable table with CSV. opts: {search, formats, dim(row), onRow(row, cols), name, onMeta(text), limit}
   */
  function table(t, opts) {
    const o = opts || {};
    const cols = t.columns || [];
    const types = t.types || [];
    const rows = t.rows || [];
    const fmts = o.formats || {};
    const numeric = cols.map((c, i) => /INT|DOUBLE|FLOAT|DECIMAL|NUMERIC|REAL/i.test(types[i] || "") || (rows.length > 0 && rows.slice(0, 20).every((r) => r[i] === null || r[i] === undefined || typeof r[i] === "number")));
    const limit = o.limit || 500;
    let sort = null;
    let query = "";
    const wrap = h("div", { class: "kq-tbl-wrap" });
    const box = h("div", { class: "kq-tbl-box" });
    const doCsv = () => downloadBlob(new Blob(["﻿", csv(cols, sort ? sortRows(searchRows(rows, query), sort.i, sort.dir) : searchRows(rows, query))], { type: "text/csv" }), `${safeFile(o.name || "table")}.csv`);
    if (o.search || o.csv) {
      const tools = h("div", { class: "kq-tbl-tools" });
      if (o.search) {
        const s = h("input", { type: "search", class: "kq-tbl-search", placeholder: o.placeholder || "Filter rows…", "aria-label": o.placeholder || "Filter rows" });
        s.addEventListener("input", () => {
          query = s.value;
          paint();
        });
        tools.append(s);
      }
      if (o.csv) tools.append(h("button", { type: "button", class: "kq-btn kq-btn-sm", onclick: doCsv, title: "Download the filtered rows as CSV" }, icon("download", 15), "CSV"));
      box.append(tools);
    }
    const cell = (v, i) => {
      if (v === null || v === undefined) return "—";
      if (typeof v === "number") return fmts[cols[i]] ? fmt(v, fmts[cols[i]]) : Number.isInteger(v) ? (isYearCol(cols[i]) ? String(v) : v.toLocaleString("en-US")) : v.toLocaleString("en-US", { maximumFractionDigits: 2 });
      return typeof v === "object" ? JSON.stringify(v) : String(v);
    };
    const paint = () => {
      const filtered = searchRows(rows, query);
      const data = sort ? sortRows(filtered, sort.i, sort.dir) : filtered;
      const head = h(
        "tr",
        {},
        cols.map((c, i) =>
          h(
            "th",
            { class: numeric[i] ? "num" : "", scope: "col", "aria-sort": sort && sort.i === i ? (sort.dir > 0 ? "ascending" : "descending") : "none" },
            h("button", { type: "button", class: "kq-sort", onclick: () => ((sort = sort && sort.i === i ? { i, dir: -sort.dir } : { i, dir: numeric[i] ? -1 : 1 }), paint()) }, c, h("span", { class: "kq-sort-arrow", "aria-hidden": "true", text: sort && sort.i === i ? (sort.dir > 0 ? "↑" : "↓") : "↕" }))
          )
        )
      );
      const body = document.createDocumentFragment();
      for (const r of data.slice(0, limit)) {
        const tr = h("tr", { class: o.dim && o.dim(r) ? "dim" : "" });
        r.forEach((v, i) => {
          const td = h("td", { class: numeric[i] ? "num" : "" });
          if (i === 0 && o.onRow) td.append(h("button", { type: "button", class: "kq-row-link", text: cell(v, i), onclick: () => o.onRow(r, cols) }));
          else td.textContent = cell(v, i);
          tr.append(td);
        });
        body.append(tr);
      }
      wrap.textContent = "";
      wrap.append(h("table", { class: "kq-tbl" }, h("thead", {}, head), h("tbody", {}, body)));
      if (!data.length) wrap.append(h("p", { class: "kq-empty", text: query ? "No rows match the filter." : "No rows." }));
      if (o.onMeta) o.onMeta(`${(query ? data.length : t.total ?? rows.length).toLocaleString("en-US")} rows${t.truncated ? "+" : ""}${data.length > limit ? ` (showing ${limit})` : ""}`);
    };
    paint();
    box.append(wrap);
    box.csv = doCsv;
    return box;
  }

  /**
   * Chart gallery: topic tabs, filter, bookmarks, cards. opts: {items, store:{get():[], set(arr)}, onOpen(item, list)}
   */
  function gallery(opts) {
    const items = opts.items || [];
    const groups = galleryGroups(items);
    let group = null;
    let onlySaved = false;
    let query = "";
    const el = h("div", { class: "kq-gallery" });
    const tabs = h("div", { class: "kq-gtabs", role: "tablist", "aria-label": "Topics" });
    const filter = h("input", { type: "search", class: "kq-gfilter", placeholder: "Find a chart…", "aria-label": "Find a chart" });
    const grid = h("div", { class: "kq-ggrid" });
    const saved = () => new Set(opts.store.get());
    const paintTabs = () => {
      tabs.textContent = "";
      const mk = (label, g, sv) => {
        const on = sv ? onlySaved : !onlySaved && group === g;
        return h("button", { type: "button", role: "tab", class: `kq-gtab${on ? " on" : ""}`, "aria-selected": on ? "true" : "false", "data-group": sv ? "__saved" : g || "", onclick: () => ((group = sv ? null : g), (onlySaved = !!sv), paintTabs(), paint()) }, sv ? icon("bookmark", 14) : null, label);
      };
      tabs.append(mk("All topics", null, false), ...groups.map((g) => mk(g, g, false)), mk(`Saved${saved().size ? ` (${saved().size})` : ""}`, null, true));
    };
    const paint = () => {
      const sv = saved();
      const list = filterGallery(items, { group, query, saved: sv, onlySaved });
      grid.textContent = "";
      for (const it of list) {
        const isSaved = sv.has(it.name);
        const star = h("button", { type: "button", class: `kq-gstar${isSaved ? " on" : ""}`, "aria-label": isSaved ? `Remove ${it.title || it.name} from saved` : `Save ${it.title || it.name}`, "aria-pressed": isSaved ? "true" : "false", title: isSaved ? "Saved" : "Save" }, icon(isSaved ? "bookmarked" : "bookmark", 17));
        star.addEventListener("click", (e) => {
          e.stopPropagation();
          opts.store.set(toggleSaved(opts.store.get(), it.name));
          paintTabs();
          paint();
        });
        const card = h(
          "article",
          { class: "kq-gcard", tabindex: "0", role: "button", "data-chart": it.name, "aria-label": `Open ${it.title || it.name}` },
          h("div", { class: "kq-gcard-top" }, h("small", { class: "kq-gmeta", text: [it.group, it.mark && str(it.mark).replace(/_/g, " ")].filter(Boolean).join(" · ") }), star),
          h("h3", { class: "kq-gtitle", text: it.title || it.name }),
          h("span", { class: "kq-link kq-glink" }, "Explore", icon("next", 14))
        );
        card.addEventListener("click", () => opts.onOpen(it, list));
        card.addEventListener("keydown", (e) => {
          if ((e.key === "Enter" || e.key === " ") && e.target === card) {
            e.preventDefault();
            opts.onOpen(it, list);
          }
        });
        grid.append(card);
      }
      if (!list.length) grid.append(h("p", { class: "kq-empty", text: onlySaved && !sv.size ? "Use the bookmark on a chart to save it here." : "No matching charts." }));
    };
    filter.addEventListener("input", () => {
      query = filter.value;
      paint();
    });
    el.append(h("div", { class: "kq-gtop" }, tabs, filter), grid);
    paintTabs();
    paint();
    el.refresh = () => (paintTabs(), paint());
    return el;
  }

  /**
   * Chart detail dialog (gallery). opts: {item, list, load(name) -> Promise<option>, prepare(option)->option,
   * dark(), store, onChange()}
   */
  /** Text for calculated rows that failed and are missing from totals; null when none. */
  function warningList(list) {
    const items = (Array.isArray(list) ? list : []).filter(Boolean);
    return items.length ? h("div", { class: "kq-warn", role: "status" }, ...items.map((w) => h("p", { text: `\u26A0 ${w}` }))) : null;
  }

  function chartDetail(opts) {
    let idx = Math.max(0, opts.list.findIndex((x) => x.name === opts.item.name));
    let inst = null;
    const titleEl = h("h2");
    const metaEl = h("small", { class: "kq-modal-meta" });
    const toggles = h("div", { class: "kq-series", role: "group", "aria-label": "Series" });
    const chartEl = h("div", { class: "kq-detail-chart" });
    const status = h("p", { class: "kq-detail-status muted" });
    const prev = h("button", { type: "button", class: "kq-btn", "data-act": "prev" }, icon("back", 15), "Previous");
    const next = h("button", { type: "button", class: "kq-btn", "data-act": "next" }, "Next", icon("next", 15));
    const save = h("button", { type: "button", class: "kq-btn", "data-act": "save" });
    const png = h("button", { type: "button", class: "kq-btn", "data-act": "png" }, icon("download", 15), "PNG");
    const tools = h("div", { class: "kq-detail-tools" }, save, png);
    const box = h("div", { class: "kq-detail-box" }, chartEl, status);
    const warnEl = h("div", {});
    const body = h("div", { class: "kq-detail" }, toggles, warnEl, box, h("div", { class: "kq-detail-nav" }, prev, next));
    const dlg = modal(h("div", {}, titleEl, metaEl), body, { wide: true, className: "kq-chart-modal", head: tools, onClose: () => inst && inst.dispose() });
    const paintSave = () => {
      const on = opts.store.get().includes(opts.list[idx].name);
      save.textContent = "";
      save.append(icon(on ? "bookmarked" : "bookmark", 15), on ? "Saved" : "Save");
      save.setAttribute("aria-pressed", on ? "true" : "false");
      save.classList.toggle("on", on);
    };
    save.addEventListener("click", () => {
      opts.store.set(toggleSaved(opts.store.get(), opts.list[idx].name));
      paintSave();
      if (opts.onChange) opts.onChange();
    });
    png.addEventListener("click", () => {
      if (!inst) return;
      const bg = getComputedStyle(dlg).getPropertyValue("--surface") || "#fff";
      const url = inst.getDataURL({ pixelRatio: 2, backgroundColor: bg.trim() || "#fff" });
      const a = h("a", { href: url, download: `${safeFile(opts.list[idx].title || opts.list[idx].name)}.png` });
      document.body.append(a);
      a.click();
      a.remove();
    });
    // Revisiting the same chart starts a new load, even when its index matches.
    let loadId = 0;
    const show = async (i) => {
      const current = ++loadId;
      idx = i;
      const it = opts.list[idx];
      titleEl.textContent = it.title || it.name;
      metaEl.textContent = [it.group, it.mark].filter(Boolean).join(" · ");
      prev.disabled = idx <= 0;
      next.disabled = idx >= opts.list.length - 1;
      paintSave();
      toggles.textContent = "";
      warnEl.textContent = "";
      status.textContent = "Loading…";
      box.className = "kq-detail-box";
      box.removeAttribute("role");
      box.removeAttribute("aria-label");
      box.removeAttribute("aria-description");
      box.tabIndex = -1;
      box.scrollLeft = 0;
      if (inst) inst.clear();
      let option;
      try {
        option = await opts.load(it.name);
      } catch (e) {
        if (current !== loadId || !dlg.open) return;
        status.textContent = `This chart couldn't load: ${e && e.message ? e.message : e}`;
        return;
      }
      if (current !== loadId || !dlg.open) return;
      const warn = warningList(opts.warnings && opts.warnings(it.name));
      if (warn) warnEl.append(warn);
      status.textContent = option ? "" : "No chart data in this snapshot.";
      if (!option || !root.echarts) return;
      let o = opts.prepare ? opts.prepare(option) : option;
      const captions = opts.prepare ? facetCaptions(option) : [];
      if (captions.length) {
        o = { ...o, title: captions };
        hideRawAxisNames(o);
        box.className += " kq-detail-facets";
        box.setAttribute("role", "region");
        box.setAttribute("aria-label", facetLabel(titleEl.textContent));
        box.setAttribute("aria-description", facetDescription(captions));
        box.tabIndex = 0;
      }
      const names = seriesToggles(o);
      if (names) {
        const base = o.baseOption ? { ...o.baseOption } : { ...o };
        const on = new Set(names.slice(0, 6));
        base.legend = { ...(firstOf(base.legend) || {}), show: false, selected: Object.fromEntries(names.map((n) => [n, on.has(n)])) };
        o = o.baseOption ? { ...o, baseOption: base } : base;
        const colorOf = (n) => {
          const s = (base.series || []).find((x) => str(x.name) === n);
          const pal = base.color || PALETTE;
          return (s && s.lineStyle && s.lineStyle.color) || (s && s.itemStyle && s.itemStyle.color) || pal[names.indexOf(n) % pal.length];
        };
        const btns = names.map((n) => {
          const b = h("button", { type: "button", class: `kq-sbtn${on.has(n) ? " on" : ""}`, "aria-pressed": on.has(n) ? "true" : "false", "data-series": n }, h("i", { class: "kq-dot", style: { background: colorOf(n) } }), n);
          b.addEventListener("click", () => {
            inst.dispatchAction({ type: "legendToggleSelect", name: n });
            const now = !b.classList.contains("on");
            b.classList.toggle("on", now);
            b.setAttribute("aria-pressed", now ? "true" : "false");
          });
          return b;
        });
        const all = (v) => btns.forEach((b) => b.classList.contains("on") !== v && b.click());
        toggles.append(h("button", { type: "button", class: "kq-btn kq-btn-sm", "data-act": "all", onclick: () => all(true) }, "All"), h("button", { type: "button", class: "kq-btn kq-btn-sm", "data-act": "none", onclick: () => all(false) }, "None"), h("span", { class: "kq-series-sep" }), ...btns);
      }
      if (!inst) inst = root.echarts.init(chartEl, opts.dark && opts.dark() ? "dark" : null, { renderer: "canvas" });
      inst.setOption(o, true);
      inst.resize();
    };
    prev.addEventListener("click", () => idx > 0 && show(idx - 1));
    next.addEventListener("click", () => idx < opts.list.length - 1 && show(idx + 1));
    const onResize = () => inst && inst.resize();
    addEventListener("resize", onResize);
    dlg.addEventListener("close", () => removeEventListener("resize", onResize));
    show(idx);
    return dlg;
  }

  const ui = { h, icon, popover, closePop, listPicker, createPlayer, paramControl, modal, searchDialog, sparkline, kpi, rankList, mapLegend, zoomControls, table, gallery, warningList, chartDetail, downloadBlob, safeFile, reducedMotion };

  // =====================================================================================
  // css: component styles (shared) + offline tokens/app chrome
  // =====================================================================================

  const CSS_COMPONENTS = `
.kq-i{display:block;flex-shrink:0}
.kq-sr{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}
.kq-btn{display:inline-flex;align-items:center;justify-content:center;gap:7px;height:34px;padding:0 13px;border:1px solid var(--border);border-radius:9px;background:var(--surface);color:var(--text);font:inherit;font-size:13px;font-weight:500;cursor:pointer;white-space:nowrap;transition:background var(--dur,.16s),border-color var(--dur,.16s),color var(--dur,.16s)}
.kq-btn:hover:not(:disabled),.kq-btn.on{background:var(--accent-soft);border-color:var(--accent);color:var(--accent)}
.kq-btn:disabled{opacity:.45;cursor:default}
.kq-btn-sm{height:28px;padding:0 10px;font-size:12px}
.kq-actions{display:flex;gap:8px;flex-wrap:wrap;margin-top:14px}
.kq-btn-primary{background:var(--accent-solid);border-color:var(--accent-solid);color:#fff}
.kq-btn-primary:hover:not(:disabled){background:var(--accent-hover);color:#fff;border-color:var(--accent-hover)}
.kq-btn:focus-visible,.kq-icon-btn:focus-visible,.kq-link:focus-visible,.kq-select:focus-visible,.kq-combo:focus-visible,.kq-seg-btn:focus-visible,.kq-play-btn:focus-visible,.kq-rank-row:focus-visible,.kq-gcard:focus-visible,.kq-gtab:focus-visible,.kq-chip-x:focus-visible,.kq-sort:focus-visible,.kq-row-link:focus-visible,.kq-sbtn:focus-visible,.kq-gstar:focus-visible{outline:none;box-shadow:var(--focus-ring)}
.kq-icon-btn{display:inline-grid;place-items:center;width:34px;height:34px;padding:0;border:1px solid var(--border);border-radius:9px;background:var(--surface);color:var(--text-muted);cursor:pointer}
.kq-icon-btn:hover{background:var(--accent-soft);color:var(--accent);border-color:var(--accent)}
.kq-link{display:inline-flex;align-items:center;gap:5px;border:0;background:none;padding:4px 2px;color:var(--accent);font:inherit;font-size:13px;font-weight:650;cursor:pointer;border-radius:6px}
.kq-link:hover{text-decoration:underline;text-underline-offset:3px}
.kq-warn{flex-shrink:0;margin:0 0 6px;font-size:12px;line-height:1.4;color:light-dark(#8f5200,#fbbf24)}
.kq-warn p{margin:0}
.kq-empty{color:var(--text-muted);font-size:13px;margin:12px 0;list-style:none}
.kq-dot{display:inline-block;width:10px;height:10px;border-radius:50%;flex-shrink:0}
/* params */
.kq-params{display:flex;flex-wrap:wrap;align-items:center;gap:10px 14px;justify-content:flex-end}
.kq-param{display:inline-flex;align-items:center;gap:8px;min-width:0}
.kq-param-label{font-size:12px;font-weight:600;color:var(--text-muted);white-space:nowrap}
.kq-select,.kq-combo{height:36px;max-width:260px;border:1px solid var(--border);border-radius:9px;background:var(--surface);color:var(--text);font:inherit;font-size:13px;padding:0 30px 0 12px;cursor:pointer;min-width:0}
.kq-select{appearance:none;-webkit-appearance:none;background-image:linear-gradient(45deg,transparent 50%,currentColor 50%),linear-gradient(135deg,currentColor 50%,transparent 50%);background-position:calc(100% - 15px) 52%,calc(100% - 10px) 52%;background-size:5px 5px;background-repeat:no-repeat}
.kq-select:hover,.kq-combo:hover{border-color:var(--accent);background-color:var(--accent-soft)}
.kq-combo{display:inline-flex;align-items:center;gap:8px;padding:0 10px 0 12px;min-width:150px;justify-content:space-between}
.kq-combo-val{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.kq-seg{display:inline-flex;padding:3px;gap:2px;border:1px solid var(--border);border-radius:10px;background:var(--surface-2)}
.kq-seg-btn{border:0;background:none;color:var(--text-muted);font:inherit;font-size:13px;font-weight:550;height:28px;padding:0 12px;border-radius:7px;cursor:pointer;white-space:nowrap}
.kq-seg-btn:hover{color:var(--text)}
.kq-seg-btn.on{background:var(--surface);color:var(--accent);box-shadow:0 1px 2px rgba(16,24,40,.08),0 0 0 1px var(--border)}
.kq-param-play{gap:12px;min-width:min(320px,100%);flex:0 1 400px}
.kq-play-btn{display:inline-grid;place-items:center;width:38px;height:38px;border-radius:50%;border:0;background:var(--accent-solid);color:#fff;cursor:pointer;flex-shrink:0;box-shadow:0 2px 6px rgba(54,81,212,.3)}
.kq-play-btn:hover{background:var(--accent-hover)}
.kq-play-btn[aria-pressed="true"]{background:var(--accent-hover)}
.kq-play-min{font-size:12px;color:var(--text-muted);font-variant-numeric:tabular-nums}
.kq-play-range{flex:1;min-width:80px;height:20px;margin:0;background:none;-webkit-appearance:none;appearance:none;cursor:pointer;--kq-fill:100%}
.kq-play-range::-webkit-slider-runnable-track{height:6px;border-radius:4px;background:linear-gradient(90deg,var(--accent-solid) var(--kq-fill),var(--accent-soft) var(--kq-fill))}
.kq-play-range::-moz-range-track{height:6px;border-radius:4px;background:var(--accent-soft)}
.kq-play-range::-moz-range-progress{height:6px;border-radius:4px;background:var(--accent-solid)}
.kq-play-range::-webkit-slider-thumb{-webkit-appearance:none;width:16px;height:16px;margin-top:-5px;border-radius:50%;background:var(--accent-solid);border:3px solid var(--surface);box-shadow:0 0 0 1px var(--accent-solid)}
.kq-play-range::-moz-range-thumb{width:12px;height:12px;border-radius:50%;background:var(--accent-solid);border:3px solid var(--surface)}
.kq-play-range:focus-visible{outline:none}
.kq-play-range:focus-visible::-webkit-slider-thumb{box-shadow:var(--focus-ring)}
.kq-play-val{font-size:16px;font-weight:700;color:var(--accent);min-width:3.2em;text-align:right;font-variant-numeric:tabular-nums}
.kq-chips{display:flex;flex-wrap:wrap;align-items:center;gap:8px}
.kq-chip{display:inline-flex;align-items:center;gap:8px;height:36px;padding:0 6px 0 12px;border-radius:9px;background:var(--surface-2);border:1px solid var(--border);font-size:13px;font-weight:500}
.kq-chip-x{display:inline-grid;place-items:center;width:24px;height:24px;border:0;border-radius:6px;background:none;color:var(--text-muted);cursor:pointer;padding:0}
.kq-chip-x:hover{background:var(--surface-hover);color:var(--danger)}
.kq-add{height:36px;padding:0 6px}
/* popover */
.kq-pop{position:fixed;z-index:1000;max-width:min(380px,94vw);background:var(--surface);color:var(--text);border:1px solid var(--border-strong);border-radius:12px;box-shadow:0 2px 6px rgba(16,24,40,.08),0 20px 48px -10px rgba(16,24,40,.28);padding:8px;display:flex;flex-direction:column;gap:6px}
.kq-pop-search{height:34px;border:1px solid var(--border-strong);border-radius:8px;background:var(--surface-2);color:var(--text);font:inherit;font-size:13px;padding:0 10px}
.kq-pop-search:focus{outline:none;box-shadow:var(--focus-ring)}
.kq-pop-list{max-height:300px;overflow:auto;display:flex;flex-direction:column}
.kq-pop-group{font-size:11px;font-weight:700;text-transform:uppercase;letter-spacing:.04em;color:var(--text-subtle);padding:8px 8px 4px}
.kq-opt{display:flex;align-items:center;gap:8px;justify-content:space-between;border:0;background:none;color:var(--text);font:inherit;font-size:13px;padding:7px 9px;border-radius:7px;text-align:left;cursor:pointer}
.kq-opt small{color:var(--text-subtle)}
.kq-opt.active,.kq-opt:hover{background:var(--surface-hover)}
.kq-opt.on{color:var(--accent);font-weight:600}
.kq-pop-empty{color:var(--text-muted);font-size:13px;padding:8px}
/* modal + palette */
.kq-modal{width:min(570px,95vw);max-height:90dvh;padding:0;border:1px solid var(--border);border-radius:16px;background:var(--surface);color:var(--text);box-shadow:0 2px 6px rgba(16,24,40,.08),0 30px 70px -10px rgba(16,24,40,.35);overflow:hidden;display:none;flex-direction:column}
.kq-modal[open]{display:flex}
.kq-modal.wide{width:min(1180px,96vw)}
.kq-modal::backdrop{background:rgba(16,26,56,.42);backdrop-filter:blur(3px)}
.kq-modal-head{display:flex;align-items:flex-start;gap:12px;padding:20px 22px 12px}
.kq-modal-title{flex:1;min-width:0}
.kq-modal-title h2{margin:0;font-size:20px;letter-spacing:-.02em;line-height:1.25}
.kq-modal-meta{display:block;color:var(--text-muted);font-size:12px;margin-top:3px}
.kq-modal-body{padding:4px 22px 22px;overflow:auto;min-height:0}
.kq-modal-body p{color:var(--text-muted);line-height:1.6;margin:0 0 12px}
.kq-modal-body strong,.kq-modal-body b{color:var(--text)}
.kq-close{border-color:transparent;background:none}
.kq-pal-field{display:flex;align-items:center;gap:10px;height:46px;padding:0 14px;border:1px solid var(--border-strong);border-radius:11px;background:var(--surface-2);color:var(--text-muted)}
.kq-pal-field:focus-within{box-shadow:var(--focus-ring);border-color:var(--accent)}
.kq-pal-input{flex:1;border:0;background:none;color:var(--text);font:inherit;font-size:15px;outline:none;min-width:0}
.kq-pal-list{height:min(46vh,420px);overflow:auto;margin-top:12px;display:flex;flex-direction:column;gap:1px}
.kq-pal-item{display:flex;align-items:center;gap:10px;border:0;background:none;color:var(--text);font:inherit;font-size:14px;text-align:left;padding:9px 10px;border-radius:9px;cursor:pointer;min-height:40px}
.kq-pal-item small{margin-left:auto;color:var(--text-muted);font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;max-width:45%}
.kq-pal-item.active{background:var(--accent-soft)}
.kq-pal-item.active .kq-pal-label{color:var(--accent)}
.kq-pal-label{font-weight:550;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.kq-pal-kind{flex-shrink:0;font-size:10.5px;font-weight:700;text-transform:uppercase;letter-spacing:.04em;padding:2px 6px;border-radius:5px;background:var(--surface-2);color:var(--text-muted);min-width:44px;text-align:center}
.kq-pal-kind.k-param{color:#0b7d62;background:rgba(11,125,98,.1)}
.kq-pal-kind.k-chart{color:#8a4bd8;background:rgba(138,75,216,.1)}
.kq-pal-kind.k-page{color:var(--accent);background:var(--accent-soft)}
.kq-pal-empty,.kq-pal-hint{color:var(--text-muted);font-size:13px;margin:12px 4px}
/* KPI */
.kq-kpi{position:relative;flex:1;display:flex;flex-direction:column;justify-content:center;min-height:0;padding-right:38%;container-type:inline-size}
.kq-kpi-value{display:block;font-size:clamp(18px,15cqi,31px);line-height:1.15;font-weight:700;letter-spacing:-.03em;font-variant-numeric:tabular-nums;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:var(--text)}
.kq-kpi-foot{display:flex;align-items:center;gap:6px;margin-top:4px;white-space:nowrap}
.kq-kpi-delta{display:inline-flex;align-items:center;gap:2px;font-size:12px;font-weight:700;font-variant-numeric:tabular-nums}
.kq-kpi-delta.pos{color:var(--success)}
.kq-kpi-delta.neg{color:var(--danger)}
.kq-kpi-delta.flat{color:var(--text-muted)}
.kq-kpi-vs{font-size:12px;color:var(--text-muted);overflow:hidden;text-overflow:ellipsis}
.kq-spark{position:absolute;right:0;bottom:12%;width:37%;height:62%;overflow:visible}
/* rank */
.kq-rank{list-style:none;margin:0;padding:0;display:flex;flex-direction:column;overflow:auto;min-height:0}
.kq-rank li{margin:0}
.kq-rank-row{display:grid;grid-template-columns:22px minmax(0,1.7fr) minmax(40px,1fr) 76px;align-items:center;gap:10px;width:100%;min-height:38px;padding:3px 6px;border:0;border-radius:7px;background:none;color:var(--text);font:inherit;font-size:13.5px;text-align:left}
button.kq-rank-row{cursor:pointer}
button.kq-rank-row:hover,.kq-rank-row.on{background:var(--accent-soft)}
.kq-rank-row.on .kq-rank-name{color:var(--accent);font-weight:650}
.kq-rank-no{color:var(--text-subtle);font-size:12px;font-variant-numeric:tabular-nums}
.kq-rank-label{display:flex;align-items:baseline;gap:7px;min-width:0}
.kq-rank-name{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.kq-rank-sub{font-size:11px;color:var(--text-subtle);white-space:nowrap;flex-shrink:0;letter-spacing:.02em}
.kq-track{height:7px;border-radius:5px;background:var(--accent-soft);overflow:hidden}
.kq-track i{display:block;height:100%;border-radius:5px;background:var(--accent-solid);transition:width .35s cubic-bezier(.2,0,0,1)}
.kq-track.neg i{background:var(--danger)}
.kq-rank-val{text-align:right;font-weight:700;font-variant-numeric:tabular-nums;white-space:nowrap}
/* map */
.kq-legend{display:flex;align-items:center;justify-content:center;flex-wrap:wrap;gap:9px;font-size:12px;color:var(--text-muted);padding:8px 0 2px;font-variant-numeric:tabular-nums}
.kq-legend-scale{display:flex;gap:2px}
.kq-legend-scale i{display:block;height:10px;width:clamp(14px,2.4vw,38px);border-radius:2px}
.kq-legend-grad{display:block;height:10px;width:clamp(120px,18vw,260px);border-radius:3px}
.kq-legend-na{display:block;width:11px;height:10px;border-radius:2px;background:var(--surface-hover);margin-left:8px;box-shadow:inset 0 0 0 1px var(--border)}
.kq-zoom{position:absolute;left:4px;bottom:6px;display:grid;gap:5px;z-index:3}
.kq-zoom .kq-icon-btn{width:32px;height:32px;border-radius:8px;box-shadow:0 1px 2px rgba(16,24,40,.06)}
/* table */
.kq-tbl-box{display:flex;flex-direction:column;flex:1;min-height:0;gap:10px}
.kq-tbl-tools{display:flex;gap:8px;justify-content:flex-end;align-items:center;flex-wrap:wrap}
.kq-tbl-search{height:34px;width:min(260px,100%);border:1px solid var(--border);border-radius:9px;background:var(--surface);color:var(--text);font:inherit;font-size:13px;padding:0 12px}
.kq-tbl-search:focus{outline:none;box-shadow:var(--focus-ring);border-color:var(--accent)}
.kq-tbl-wrap{flex:1;min-height:0;overflow:auto;border-top:1px solid var(--border)}
.kq-tbl{width:100%;border-collapse:collapse;white-space:nowrap;font-size:13px;font-variant-numeric:tabular-nums}
.kq-tbl th,.kq-tbl td{padding:9px 12px;border-bottom:1px solid var(--border);text-align:left}
.kq-tbl .num{text-align:right}
.kq-tbl th{position:sticky;top:0;z-index:1;background:var(--surface-2);color:var(--text-muted);font-weight:600;padding:0}
.kq-tbl th:first-child,.kq-tbl td:first-child{position:sticky;left:0;background:var(--surface)}
.kq-tbl th:first-child{z-index:2;background:var(--surface-2)}
.kq-sort{display:flex;align-items:center;gap:5px;width:100%;padding:9px 12px;border:0;background:none;color:inherit;font:inherit;font-weight:inherit;cursor:pointer;justify-content:inherit}
.kq-tbl th.num .kq-sort{justify-content:flex-end}
.kq-sort-arrow{font-size:11px;color:var(--text-subtle)}
th[aria-sort="ascending"] .kq-sort-arrow,th[aria-sort="descending"] .kq-sort-arrow{color:var(--accent)}
.kq-tbl tbody tr:hover td{background:var(--accent-soft)}
.kq-tbl tbody tr:hover td:first-child{background:color-mix(in srgb,var(--accent) 8%,var(--surface))}
.kq-tbl tr.dim td{opacity:.38}
.kq-row-link{border:0;background:none;padding:0;color:var(--text);font:inherit;font-weight:550;cursor:pointer;text-align:left}
.kq-row-link:hover{color:var(--accent);text-decoration:underline;text-underline-offset:3px}
/* gallery */
.kq-gallery{display:flex;flex-direction:column;gap:16px;min-height:0;flex:1}
.kq-gtop{display:flex;gap:12px;align-items:flex-start;justify-content:space-between;flex-wrap:wrap}
.kq-gtabs{display:flex;gap:8px;flex-wrap:wrap;padding:2px;flex:1 1 560px;min-width:0}
.kq-gtab{display:inline-flex;align-items:center;gap:6px;height:34px;padding:0 13px;border:1px solid var(--border);border-radius:9px;background:var(--surface);color:var(--text);font:inherit;font-size:13px;font-weight:500;cursor:pointer;white-space:nowrap}
.kq-gtab:hover{border-color:var(--accent);color:var(--accent)}
.kq-gtab.on{background:var(--accent-soft);border-color:var(--accent);color:var(--accent);font-weight:600}
.kq-gfilter{height:36px;width:min(240px,100%);border:1px solid var(--border);border-radius:9px;background:var(--surface);color:var(--text);font:inherit;font-size:13px;padding:0 12px}
.kq-gfilter:focus{outline:none;box-shadow:var(--focus-ring);border-color:var(--accent)}
.kq-ggrid{display:grid;grid-template-columns:repeat(auto-fill,minmax(260px,1fr));gap:16px;overflow:auto;min-height:0;padding:2px}
.kq-gcard{display:flex;flex-direction:column;gap:12px;padding:18px 20px;min-height:150px;border:1px solid var(--border);border-radius:14px;background:var(--surface);cursor:pointer;transition:border-color .16s,box-shadow .16s,transform .16s}
.kq-gcard:hover{border-color:var(--accent);box-shadow:0 8px 24px -8px rgba(16,24,40,.18);transform:translateY(-1px)}
.kq-gcard-top{display:flex;align-items:center;justify-content:space-between;gap:8px}
.kq-gmeta{font-size:12px;color:var(--text-muted);text-transform:none}
.kq-gstar{display:inline-grid;place-items:center;width:32px;height:32px;border:0;border-radius:8px;background:none;color:var(--text-muted);cursor:pointer}
.kq-gstar:hover{background:var(--surface-hover);color:var(--accent)}
.kq-gstar.on{color:var(--accent);background:var(--accent-soft)}
.kq-gtitle{margin:0;font-size:17px;line-height:1.3;letter-spacing:-.02em;font-weight:700;color:var(--text)}
.kq-glink{margin-top:auto;align-self:flex-start;padding-left:0}
/* chart detail */
.kq-chart-modal .kq-modal-head{align-items:center}
.kq-detail-tools{display:flex;gap:8px}
.kq-detail{display:flex;flex-direction:column;gap:12px}
.kq-series{display:flex;flex-wrap:wrap;gap:6px;align-items:center}
.kq-series:empty{display:none}
.kq-series-sep{width:1px;height:20px;background:var(--border);margin:0 4px}
.kq-sbtn{display:inline-flex;align-items:center;gap:6px;height:28px;padding:0 10px;border:1px solid var(--border);border-radius:8px;background:var(--surface);color:var(--text-muted);font:inherit;font-size:12px;cursor:pointer;opacity:.6}
.kq-sbtn.on{opacity:1;color:var(--text);border-color:var(--border-strong)}
.kq-detail-box{position:relative;border:1px solid var(--border);border-radius:12px;background:var(--surface);overflow:hidden}
.kq-detail-chart{height:min(62vh,600px);min-height:320px;width:100%}
.kq-detail-facets{overflow-x:auto}
.kq-detail-facets:focus-visible,.kq-tile-facets:focus-visible{box-shadow:var(--focus-ring)}
.kq-detail-facets .kq-detail-chart{min-width:720px}
.kq-detail-status{position:absolute;inset:0;display:grid;place-items:center;margin:0;pointer-events:none}
.kq-detail-status:empty{display:none}
.kq-detail-nav{display:flex;justify-content:space-between}
@media (max-width:720px){.kq-rank-row{grid-template-columns:18px minmax(0,1fr) 44px 68px;gap:6px}.kq-param-play{min-width:100%}.kq-kpi{padding-right:34%}}
@media (prefers-reduced-motion:reduce){.kq-track i,.kq-gcard,.kq-btn{transition:none!important}.kq-gcard:hover{transform:none}}
`;

  // Offline-only: Studio's design tokens (kept in sync with web/styles.css by hand) + page chrome.
  const CSS_TOKENS = `
:root{color-scheme:light;--bg:light-dark(#f4f6fa,#0d1118);--level-1:light-dark(#f7f8fb,#0f1319);--surface:light-dark(#ffffff,#161b24);--surface-2:light-dark(#f1f3f7,#1b212c);--surface-hover:light-dark(#e9edf3,#252d3b);--border:light-dark(#e2e6ed,#262f3d);--border-strong:light-dark(#c9d0dc,#364052);--text:light-dark(#0f172a,#eef2f7);--text-muted:light-dark(#4b5870,#a3aebf);--text-subtle:light-dark(#5b6980,#8d99ac);--accent:light-dark(#3651d4,#8aa0ff);--accent-solid:light-dark(#3651d4,#4f66e8);--accent-hover:light-dark(#2c43b8,#6178f0);--accent-soft:light-dark(rgba(54,81,212,.09),rgba(138,160,255,.15));--success:light-dark(#0b7a45,#4ade80);--danger:light-dark(#c42323,#ff8a8a);--focus-ring:0 0 0 3px light-dark(rgba(54,81,212,.28),rgba(138,160,255,.35));--dur:160ms;--font-sans:ui-sans-serif,-apple-system,BlinkMacSystemFont,"Segoe UI",Inter,Roboto,sans-serif}
:root.kq-dark{color-scheme:dark}
`;
  const CSS_APP = `
*{box-sizing:border-box}
html,body{margin:0;background:var(--bg);color:var(--text);font:14px/1.5 var(--font-sans);font-variant-numeric:tabular-nums;-webkit-font-smoothing:antialiased}
.kq-app{min-height:100vh;display:flex;flex-direction:column}
.kq-top{position:sticky;top:0;z-index:20;background:var(--surface);border-bottom:1px solid var(--border)}
.kq-top-in,.kq-main,.kq-foot{width:92%;max-width:1440px;margin:0 auto}
.kq-top-in{display:flex;align-items:center;gap:clamp(12px,3vw,40px);height:68px}
.kq-brand{display:flex;align-items:center;gap:10px;font-size:20px;font-weight:750;letter-spacing:-.03em;white-space:nowrap;color:var(--text);border:0;background:none;cursor:pointer;padding:0;font-family:inherit}
.kq-brand .kq-i{color:var(--accent)}
.kq-nav{display:flex;align-self:stretch;gap:clamp(6px,1.4vw,22px);overflow-x:auto;scrollbar-width:none;min-width:0}
.kq-nav button{border:0;border-bottom:3px solid transparent;background:none;color:var(--text-muted);font:inherit;font-weight:650;font-size:14px;padding:3px 6px 0;cursor:pointer;white-space:nowrap}
.kq-nav button:hover{color:var(--text)}
.kq-nav button.on{color:var(--accent);border-bottom-color:currentColor}
.kq-top-tools{margin-left:auto;display:flex;align-items:center;gap:10px}
.kq-searchbtn{display:inline-flex;align-items:center;gap:9px;height:40px;min-width:200px;padding:0 10px 0 13px;border:1px solid var(--border);border-radius:10px;background:var(--bg);color:var(--text-muted);font:inherit;font-size:13px;cursor:pointer}
.kq-searchbtn:hover{border-color:var(--accent);color:var(--accent)}
.kq-searchbtn kbd{margin-left:auto;border:1px solid var(--border);border-radius:5px;padding:0 6px;background:var(--surface);font:12px var(--font-sans);color:var(--text-muted)}
.kq-main{flex:1;padding:26px 0 8px}
.kq-heading{display:flex;align-items:flex-end;justify-content:space-between;gap:18px;flex-wrap:wrap;margin:0 0 22px}
.kq-heading h1{margin:0;font-size:clamp(26px,2.5vw,36px);line-height:1.15;letter-spacing:-.045em}
.kq-heading p{margin:6px 0 0;color:var(--text-muted)}
.kq-heading .kq-desc{margin-top:6px;color:var(--text-muted)}.kq-heading .kq-desc p{margin:0}
.kq-back{margin:-6px 0 10px -2px}
.kq-filters{display:flex;flex-wrap:wrap;gap:10px;margin:-8px 0 18px}
.kq-filters label{display:inline-flex;align-items:center;gap:8px;font-size:12px;font-weight:600;color:var(--text-muted)}
.kq-grid{display:grid;grid-template-columns:repeat(var(--cols,12),minmax(0,1fr));grid-auto-rows:80px;gap:18px}
.kq-tile{position:relative;display:flex;flex-direction:column;min-width:0;min-height:0;background:var(--surface);border:1px solid var(--border);border-radius:15px;box-shadow:0 2px 4px rgba(23,39,88,.02);padding:18px 20px;overflow:hidden}
.kq-tile.kq-click{cursor:pointer;transition:border-color .16s,background .16s}
.kq-tile.kq-click:hover{border-color:var(--accent)}
.kq-tile.kq-selected{border-color:var(--accent);box-shadow:0 0 0 1px var(--accent),0 6px 18px -8px rgba(54,81,212,.35)}
.kq-tile-head{display:flex;align-items:flex-start;justify-content:space-between;gap:10px;margin-bottom:8px;flex-shrink:0}
.kq-tile-head h2{margin:0;font-size:17px;letter-spacing:-.02em;line-height:1.3}
.kq-tile-kpi .kq-tile-head h2{font-size:13px;font-weight:700;color:var(--text-muted);letter-spacing:0}
.kq-tile-sub{display:block;font-size:12px;color:var(--text-muted);margin-top:2px}
.kq-tile-body{position:relative;flex:1;min-height:0;display:flex;flex-direction:column}
.kq-chart{flex:1;min-height:0;width:100%}
.kq-tile-facets{display:flex;flex:1;min-height:0;overflow:auto}
.kq-tile-facets>.kq-chart{min-width:720px;min-height:360px}
@media (max-width:900px){.kq-tile-facets{flex:1 0 auto}}
.kq-note{font-size:12px;color:var(--text-muted);margin:4px 0 0}
.kq-md{overflow:auto;line-height:1.6;color:var(--text-muted)}
.kq-md h2,.kq-md h3{color:var(--text);margin:0 0 8px}
.kq-md p{margin:0 0 10px}
.kq-md a{color:var(--accent)}
.kq-foot{display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;padding:24px 0 40px;color:var(--text-muted);font-size:12px}
@media (max-width:900px){.kq-top-in{height:auto;flex-wrap:wrap;padding:10px 0;gap:8px}.kq-nav{order:5;width:100%;height:44px}.kq-searchbtn{min-width:0}.kq-searchbtn span{display:none}.kq-grid{display:flex;flex-direction:column}.kq-tile{min-height:var(--mh,240px)}}
`;

  // =====================================================================================
  // mount: offline dashboard app
  // =====================================================================================

  function mount(payload, rootEl) {
    const P = payload || {};
    const dash = P.dashboard || { pages: [] };
    const host = rootEl || document.body;
    const rawDefs = Array.isArray(P.params) ? P.params : Array.isArray(dash.parameters) ? dash.parameters : [];
    const defs = normParams(rawDefs);
    const filterDefs = Array.isArray(P.filters) ? P.filters : [];
    const charts = isObj(P.charts) ? P.charts : {};
    const LS = `kalq-offline:${dash.name || dash.title || "dashboard"}`;
    const ls = {
      get(k, d) {
        try {
          const v = JSON.parse(localStorage.getItem(`${LS}:${k}`));
          return v === null || v === undefined ? d : v;
        } catch (_) {
          return d;
        }
      },
      set(k, v) {
        try {
          localStorage.setItem(`${LS}:${k}`, JSON.stringify(v));
        } catch (_) {}
      },
    };
    if (!document.getElementById("kq-offline-css")) document.head.append(h("style", { id: "kq-offline-css" }, CSS_TOKENS + CSS_COMPONENTS + CSS_APP));
    const visiblePages = () => dash.pages.filter((p) => !p.hidden);
    const hash = new URLSearchParams(String(location.hash || "").slice(1));
    const S = {
      page: (dash.pages.find((p) => p.id === hash.get("page")) || visiblePages()[0] || dash.pages[0] || {}).id,
      stack: [],
      params: decodeParams(hash.get("p") || "", defs),
      filters: {},
      dark: ls.get("dark", root.matchMedia ? root.matchMedia("(prefers-color-scheme: dark)").matches : false),
    };
    if (hash.get("back")) S.stack = String(hash.get("back")).split(",").filter((id) => dash.pages.some((p) => p.id === id));
    for (const f of filterDefs) S.filters[f.id] = f.default === undefined ? [] : clone(f.default);
    let insts = [];
    const player = createPlayer(() => paintHeading());
    const page = () => dash.pages.find((p) => p.id === S.page) || dash.pages[0];
    const sub = (t) => substitute(t, S.params, defs);
    const persist = () => {
      const p = new URLSearchParams();
      p.set("page", S.page);
      const enc = encodeParams(S.params, defs);
      if (enc) p.set("p", enc);
      if (S.stack.length) p.set("back", S.stack.join(","));
      try {
        history.replaceState(null, "", `#${p}`);
      } catch (_) {}
    };
    const valueOf = (id) => (Object.prototype.hasOwnProperty.call(S.params, id) ? S.params[id] : Object.prototype.hasOwnProperty.call(S.filters, id) ? S.filters[id] : null);
    const store = { get: () => ls.get("saved", []), set: (v) => ls.set("saved", v) };
    const galleryItems = () => {
      const out = [];
      for (const p of dash.pages)
        for (const t of p.tiles || []) {
          if (t.kind !== "gallery") continue;
          const r = lookupState(P.tiles && P.tiles[`${p.id}:${t.id}`], valueOf).res;
          for (const g of (r && r.gallery) || []) if (!out.some((x) => x.name === g.name)) out.push(g);
        }
      return out;
    };

    // ---- shell
    host.textContent = "";
    const app = h("div", { class: "kq-app" });
    const nav = h("nav", { class: "kq-nav", "aria-label": "Pages" });
    const darkBtn = h("button", { type: "button", class: "kq-icon-btn", id: "kq-dark", "aria-label": "Toggle dark mode", title: "Dark mode" });
    const searchBtn = h("button", { type: "button", class: "kq-searchbtn", id: "kq-search", "aria-label": "Search (press /)" }, icon("search", 16), h("span", { text: "Search" }), h("kbd", { text: "/" }));
    const tools = h("div", { class: "kq-top-tools" }, searchBtn, darkBtn);
    const modals = [];
    let footer = null;
    for (const p of dash.pages)
      for (const t of p.tiles || []) {
        if (t.kind === "text" && t.modal) modals.push(t);
        if (t.kind === "text" && t.footer && !footer) footer = t;
      }
    const openAbout = (t) => {
      const md = h("div", { class: "kq-md" });
      md.innerHTML = renderMd(sub(t.markdown || ""));
      modal(sub(t.title || "About"), md);
    };
    for (const t of modals) tools.append(h("button", { type: "button", class: "kq-icon-btn", "aria-label": sub(t.title || "About"), title: sub(t.title || "About"), "data-about": t.id, onclick: () => openAbout(t) }, icon("info", 18)));
    const brand = h("button", { type: "button", class: "kq-brand", onclick: () => go(visiblePages()[0].id, false) }, icon("globe", 28), h("span", { text: dash.title || dash.name || "Dashboard" }));
    app.append(h("header", { class: "kq-top" }, h("div", { class: "kq-top-in" }, brand, nav, tools)));
    const main = h("main", { class: "kq-main" });
    const foot = h("footer", { class: "kq-foot" });
    app.append(main, foot);
    host.append(app);

    const applyDark = () => {
      document.documentElement.classList.toggle("kq-dark", !!S.dark);
      darkBtn.textContent = "";
      darkBtn.append(icon(S.dark ? "sun" : "moon", 18));
      darkBtn.setAttribute("aria-pressed", S.dark ? "true" : "false");
    };
    darkBtn.addEventListener("click", () => {
      S.dark = !S.dark;
      ls.set("dark", S.dark);
      applyDark();
      paintTiles();
    });
    applyDark();

    const openSearch = () =>
      searchDialog({
        title: "Search",
        placeholder: "Search pages, charts and values…",
        items: searchItems({ dash, defs, gallery: galleryItems(), state: S.params }),
        filter: (items, q) => searchFilter(items, q, 60),
        onPick: (it) => {
          if (it.kind === "page") go(it.page, false);
          else if (it.kind === "about") openAbout(dash.pages.flatMap((p) => p.tiles).find((t) => t.id === it.tile));
          else if (it.kind === "tile") {
            go(it.page, page().id !== it.page && !!dash.pages.find((p) => p.id === it.page)?.hidden);
            setTimeout(() => main.querySelector(`[data-tile="${it.tile}"]`)?.scrollIntoView({ block: "center", behavior: reducedMotion() ? "auto" : "smooth" }), 30);
          } else if (it.kind === "chart") openChart(it.chart);
          else if (it.kind === "param") {
            S.params = applyClick(S.params, { set: it.param, value: it.value }, defs);
            if (it.drill) go(it.drill, true);
            else refresh();
          }
        },
      });
    searchBtn.addEventListener("click", openSearch);
    document.addEventListener("keydown", (e) => {
      if (e.key === "/" && !e.metaKey && !e.ctrlKey && !document.querySelector("dialog[open]") && !(e.target && e.target.closest && e.target.closest("input, textarea, select, [contenteditable]"))) {
        e.preventDefault();
        openSearch();
      }
    });

    function go(id, drill) {
      const target = dash.pages.find((p) => p.id === id);
      if (!target) return;
      player.stop();
      if (drill && id !== S.page) S.stack.push(S.page);
      else if (!drill) S.stack = [];
      S.page = id;
      render();
      scrollTo(0, 0);
    }
    function back() {
      const prev = S.stack.pop();
      S.page = prev && dash.pages.some((p) => p.id === prev) ? prev : visiblePages()[0].id;
      player.stop();
      render();
    }
    function setParam(id, v) {
      const def = defs.find((d) => d.id === id);
      if (!def) return;
      S.params = { ...S.params, [id]: coerceParam(def, v) };
      refresh();
    }
    function onClickTile(tile, datum) {
      const act = resolveClick(tile.on_click, datum, defs);
      if (!act) return false;
      if (act.set) S.params = applyClick(S.params, act, defs);
      if (act.drill) go(act.drill, true);
      else refresh();
      return true;
    }
    function refresh() {
      paintHeading();
      paintTiles();
      persist();
    }

    // ---- nav + heading
    let headingEl = null;
    let gridEl = null;
    function paintNav() {
      nav.textContent = "";
      const cur = page();
      const active = cur.hidden ? S.stack.slice().reverse().find((id) => !dash.pages.find((p) => p.id === id)?.hidden) : cur.id;
      for (const p of visiblePages()) nav.append(h("button", { type: "button", class: p.id === active ? "on" : "", "aria-current": p.id === cur.id ? "page" : null, "data-page": p.id, text: sub(p.title || p.id), onclick: () => go(p.id, false) }));
    }
    function paintHeading() {
      const p = page();
      const el = h("div", { class: "kq-heading-wrap" });
      if (p.back || (p.hidden && S.stack.length)) el.append(h("button", { type: "button", class: "kq-link kq-back", id: "kq-backbtn", onclick: back }, icon("back", 15), "Back"));
      const paramsBox = h("div", { class: "kq-params" });
      for (const d of paramsForPage(p, defs).sort((a, b) => Number(!!a.play) - Number(!!b.play))) paramsBox.append(paramControl(d, S.params[d.id], (v) => setParam(d.id, v), { player, get: (id) => S.params[id] }));
      const hero = heroTile(p);
      const parts = hero ? heroParts(sub(hero.markdown || "")) : null;
      const desc = parts ? (parts.body ? h("div", { class: "kq-md kq-desc" }) : null) : p.description ? h("p", { text: sub(p.description) }) : null;
      if (parts && parts.body) desc.innerHTML = renderMd(parts.body);
      const acts = pageActions(dash, p, defs, S.params);
      const actBox = acts.length ? h("div", { class: "kq-actions" }) : null;
      for (const a of acts) actBox.append(h("button", { type: "button", class: a.primary ? "kq-btn kq-btn-primary" : "kq-btn", "data-action": a.primary ? "view" : "add", onclick: () => { S.params = { ...S.params, [a.set]: coerceParam(defs.find((d) => d.id === a.set), a.value) }; go(a.page, false); } }, a.label));
      el.append(h("div", { class: "kq-heading" }, h("div", {}, h("h1", { text: parts ? parts.title : sub(p.title || p.id) }), desc, actBox), paramsBox));
      if (filterDefs.length) {
        const bar = h("div", { class: "kq-filters" });
        for (const f of filterDefs) {
          const states = Array.isArray(f.states) ? f.states : null;
          const sel = h("select", { class: "kq-select", "aria-label": f.label || f.id });
          const opts = states || [[]].concat((f.values || []).map((v) => [v]));
          opts.forEach((st, i) => {
            const o = h("option", { value: String(i), text: !st || (Array.isArray(st) && !st.length) ? "All" : Array.isArray(st) ? st.join(f.kind === "range" || f.kind === "date_range" ? " – " : ", ") : String(st) });
            if (sameValue(st, S.filters[f.id])) o.selected = true;
            sel.append(o);
          });
          sel.addEventListener("change", () => {
            S.filters[f.id] = clone(opts[+sel.value]);
            paintTiles();
          });
          bar.append(h("label", {}, f.label || f.id, sel));
        }
        el.append(bar);
      }
      if (headingEl) headingEl.replaceWith(el);
      else main.prepend(el);
      headingEl = el;
    }

    // ---- tiles
    function disposeCharts() {
      insts.forEach((i) => i.dispose());
      insts = [];
    }
    function render() {
      paintNav();
      paintHeading();
      paintTiles();
      paintFoot();
      persist();
    }
    function paintFoot() {
      foot.textContent = "";
      const left = h("span", {});
      if (footer) {
        const md = h("span", { class: "kq-md" });
        md.innerHTML = renderMd(sub(footer.markdown || "")).replace(/^<p>|<\/p>$/g, "");
        left.append(md);
      } else left.append(`${dash.title || dash.name || "Dashboard"} · Offline snapshot`);
      foot.append(left);
      if (modals[0]) foot.append(h("button", { type: "button", class: "kq-link", onclick: () => openAbout(modals[0]) }, icon("info", 15), sub(modals[0].title || "About")));
    }
    function paintTiles() {
      disposeCharts();
      const p = page();
      const grid = h("div", { class: "kq-grid", style: { "--cols": String(p.columns || 12) } });
      grid.style.setProperty("--cols", String(p.columns || 12));
      let kpiN = 0;
      const hero = heroTile(p);
      const shift = hero ? hero.h || 1 : 0;
      for (const t0 of p.tiles || []) {
        if (t0.kind === "text" && (t0.modal || t0.footer)) continue;
        if (t0 === hero) continue;
        const t = shift ? { ...t0, y: Math.max(0, (t0.y || 0) - shift) } : t0;
        const entry = P.tiles && P.tiles[`${p.id}:${t.id}`];
        const { res: raw, exact } = lookupState(entry, valueOf);
        let res = raw;
        const cm = (res && res.client_multi) || (entry && entry.client_multi);
        if (res && cm) {
          if (!res.client_multi) res = { ...res, client_multi: cm };
          const def = defs.find((d) => d.id === cm.param);
          res = applyClientMulti(res, S.params[cm.param], def);
        }
        const tile = h("section", { class: `kq-tile kq-tile-${t.kind}`, "data-tile": t.id });
        tile.style.gridColumn = `${(t.x || 0) + 1} / span ${t.w || 6}`;
        tile.style.gridRow = `${(t.y || 0) + 1} / span ${t.h || 3}`;
        tile.style.setProperty("--mh", `${Math.max(2, t.h || 3) * 80}px`);
        const title = sub(t.title || (res && res.meta && res.meta.title) || "");
        const subEl = h("small", { class: "kq-tile-sub" });
        const head = h("div", { class: "kq-tile-head" }, h("div", {}, title ? h("h2", { text: title }) : null, subEl));
        const body = h("div", { class: "kq-tile-body" });
        if (title || t.kind !== "text") tile.append(head);
        tile.append(body);
        grid.append(tile);
        if (!res) {
          body.append(h("p", { class: "kq-empty", text: t.kind === "slicer" ? "Use the filters above." : "No snapshot was exported for this tile." }));
          continue;
        }
        if (!exact) body.append(h("p", { class: "kq-note", text: "This exact selection was not exported; showing the closest snapshot." }));
        if (res.error) {
          body.append(h("p", { class: "kq-empty", text: res.error }));
          continue;
        }
        const warn = warningList(res.warnings);
        if (warn) body.append(warn);
        const fmtT = formatFor(t, res, defs, S.params);
        if (t.kind === "kpi") {
          const sel = isObj(t.on_click) && t.on_click.set && Object.prototype.hasOwnProperty.call(t.on_click, "value") && str(S.params[t.on_click.set]) === str(t.on_click.value);
          body.append(kpi(res.kpi || {}, { format: fmtT, goodDown: t.delta_good === "down", color: t.color || PALETTE[kpiN++ % PALETTE.length], vs: sub(t.delta_label || ""), deltaMode: t.delta_mode }));
          if (isObj(t.on_click)) {
            tile.classList.add("kq-click");
            tile.classList.toggle("kq-selected", !!sel);
            tile.setAttribute("role", "button");
            tile.setAttribute("tabindex", "0");
            tile.setAttribute("aria-pressed", sel ? "true" : "false");
            const fire = () => onClickTile(t, { name: title });
            tile.addEventListener("click", fire);
            tile.addEventListener("keydown", (e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), fire()));
          }
        } else if (t.kind === "rank") {
          const model = rankModel(res.rank, { limit: t.limit, format: fmtT });
          subEl.textContent = res.rank && res.rank.subtitle ? sub(res.rank.subtitle) : `${model.total.toLocaleString("en-US")} reporting`;
          const set = isObj(t.on_click) ? t.on_click.set : null;
          body.append(rankList(model, { clickable: isObj(t.on_click), selected: set && !t.on_click.drill ? labelOf(defs.find((d) => d.id === set), S.params[set]) : null, onPick: (r) => onClickTile(t, { name: r.key ?? r.label, value: r.value, row: { label: r.label, value: r.value, sub: r.sub } }) }));
        } else if (t.kind === "table" && res.table) {
          body.append(table(res.table, { search: !!t.search, csv: true, formats: t.formats, name: title || t.id, onMeta: (m) => (subEl.textContent = m), onRow: isObj(t.on_click) ? (r, cols) => onClickTile(t, { name: r[0], row: Object.fromEntries(cols.map((c, i) => [c, r[i]])) }) : null }));
        } else if (t.kind === "text") {
          const md = h("div", { class: "kq-md" });
          md.innerHTML = renderMd(sub(t.markdown ?? res.markdown ?? ""));
          body.append(md);
        } else if (t.kind === "gallery") {
          body.append(gallery({ items: res.gallery || [], store, onOpen: (it, list) => openChart(it.name, list) }));
        } else if (res.option) {
          paintChart(t, res, body, subEl, title);
        } else body.append(h("p", { class: "kq-empty", text: "Nothing to show." }));
      }
      if (gridEl) gridEl.replaceWith(grid);
      else main.append(grid);
      gridEl = grid;
    }
    function prepOption(option, multiLabels) {
      const { option: o, subtitle } = stripTitles(option);
      let out = tilePolish(mapPrep(o));
      out = { ...out, backgroundColor: "transparent" };
      if (out.baseOption) out.baseOption = { ...out.baseOption, backgroundColor: "transparent" };
      if (multiLabels) out = colorBySelection(out, multiLabels);
      if (reducedMotion()) out.animation = false;
      return { option: out, subtitle };
    }
    function paintChart(t, res, body, subEl, title) {
      if (!root.echarts) {
        body.append(h("p", { class: "kq-empty", text: "ECharts is not loaded." }));
        return;
      }
      const multi = defs.find((d) => d.kind === "multi" && paramsForPage(page(), defs).includes(d));
      const { option, subtitle } = prepOption(res.option, multi ? (S.params[multi.id] || []).map((v) => labelOf(multi, v)) : null);
      subEl.textContent = sub(subtitle || "");
      const el = h("div", { class: "kq-chart", role: "img", "aria-label": title || "chart" });
      const isMap = isMapOption(res.option);
      // The card header owns the heading. Keep only generated grid captions on the canvas.
      const captions = isMap ? [] : facetCaptions(res.option);
      if (captions.length) {
        option.title = captions;
        el.setAttribute("aria-label", str(title).trim() || "chart");
        body.append(h("div", {
          class: "kq-tile-facets", role: "region", tabindex: "0",
          "aria-label": facetLabel(title, "scroll for all panels"), "aria-description": facetDescription(captions),
        }, el));
      } else body.append(el);
      if (isMap) {
        body.append(mapLegend(legendModel(res.option, formatFor(t, res, defs, S.params))) || "");
      }
      requestAnimationFrame(() => {
        if (!el.isConnected) return;
        const inst = root.echarts.init(el, S.dark ? "dark" : null, { renderer: "canvas" });
        insts.push(inst);
        inst.setOption(fitAxes(option, el.clientHeight), true);
        if (isMap) body.append(zoomControls(() => inst));
        inst.on("click", (pr) => {
          const fields = (res.meta && res.meta.fields) || {};
          onClickTile(t, { name: pr.name, value: pr.value, series: pr.seriesName, data: isObj(pr.data) ? pr.data : null, fields });
        });
        if (isObj(t.on_click)) inst.getZr().setCursorStyle && el.classList.add("kq-click");
      });
    }
    function openChart(name, list) {
      const items = list || galleryItems();
      const item = items.find((x) => x.name === name) || { name, title: name };
      chartDetail({ item, list: items.some((x) => x.name === name) ? items : [item], load: async (n) => charts[n] || null, warnings: (n) => (isObj(P.chart_warnings) ? P.chart_warnings[n] : null), prepare: (o) => prepOption(o).option, dark: () => S.dark, store, onChange: () => main.querySelectorAll(".kq-gallery").forEach((g) => g.refresh && g.refresh()) });
    }
    addEventListener("resize", () => insts.forEach((i) => i.resize()));
    render();
    return { state: S, go, back, setParam, refresh };
  }

  /** Minimal safe markdown (escape everything, then bold/italic/code/links/headings/lists/paragraphs). */
  function renderMd(src) {
    const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
    const inline = (t) =>
      esc(t)
        .replace(/`([^`]+)`/g, "<code>$1</code>")
        .replace(/\[([^\]]+)\]\((https?:[^)\s]+|mailto:[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>')
        .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
        .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<em>$2</em>");
    const out = [];
    let list = null;
    let para = [];
    const flush = () => {
      if (para.length) out.push(`<p>${inline(para.join(" "))}</p>`);
      para = [];
      if (list) out.push(`</${list}>`);
      list = null;
    };
    for (const line of str(src).split(/\r?\n/)) {
      const m = line.match(/^(#{1,4})\s+(.*)$/);
      const li = line.match(/^\s*(?:[-*]|(\d+)\.)\s+(.*)$/);
      if (!line.trim()) flush();
      else if (m) {
        flush();
        const lvl = Math.min(5, m[1].length + 1);
        out.push(`<h${lvl}>${inline(m[2])}</h${lvl}>`);
      } else if (li) {
        if (para.length) {
          out.push(`<p>${inline(para.join(" "))}</p>`);
          para = [];
        }
        const kind = li[1] ? "ol" : "ul";
        if (list !== kind) {
          if (list) out.push(`</${list}>`);
          out.push(`<${kind}>`);
          list = kind;
        }
        out.push(`<li>${inline(li[2])}</li>`);
      } else para.push(line.trim());
    }
    flush();
    return out.join("");
  }

  root.KalqOffline = { version: 1, core, ui, mount, renderMd, css: { components: CSS_COMPONENTS, tokens: CSS_TOKENS, app: CSS_APP } };
})(typeof globalThis !== "undefined" ? globalThis : this);
