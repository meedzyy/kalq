// Dashboard tile renderers: chart/map (ECharts), KPI card, text (safe markdown), table, slicer.

import { formatWith, isDarkTheme, toast } from "./api.js";
import { hideTimeline, polishOption } from "./chart-fix.js";
import { ensureGl, glLoaded, needsGl } from "./gl.js";
import { exportPng, exportSvg, safeName } from "./chart-export.js";
import { renderMarkdown } from "./dash-md.js";
import { buildWidget, h } from "./dash-filters.js";
import { MODE_INFO, highlightByField, highlightOption, rowMatcher } from "./dash-interact.js";
import { openPopover } from "./popover.js";
import { warningBox } from "./ui.js";
import { core, ui } from "./dash-shared.js";

export { highlightOption };

const KIND_LABEL = { chart: "Chart", map: "Map", kpi: "KPI", table: "Table", text: "Text", slicer: "Slicer", rank: "Ranking", gallery: "Gallery" };
export const tileLabel = (k) => KIND_LABEL[k] || k;

function readTitleSubtext(t) {
  const item = Array.isArray(t) ? t.find((x) => x && x.subtext) : t;
  return item && typeof item.subtext === "string" ? item.subtext.trim() : "";
}

/**
 * Remove ECharts title/subtext from top-level, `baseOption`, and timeline `options[]` so
 * dashboard cards render exactly ONE title and ONE subtitle in the card header.
 */
export function stripCardTitles(opt) {
  if (!opt || typeof opt !== "object") return { option: opt, subtitle: "" };
  const hasTimeline = !!opt.baseOption?.timeline?.data?.length;
  let subtitle = readTitleSubtext(opt.baseOption ? opt.baseOption.title : opt.title);
  if (hasTimeline && subtitle) {
    const firstFrame = String(opt.baseOption.timeline.data[0] ?? "");
    if (subtitle === firstFrame) subtitle = "";
    else if (firstFrame && subtitle.endsWith(` — ${firstFrame}`)) {
      subtitle = subtitle.slice(0, -(firstFrame.length + 3)).trim();
    }
  }
  const out = { ...opt };
  delete out.title;
  if (out.baseOption) {
    out.baseOption = { ...out.baseOption };
    delete out.baseOption.title;
  }
  if (Array.isArray(out.options)) {
    out.options = out.options.map((frame) => {
      if (!frame || typeof frame !== "object") return frame;
      const copy = { ...frame };
      delete copy.title;
      return copy;
    });
  }
  return { option: out, subtitle };
}

// ---------------------------------------------------------------- formatting

export function formatValue(v, fmt = {}) {
  if (v === null || v === undefined || !Number.isFinite(+v)) return "–";
  const n = +v;
  const f = fmt || {};
  let s;
  if (f.kind === "percent" || f.kind === "currency") {
    s = formatWith(f.kind === "percent" && Math.abs(n) > 1.5 && f.scale !== "fraction" ? n / 100 : n, f) ?? String(n);
  } else if (f.decimals === undefined && Math.abs(n) >= 1e6) {
    s = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 2 }).format(n);
  } else {
    s = formatWith(n, { kind: "number", decimals: f.decimals ?? (Number.isInteger(n) ? 0 : 2), thousands: f.thousands }) ?? String(n);
  }
  return `${f.prefix || ""}${s}${f.suffix || ""}`;
}

export function csvOf(columns, rows) {
  const q = (v) => {
    const s = v === null || v === undefined ? "" : typeof v === "object" ? JSON.stringify(v) : String(v);
    return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
  };
  return [columns.map(q).join(","), ...rows.map((r) => r.map(q).join(","))].join("\n") + "\n";
}

function download(blob, filename) {
  const url = URL.createObjectURL(blob);
  const a = h("a", { href: url, download: filename });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// ---------------------------------------------------------------- chart selection

/** The (field, value) pairs a click on a chart mark stands for. */
export function markSelection(params, fields) {
  if (!params || !fields) return null;
  if (params.seriesType === "map") return fields.geo ? { field: fields.geo, value: String(params.name) } : null;
  if (params.seriesType === "pie" || params.seriesType === "funnel") {
    const f = fields.color || fields.x;
    return f ? { field: f, value: String(params.name) } : null;
  }
  if (!fields.x) return null;
  let v = params.name;
  if ((v === undefined || v === "") && Array.isArray(params.value)) v = params.value[0];
  return v === undefined || v === "" ? null : { field: fields.x, value: String(v) };
}

// ---------------------------------------------------------------- tile view

export class TileView {
  /**
   * @param {object} tile  layout tile
   * @param {object} host  { editing(), actions, filterDef(id), filterState(id), filterInfo(id), setFilter(id,v), cross(tileId,sel,additive), drill(sel) }
   */
  constructor(tile, host) {
    this.tile = tile;
    this.host = host;
    this.res = null;
    this.sig = null;
    this.inst = null;
    this.asTable = false;
    this.crossValues = [];
    this.animFrames = [];
    this.animPlaying = false;
    this._animTimer = null;
    this._animInterval = 1500;
    this.animEl = null;
    this.animPlayBtn = null;
    this.animScrub = null;
    this.animLabel = null;
    this.el = h("section", { class: `dtile dtile-${tile.kind}`, "data-id": tile.id, tabindex: "0" });
    this.titleEl = h("span", { class: "dtile-title" });
    this.subEl = h("span", { class: "dtile-sub" });
    this.menuBtn = h("button", { type: "button", class: "btn btn-ghost btn-sm dtile-menu-btn", "aria-label": "Tile menu", "aria-haspopup": "menu", "aria-expanded": "false", text: "⋯" });
    this.menuBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      this._toggleMenu();
    });
    this.editBar = h(
      "div",
      { class: "dtile-edit" },
      this._ebtn("Settings", "⚙", () => host.actions.settings(tile.id)),
      this._ebtn("Duplicate", "⧉", () => host.actions.duplicate(tile.id)),
      this._ebtn("Delete", "✕", () => host.actions.remove(tile.id), "danger")
    );
    this.actionsEl = h("div", { class: "dtile-actions" }, this.editBar, this.menuBtn);
    this.noteBtn = h("button", { type: "button", class: "dtile-note", hidden: true, "aria-haspopup": "dialog", "aria-expanded": "false" }, h("span", { "aria-hidden": "true", text: "i" }));
    this.noteBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      openPopover(this.noteBtn, (box) => box.append(h("strong", { class: "dnote-title", text: "Selection not applied here" }), h("p", { class: "dnote-body", text: this.noteBtn.dataset.note })), { label: "Selection note", className: "kpop-tnote", align: "right" });
    });
    this.head = h("header", { class: "dtile-head", "data-grab": "move" }, h("div", { class: "dtile-heading" }, this.titleEl, this.subEl), this.noteBtn, this.actionsEl);
    this.body = h("div", { class: "dtile-body" });
    this.el.append(this.head, this.body, ...["e", "s", "se"].map((d) => h("span", { class: `dtile-rs dtile-rs-${d}`, "data-grab": d, "aria-hidden": "true" })));
    this.updateTitle();
    this.setLoading(true);
    const fireKpi = (ev) => {
      if (this.tile.kind !== "kpi" || !this.tile.on_click || host.editing() || ev.target.closest(".dtile-actions, .dtile-menu")) return false;
      host.tileClick?.(this.tile, { name: this.titleEl.textContent, value: this.res?.kpi?.value });
      return true;
    };
    this.el.addEventListener("click", fireKpi);
    this.el.addEventListener("keydown", (ev) => {
      if ((ev.key === "Enter" || ev.key === " ") && ev.target === this.el && fireKpi(ev)) ev.preventDefault();
    });
    this.ro = new ResizeObserver(() => {
      this.inst?.resize();
      // a tile resized to another height gets ticks that fit it (see core.fitAxes)
      const hpx = this.inst?.getDom()?.clientHeight || 0;
      if (this.base && hpx && Math.abs(hpx - (this._fitH || 0)) > 24) this._paintChart();
    });
    this.ro.observe(this.body);
  }

  _ebtn(label, glyph, fn, cls = "") {
    return h("button", { type: "button", class: `btn btn-ghost btn-sm ${cls}`, "aria-label": `${label} tile`, title: label, onclick: (e) => (e.stopPropagation(), fn()), text: glyph });
  }

  updateTitle() {
    const t = this.tile;
    const sub = this.host.sub || ((x) => x);
    this.titleEl.textContent = sub(t.title || "") || this.res?.meta?.title || (t.kind === "text" || t.kind === "gallery" ? "" : t.chart ? t.chart.replace(/[_-]+/g, " ").replace(/^./, (c) => c.toUpperCase()) : tileLabel(t.kind));
    this.titleEl.title = this.titleEl.textContent;
    this.el.classList.toggle("no-title", !this.titleEl.textContent);
    const chart = this.inst?.getDom();
    if (chart?.parentElement?.classList.contains("dtile-facets")) {
      chart.setAttribute("aria-label", this.titleEl.textContent.trim() || "chart");
      chart.parentElement.setAttribute("aria-label", core.facetLabel(this.titleEl.textContent));
    }
  }

  setLoading(on) {
    this.el.classList.toggle("loading", on);
    if (on && !this.res) {
      this.body.textContent = "";
      this.body.append(h("div", { class: "dtile-skel skeleton", "aria-label": "Loading" }));
    }
  }

  setError(msg) {
    this.setWarnings(null);
    this.res = null;
    this.sig = null;
    this._disposeChart();
    this.el.classList.remove("loading");
    this.body.textContent = "";
    this.body.append(
      h("div", { class: "dtile-error", role: "alert" }, h("strong", { text: "This tile couldn't load" }), h("p", { text: msg }), h("button", { type: "button", class: "btn btn-secondary btn-sm", text: "Retry", onclick: () => this.host.actions.refresh() }))
    );
  }

  /** Returns true when the DOM was actually updated. */
  setResult(res, sig) {
    this.el.classList.remove("loading");
    if (res.error) {
      this.setError(res.error);
      this.sig = sig;
      return true;
    }
    this.setNote(res.cross_note);
    this.setWarnings(res.warnings);
    if (sig && sig === this.sig && this.res) return false;
    this.sig = sig;
    this.res = res;
    this.el.classList.toggle("highlighting", !!res.highlight?.length);
    this.updateTitle();
    this._paint();
    return true;
  }

  /** Failed calculated rows behind this tile's numbers, as text under the title. */
  setWarnings(warnings) {
    this.warnEl?.remove();
    this.warnEl = warningBox(warnings);
    if (this.warnEl) this.head.after(this.warnEl);
  }

  /** Unobtrusive info dot in the header when part of the selection could not be applied to this tile. */
  setNote(note) {
    const text = typeof note === "string" ? note.trim() : "";
    this.noteBtn.hidden = !text;
    this.noteBtn.dataset.note = text;
    this.noteBtn.title = text;
    this.noteBtn.setAttribute("aria-label", text ? `Selection note: ${text}` : "Selection note");
  }

  /**
   * Edit-interactions overlay. state: null | {role:"pick"} | {role:"source"} | {role:"inert"} |
   * {role:"target", mode, modes, sourceName, onPick(mode)}.
   */
  setInteract(state) {
    this.ixEl?.remove();
    this.ixEl = null;
    this.el.classList.remove("ix-pick", "ix-source", "ix-target", "ix-inert");
    this.el.removeAttribute("aria-pressed");
    delete this.el.dataset.ix;
    if (!state) return;
    this.el.classList.add(`ix-${state.role}`);
    if (state.role === "target") this.el.dataset.ix = state.mode;
    if (state.role === "pick") {
      this.el.setAttribute("aria-pressed", "false");
      this.ixEl = h("div", { class: "dtile-ix", "aria-hidden": "true" }, h("span", { class: "ix-pill ix-pill-pick" }, ixIcon("cursor"), "Select as source"));
    } else if (state.role === "source") {
      this.el.setAttribute("aria-pressed", "true");
      this.ixEl = h("div", { class: "dtile-ix" }, h("span", { class: "ix-pill ix-pill-source" }, ixIcon("cursor"), "Clicks here affect\u2026"));
    } else if (state.role === "inert") {
      this.ixEl = h("div", { class: "dtile-ix", "aria-hidden": "true" }, h("span", { class: "ix-pill ix-pill-inert", text: "Not affected by clicks" }));
    } else {
      const group = h("div", { class: "ix-seg", role: "radiogroup", "aria-label": `How clicks on ${state.sourceName} affect ${this.titleEl.textContent || this.tile.id}` });
      for (const m of ["filter", "highlight", "none"]) {
        const allowed = state.modes.includes(m);
        const on = state.mode === m;
        const b = h("button", { type: "button", role: "radio", class: `ix-opt${on ? " on" : ""}`, "data-mode": m, "aria-checked": on ? "true" : "false", tabindex: on ? "0" : "-1", title: allowed ? MODE_INFO[m].tip : `${MODE_INFO[m].label} is not available for this tile`, disabled: !allowed }, ixIcon(m), h("span", { text: MODE_INFO[m].label }));
        b.addEventListener("click", (ev) => (ev.stopPropagation(), state.onPick(m)));
        group.append(b);
      }
      group.addEventListener("keydown", (ev) => {
        const dir = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[ev.key];
        if (!dir) return;
        ev.preventDefault();
        ev.stopPropagation();
        const opts = state.modes;
        const next = opts[(opts.indexOf(state.mode) + dir + opts.length) % opts.length];
        state.onPick(next, true);
      });
      this.ixEl = h("div", { class: "dtile-ix" }, group);
    }
    this.el.append(this.ixEl);
  }

  focusInteract() {
    this.ixEl?.querySelector(".ix-opt.on")?.focus();
  }

  setCross(values) {
    const same = JSON.stringify(values) === JSON.stringify(this.crossValues);
    this.crossValues = values;
    if (!same && this.res && this.inst) this._paintChart();
  }

  _disposeChart() {
    this._stopAnim();
    if (this.inst) {
      this.inst.dispose();
      this.inst = null;
    }
  }

  dispose() {
    this.ro.disconnect();
    this._disposeChart();
  }

  resize() {
    this.inst?.resize();
  }

  retheme() {
    if (this.inst) {
      this._disposeChart();
      this.sig = null;
    }
  }

  fields() {
    return this.res?.meta?.fields || {};
  }

  _paint() {
    const k = this.tile.kind;
    this.subEl.textContent = "";
    if (this.asTable && this.res.table) return this._paintTable(this.res.table, true);
    this._disposeChart();
    this.body.textContent = "";
    if (k === "kpi") this._paintKpi();
    else if (k === "text") this._paintText();
    else if (k === "table") this._paintTable(this.res.table || { columns: [], rows: [] });
    else if (k === "slicer") this._paintSlicer();
    else if (k === "rank") this._paintRank();
    else if (k === "gallery") this._paintGallery();
    else this._paintChart(true);
  }

  _paintText() {
    const box = h("div", { class: "dtile-md" });
    const sub = this.host.sub || ((x) => x);
    box.innerHTML = renderMarkdown(this.res.markdown ?? sub(this.tile.markdown ?? ""));
    this.body.append(box);
  }

  /** Format for numbers on this tile: explicit format, else the selected option format of a referenced parameter. */
  _format() {
    return core.formatFor(this.tile, this.res, this.host.paramDefs?.() || [], this.host.params?.() || {});
  }

  /** True while this tile's on_click parameter currently holds the tile's value (KPI "selected" state). */
  isSelected() {
    const oc = this.tile.on_click;
    if (!oc || !oc.set || !Object.prototype.hasOwnProperty.call(oc, "value")) return false;
    return String(this.host.params?.()[oc.set] ?? "") === String(oc.value);
  }

  paintSelected() {
    const clickable = this.tile.kind === "kpi" && !!this.tile.on_click && !this.host.editing();
    const on = clickable && this.isSelected();
    this.el.classList.toggle("clickable", clickable);
    this.el.classList.toggle("selected", on);
    if (clickable) {
      this.el.setAttribute("role", "button");
      this.el.setAttribute("aria-pressed", on ? "true" : "false");
      this.el.title = this.tile.on_click.drill ? "Open details" : "Show this on the page";
    } else if (this.tile.kind === "kpi") {
      this.el.removeAttribute("role");
      this.el.removeAttribute("aria-pressed");
      this.el.removeAttribute("title");
    }
  }

  _paintRank() {
    const model = core.rankModel(this.res.rank || { rows: [] }, { limit: this.tile.limit, format: this._format() });
    const sub = this.host.sub || ((x) => x);
    this.subEl.textContent = this.res.rank?.subtitle ? sub(this.res.rank.subtitle) : `${model.total.toLocaleString()} reporting`;
    const oc = this.tile.on_click;
    const defs = this.host.paramDefs?.() || [];
    const def = oc?.set && !oc.drill ? defs.find((d) => d.id === oc.set) : null;
    const list = ui.rankList(model, {
      clickable: !!oc && !this.host.editing(),
      selected: def ? core.labelOf(def, this.host.params?.()[def.id]) : null,
      onPick: (r) => this.host.tileClick?.(this.tile, { name: r.key ?? r.label, value: r.value, row: { label: r.label, value: r.value, sub: r.sub } }),
    });
    this.body.append(h("div", { class: "dtile-rankbody" }, list));
  }

  _paintGallery() {
    const items = this.res.gallery || [];
    const g = ui.gallery({ items, store: this.host.galleryStore(), onOpen: (it, list) => this.host.openChart(it.name, list) });
    this.gallery = g;
    this.body.append(g);
  }

  _paintKpi() {
    const k = this.res.kpi || {};
    const sub = this.host.sub || ((x) => x);
    const color = this.tile.color || core.PALETTE[(this.host.kpiIndex?.(this.tile.id) ?? 0) % core.PALETTE.length];
    this.body.append(ui.kpi(k, { format: this._format(), goodDown: this.tile.delta_good === "down", color, vs: sub(this.tile.delta_label || k.vs || ""), deltaMode: this.tile.delta_mode }));
    this.paintSelected();
  }

  _paintSlicer() {
    const def = this.host.filterDef(this.tile.filter);
    const box = h("div", { class: "dtile-slicer" });
    if (!def) {
      box.append(h("p", { class: "muted", text: "Choose a filter in tile settings." }));
    } else if (!this.host.filterInfo(def.id)) {
      box.append(h("p", { class: "muted", text: "Loading values\u2026" }));
      this.host.ensureInfo(def.id).then(() => this.res && this.body.contains(box) && this._paint());
    } else {
      buildWidget(box, def, this.host.filterState(def.id), this.host.filterInfo(def.id), (v) => this.host.setFilter(def.id, v), { inline: true });
      if (!this.tile.title) this.titleEl.textContent = def.label || def.field;
    }
    this.body.append(box);
  }

  _paintTable(table, fromChart = false) {
    this._disposeChart();
    this.body.textContent = "";
    const keep = fromChart ? null : rowMatcher(table.columns || [], this.res?.highlight);
    const oc = !fromChart && this.tile.on_click && !this.host.editing() ? this.tile.on_click : null;
    const box = ui.table(table, {
      search: !fromChart && !!this.tile.search,
      csv: !fromChart && !!this.tile.search,
      formats: this.tile.formats || {},
      dim: keep ? (r) => !keep(r) : null,
      name: this.titleEl.textContent || this.tile.id,
      placeholder: this.tile.search_placeholder || "Filter rows\u2026",
      onMeta: (m) => {
        this.subEl.textContent = `${m}${fromChart ? " · plotted data" : ""}`;
      },
      onRow: oc ? (r, cols) => this.host.tileClick?.(this.tile, { name: r[0], row: Object.fromEntries(cols.map((c, i) => [c, r[i]])) }) : null,
    });
    this.body.append(box);
  }

  _paintChart(first = false) {
    const opt = this.res?.option;
    if (!opt) return;
    if (!window.echarts) return;
    if (needsGl(opt) && !glLoaded()) {
      ensureGl().then(() => this.res?.option === opt && this._paintChart(first)).catch(() => {});
      return;
    }
    this._stopAnim();
    const isMap = core.isMapOption(opt.baseOption || opt);
    const captions = isMap ? [] : core.facetCaptions(opt);
    if (first || !this.inst) {
      this._disposeChart();
      this.body.textContent = "";
      const canvas = h("div", { class: "dtile-chart", role: "img", "aria-label": this.titleEl.textContent || "chart" });
      if (captions.length) {
        canvas.setAttribute("aria-label", this.titleEl.textContent.trim() || "chart");
        this.body.append(h("div", {
          class: "dtile-facets", role: "region", tabindex: "0", "aria-label": core.facetLabel(this.titleEl.textContent),
        }, canvas));
      } else this.body.append(canvas);
      this.inst = window.echarts.init(canvas, isDarkTheme() ? "dark" : null, { renderer: "canvas" });
      this._bindChart();
    }
    const region = this.inst.getDom().parentElement;
    if (region?.classList.contains("dtile-facets")) region.setAttribute("aria-description", core.facetDescription(captions));
    const { option: stripped, subtitle } = stripCardTitles(opt);
    const tl = opt?.baseOption?.timeline;
    const hasTimeline = Array.isArray(tl?.data) && tl.data.length > 0;
    let base = polishOption(hasTimeline ? hideTimeline(stripped) : stripped, { card: true });
    if (isMap) base = core.mapPrep(base);
    const multi = this.host.multiLabels?.();
    if (multi?.length) base = core.colorBySelection(base, multi);
    if (ui.reducedMotion()) base = { ...base, animation: false };
    // the tile menu offers PNG/SVG/CSV, so ECharts' own toolbox icons would only clutter the card
    base = core.tilePolish(base);
    base = core.fitAxes(base, this.inst.getDom().clientHeight);
    if (captions.length) base = { ...base, title: captions };
    this._fitH = this.inst.getDom().clientHeight;
    this.base = base;
    this._mapChrome(isMap ? core.legendModel(opt, this._format()) : null, isMap);
    const shown = highlightByField(highlightOption(this.base, this.crossValues), this.res.highlight, this.fields());
    const o = { ...shown, backgroundColor: "transparent" };
    if (o.baseOption) o.baseOption = { ...o.baseOption, backgroundColor: "transparent" };
    this.inst.setOption(o, true);
    this.inst.getDom()._kalqOption = opt;
    this._setupAnim(opt);
    const m = this.res.meta || {};
    const parts = [this.res.mark, this.res.rows !== undefined ? `${Number(this.res.rows).toLocaleString()} marks` : null].filter(Boolean);
    const metaSub = m.sampled ? `${parts.join(" · ")} · sampled` : parts.join(" · ");
    // "line · 66 marks" is authoring detail: show it while editing, or when sampling changed the picture
    this.subEl.textContent = subtitle || (this.host.editing() || m.sampled ? metaSub : "");
    this.subEl.title = this.subEl.textContent;
  }

  _mapChrome(legend, isMap) {
    this.legendEl?.remove();
    this.legendEl = null;
    this.zoomEl?.remove();
    this.zoomEl = null;
    if (!isMap) return;
    if (legend) {
      this.legendEl = ui.mapLegend(legend);
      this.body.append(this.legendEl);
    }
    this.zoomEl = ui.zoomControls(() => this.inst);
    this.body.append(this.zoomEl);
  }

  _setupAnim(option) {
    const tl = option?.baseOption?.timeline;
    const frames = Array.isArray(tl?.data) ? tl.data : [];
    this.animEl?.remove();
    this.animEl = null;
    if (!frames.length) return;
    this.animFrames = frames;
    const go = (i) => {
      if (!this.inst || !this.animFrames.length) return;
      const n = this.animFrames.length;
      const idx = ((i % n) + n) % n;
      this.inst.dispatchAction({ type: "timelineChange", currentIndex: idx });
      this._syncAnim(idx);
    };
    const prevBtn = h("button", {
      type: "button",
      class: "btn btn-ghost btn-sm dtile-anim-prev",
      "aria-label": "Previous frame",
      text: "Prev",
      onclick: (ev) => {
        ev.stopPropagation();
        go(Number(this.animScrub.value) - 1);
      },
    });
    const playBtn = h("button", {
      type: "button",
      class: "btn btn-secondary btn-sm dtile-anim-play",
      "aria-label": "Pause animation",
      "aria-pressed": "true",
      text: "Pause",
      onclick: (ev) => {
        ev.stopPropagation();
        this._setPlaying(!this.animPlaying);
      },
    });
    const nextBtn = h("button", {
      type: "button",
      class: "btn btn-ghost btn-sm dtile-anim-next",
      "aria-label": "Next frame",
      text: "Next",
      onclick: (ev) => {
        ev.stopPropagation();
        go(Number(this.animScrub.value) + 1);
      },
    });
    const scrub = h("input", {
      type: "range",
      class: "dtile-anim-scrub",
      min: "0",
      max: String(frames.length - 1),
      step: "1",
      value: "0",
      "aria-label": "Animation frame",
    });
    scrub.addEventListener("input", (ev) => {
      ev.stopPropagation();
      go(Number(scrub.value));
    });
    const label = h("span", { class: "dtile-anim-label", "aria-live": "polite" });
    this.animPlayBtn = playBtn;
    this.animScrub = scrub;
    this.animLabel = label;
    this.animEl = h("div", { class: "dtile-anim", role: "group", "aria-label": "Animation playback" }, prevBtn, playBtn, nextBtn, scrub, label);
    this.body.append(this.animEl);
    this.inst?.resize();
    this._syncAnim(0);
    this._animInterval = Math.max(300, Number(tl.playInterval) || 1500);
    const reduced = typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
    this._setPlaying(!reduced && !this.host.editing() && tl.autoPlay !== false);
  }

  _syncAnim(idx) {
    if (!this.animScrub || !this.animLabel) return;
    this.animScrub.value = String(idx);
    const text = String(this.animFrames[idx] ?? "");
    this.animScrub.setAttribute("aria-valuetext", text);
    this.animLabel.textContent = text;
  }

  _setPlaying(playing) {
    this.animPlaying = playing;
    if (this.animPlayBtn) {
      this.animPlayBtn.textContent = playing ? "Pause" : "Play";
      this.animPlayBtn.setAttribute("aria-label", playing ? "Pause animation" : "Play animation");
      this.animPlayBtn.setAttribute("aria-pressed", String(playing));
    }
    clearInterval(this._animTimer);
    this._animTimer = null;
    if (playing && this.inst && this.animFrames.length > 1) {
      this._animTimer = setInterval(() => {
        if (!this.inst || !this.animScrub) return;
        const n = this.animFrames.length;
        const idx = (Number(this.animScrub.value) + 1) % n;
        this.inst.dispatchAction({ type: "timelineChange", currentIndex: idx });
        this._syncAnim(idx);
      }, this._animInterval);
    }
  }

  _stopAnim() {
    clearInterval(this._animTimer);
    this._animTimer = null;
    this.animPlaying = false;
    this.animFrames = [];
    this.animEl?.remove();
    this.animEl = null;
    this.animPlayBtn = null;
    this.animScrub = null;
    this.animLabel = null;
  }

  _bindChart() {
    const inst = this.inst;
    inst.on("click", (params) => {
      if (this.host.editing()) return;
      if (this.tile.on_click) {
        const ev = params.data && typeof params.data === "object" && !Array.isArray(params.data) ? params.data : null;
        this.host.tileClick?.(this.tile, { name: params.name, value: params.value, series: params.seriesName, data: ev, fields: this.fields() });
        return;
      }
      const sel = markSelection(params, this.fields());
      if (!sel) return;
      const ev = params.event?.event;
      this.host.chartClick(this.tile.id, sel, !!(ev && (ev.shiftKey || ev.ctrlKey || ev.metaKey)), this.res);
    });
    inst.on("legendselectchanged", (params) => {
      if (this.host.editing()) return;
      const f = this.fields().color;
      inst.dispatchAction({ type: "legendAllSelect" });
      if (f) this.host.chartClick(this.tile.id, { field: f, value: String(params.name) }, false, this.res);
    });
    inst.getZr().on("click", (e) => {
      if (!e.target && !this.host.editing()) this.host.clearCross(this.tile.id);
    });
  }

  // -------------------------------------------------------------- menu

  _toggleMenu() {
    const open = this.menu && !this.menu.hidden;
    this.closeMenu();
    if (open) return;
    const isChart = ["chart", "map"].includes(this.tile.kind);
    const hasTable = !!this._tableData();
    const items = [];
    if (isChart && this.tile.chart) items.push(["Edit chart", () => this.host.actions.editChart(this.tile)]);
    if (hasTable) items.push(["View data", () => this.viewData()]);
    if (isChart && hasTable) items.push([this.asTable ? "Show as chart" : "Show as table", () => this.toggleTable()]);
    if (isChart) items.push(["Export PNG", () => exportPng(this.inst, this.titleEl.textContent || this.tile.id, { option: this.base })]);
    if (isChart) items.push(["Export SVG", () => exportSvg(this.inst, this.res.option, this.titleEl.textContent || this.tile.id)]);
    if (hasTable) items.push(["Export CSV", () => this.exportCsv()]);
    items.push(["Download offline HTML", () => this.host.actions.download()]);
    items.push([this.el.classList.contains("focus") ? "Exit focus mode" : "Focus mode", () => this.host.actions.focus(this.tile.id)]);
    this.menu = h(
      "div",
      { class: "dtile-menu", role: "menu" },
      items.map(([label, fn]) => h("button", { type: "button", class: "dropdown-item", role: "menuitem", text: label, onclick: (e) => (e.stopPropagation(), this.closeMenu(), fn()) }))
    );
    this.head.append(this.menu);
    this.menuBtn.setAttribute("aria-expanded", "true");
    this.menu.querySelector("button")?.focus();
    const away = (e) => {
      if (!this.menu?.contains(e.target)) this.closeMenu();
    };
    this._away = away;
    setTimeout(() => document.addEventListener("click", away), 0);
    this.menu.addEventListener("keydown", (e) => e.key === "Escape" && (this.closeMenu(), this.menuBtn.focus()));
  }

  closeMenu() {
    if (this.menu) this.menu.remove();
    this.menu = null;
    this.menuBtn.setAttribute("aria-expanded", "false");
    if (this._away) document.removeEventListener("click", this._away);
  }

  toggleTable() {
    this.asTable = !this.asTable;
    this.sig = null;
    this._paint();
  }

  /** Tabular data behind the tile (table result, or the rows of a ranking). */
  _tableData() {
    if (this.res?.table) return this.res.table;
    const r = this.res?.rank;
    if (r?.rows) return { columns: ["#", "Name", "Value"], rows: r.rows.map((x, i) => [i + 1, x.label, x.value]), total: r.total };
    return null;
  }

  exportCsv() {
    const t = this._tableData();
    if (!t) return toast("No data to export", "error");
    download(new Blob([csvOf(t.columns, t.rows)], { type: "text/csv" }), `${safeName(this.titleEl.textContent || this.tile.id)}.csv`);
    toast("Downloaded CSV", "success");
  }

  viewData() {
    const t = this._tableData();
    if (!t) return;
    const dlg = h("dialog", { class: "modal-dialog dview-dialog", "aria-label": "Tile data" });
    const holder = h("div", { class: "dview-body" });
    dlg.append(
      h("div", { class: "modal-header" }, h("h2", { text: `${this.titleEl.textContent || "Data"}` })),
      h("div", { class: "modal-body" }, holder),
      h("div", { class: "modal-footer" }, h("button", { type: "button", class: "btn btn-secondary", text: "Export CSV", onclick: () => this.exportCsv() }), h("button", { type: "button", class: "btn btn-primary", text: "Close", onclick: () => dlg.close() }))
    );
    dlg.addEventListener("close", () => dlg.remove());
    document.body.append(dlg);
    const tmp = new TileView({ ...this.tile, kind: "table", formats: this.tile.formats }, this.host);
    tmp._paintTable(t, ["chart", "map"].includes(this.tile.kind));
    holder.append(tmp.body);
    tmp.ro.disconnect();
    dlg.showModal();
  }
}

const IX_ICONS = {
  // funnel
  filter: '<path d="M2.5 3.5h11l-4.2 5v4l-2.6 1.2V8.5z"/>',
  // bars, two faded
  highlight: '<rect x="2" y="7" width="3" height="6.5" rx="0.6" opacity="0.35"/><rect x="6.5" y="3" width="3" height="10.5" rx="0.6"/><rect x="11" y="5.5" width="3" height="8" rx="0.6" opacity="0.35"/>',
  // circle with slash
  none: '<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M4.2 11.8l7.6-7.6" stroke="currentColor" stroke-width="1.6"/>',
  // pointer
  cursor: '<path d="M4 2.5l8.5 5.2-3.7.9 2 3.9-1.6.8-2-3.9L4.5 12z"/>',
};

function ixIcon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("class", "ix-icon");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("fill", "currentColor");
  svg.innerHTML = IX_ICONS[name] || "";
  return svg;
}
